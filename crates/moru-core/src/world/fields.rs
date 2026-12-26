//! Direct edits stay limited to the original display fields. The pack walker also
//! exposes command blocks, entity names and lectern book names to its component parser.
//! https://minecraft.wiki/w/Block_entity_format
//! https://minecraft.wiki/w/Entity_format
//! https://minecraft.wiki/w/Special:PermanentLink/3277044 (written book pages)
//! https://www.minecraft.net/en-us/article/minecraft-snapshot-25w02a
//! https://misode.github.io/versions/?id=25w02a (data version 4298)

use serde::Deserialize;
use serde_json::value::RawValue;
use std::ops::Range;

use super::{
    FieldKind,
    nbt::{self, COMPOUND, LIST, STRING, Tag},
    preview::{Preview, Style},
};

#[derive(Clone, Copy)]
pub(super) enum Contents {
    Terrain,
    Entities,
}

#[derive(Clone, Copy)]
pub(super) enum Codec {
    Legacy,
    Direct,
    Command,
    BookName { modern: bool },
}

#[derive(Debug)]
pub(super) struct Patch {
    pub span: Range<usize>,
    pub bytes: Vec<u8>,
}

type Selection<'a> = Option<&'a str>;

pub(super) fn visit<'a>(
    bytes: &[u8],
    contents: Contents,
    world_version: i32,
    mut preview: Option<(&mut Preview, &str, usize)>,
    select: impl FnMut(usize, usize, FieldKind, Option<u16>, &str) -> Result<Selection<'a>, String>,
) -> Result<Vec<Patch>, String> {
    if let Some((view, _, _)) = &mut preview {
        view.reset();
    }
    let mut fields = Fields {
        select,
        patches: Vec::new(),
    };
    components(
        bytes,
        contents,
        world_version,
        false,
        |object, _, tag, codec, kind, part| {
            // Never offer an executable command to direct world editing.
            if matches!(codec, Codec::Command) {
                return Ok(());
            }
            if let Some((view, _, _)) = &mut preview {
                view.begin(object.start, kind, part);
            }
            fields.component(tag, codec, kind, part, preview.as_mut())
        },
    )?;
    Ok(fields.patches)
}

// Pack-only paths include names and commands. Structural replacements need
// the parent to preserve the element type of homogeneous NBT lists.
pub(super) fn components(
    bytes: &[u8],
    contents: Contents,
    world_version: i32,
    pack: bool,
    visit: impl FnMut(Tag<'_>, Tag<'_>, Tag<'_>, Codec, FieldKind, Option<u16>) -> Result<(), String>,
) -> Result<(), String> {
    let root = Tag::root(bytes)?;
    let mut fields = Walker(visit, pack);
    let mut version = world_version;
    let mut level = None;
    let mut blocks = None;
    let mut entities = None;
    for (key, tag) in root.compound() {
        match key {
            b"DataVersion" => version = tag.int().unwrap_or(version),
            b"Level" if matches!(contents, Contents::Terrain) => level = Some(tag),
            b"block_entities" if matches!(contents, Contents::Terrain) => blocks = Some(tag),
            b"Entities" => entities = Some(tag),
            _ => {}
        }
    }
    let codec = if version >= 4298 {
        Codec::Direct
    } else {
        Codec::Legacy
    };
    if let Some(level) = level {
        for (key, tag) in level.compound() {
            match key {
                b"TileEntities" if blocks.is_none() => blocks = Some(tag),
                b"Entities" if entities.is_none() => entities = Some(tag),
                _ => {}
            }
        }
    }
    if let Some(blocks) = blocks {
        for block in blocks.list() {
            fields.block(block, codec)?;
        }
    }
    if let Some(entities) = entities {
        fields.entities(entities, codec)?;
    }
    Ok(())
}

struct Walker<F>(F, bool);

impl<F> Walker<F>
where
    F: FnMut(Tag<'_>, Tag<'_>, Tag<'_>, Codec, FieldKind, Option<u16>) -> Result<(), String>,
{
    fn block(&mut self, block: Tag<'_>, codec: Codec) -> Result<(), String> {
        let Some(id) = block.get(b"id").and_then(Tag::string) else {
            return Ok(());
        };
        let kind = match id.as_ref() {
            "Control" | "command_block" | "minecraft:command_block" => {
                if let Some(command) = block.get(b"Command") {
                    (self.0)(
                        block,
                        block,
                        command,
                        Codec::Command,
                        FieldKind::Language,
                        None,
                    )?;
                }
                return Ok(());
            }
            "Sign" | "sign" | "minecraft:sign" => FieldKind::Sign,
            "hanging_sign" | "minecraft:hanging_sign" => FieldKind::HangingSign,
            "lectern" | "minecraft:lectern" => return self.book(block, block.get(b"Book"), codec),
            _ => return Ok(()),
        };
        for (index, key) in [b"Text1", b"Text2", b"Text3", b"Text4"]
            .into_iter()
            .enumerate()
        {
            if let Some(tag) = block.get(key) {
                (self.0)(block, block, tag, Codec::Legacy, kind, part_index(index))?;
            }
        }
        for (side, key) in [b"front_text".as_slice(), b"back_text"]
            .into_iter()
            .enumerate()
        {
            if let Some(lines) = block.get(key).and_then(|side| side.get(b"messages")) {
                for (index, tag) in lines.list().take(4).enumerate() {
                    (self.0)(
                        block,
                        lines,
                        list_value(tag),
                        codec,
                        kind,
                        part_index(index + side * 4),
                    )?;
                }
            }
        }
        Ok(())
    }

    fn book(&mut self, block: Tag<'_>, book: Option<Tag<'_>>, codec: Codec) -> Result<(), String> {
        let Some(book) = book else { return Ok(()) };
        if !book.get(b"id").and_then(Tag::string).is_some_and(|value| {
            matches!(value.as_ref(), "minecraft:written_book" | "written_book")
        }) {
            return Ok(());
        }
        if self.1 {
            (self.0)(
                block,
                book,
                book,
                Codec::BookName {
                    modern: matches!(codec, Codec::Direct),
                },
                FieldKind::ItemName,
                None,
            )?;
        }
        if let Some(pages) = book.get(b"tag").and_then(|tag| tag.get(b"pages")) {
            for (index, page) in pages.list().take(100).enumerate() {
                (self.0)(
                    block,
                    pages,
                    page,
                    Codec::Legacy,
                    FieldKind::BookPage,
                    part_index(index),
                )?;
            }
        }
        if let Some(pages) = book
            .get(b"components")
            .and_then(|tag| {
                namespaced(
                    tag,
                    b"minecraft:written_book_content",
                    b"written_book_content",
                )
            })
            .and_then(|tag| tag.get(b"pages"))
        {
            for (index, page) in pages.list().take(100).enumerate() {
                let page = list_value(page);
                // A Filterable page stores its unfiltered component in `raw`.
                // Don't send or overwrite existing moderation variants.
                let raw = page.get(b"raw");
                if raw.is_none() && page.get(b"filtered").is_some() {
                    continue;
                }
                (self.0)(
                    block,
                    if raw.is_some() { page } else { pages },
                    raw.unwrap_or(page),
                    codec,
                    FieldKind::BookPage,
                    part_index(index),
                )?;
            }
        }
        Ok(())
    }

    fn entities(&mut self, list: Tag<'_>, codec: Codec) -> Result<(), String> {
        for entity in list.list() {
            if let Some(id) = entity.get(b"id").and_then(Tag::string) {
                let id = id.strip_prefix("minecraft:").unwrap_or(id.as_ref());
                let item = match id {
                    "text_display" => {
                        if let Some(text) = entity.get(b"text") {
                            (self.0)(entity, entity, text, codec, FieldKind::DisplayText, None)?;
                        }
                        None
                    }
                    "block_display" => None,
                    "item_display" => entity.get(b"item"),
                    "ItemFrame" | "item_frame" | "glow_item_frame" => {
                        entity.get(b"Item").or_else(|| entity.get(b"item"))
                    }
                    _ if self.1 && id != "player" && !id.contains(':') => None,
                    _ => {
                        if let Some(passengers) = entity.get(b"Passengers") {
                            self.entities(passengers, codec)?;
                        }
                        continue;
                    }
                };
                if let Some(name) = entity
                    .get(b"CustomName")
                    .or_else(|| entity.get(b"custom_name"))
                {
                    (self.0)(entity, entity, name, codec, FieldKind::ItemName, None)?;
                }
                if let Some(item) = item {
                    self.item(entity, item, codec)?;
                }
            }
            if let Some(passengers) = entity.get(b"Passengers") {
                self.entities(passengers, codec)?;
            }
        }
        Ok(())
    }

    fn item(&mut self, entity: Tag<'_>, item: Tag<'_>, codec: Codec) -> Result<(), String> {
        if item.get(b"id").and_then(Tag::string).is_none() {
            return Ok(());
        }
        if let Some(display) = item.get(b"tag").and_then(|tag| tag.get(b"display")) {
            if let Some(name) = display.get(b"Name") {
                (self.0)(
                    entity,
                    display,
                    name,
                    Codec::Legacy,
                    FieldKind::ItemName,
                    None,
                )?;
            }
            if let Some(lore) = display.get(b"Lore") {
                self.lore(entity, lore, Codec::Legacy)?;
            }
        }
        if let Some(components) = item.get(b"components") {
            for (key, value) in components.compound() {
                match key {
                    b"minecraft:custom_name"
                    | b"custom_name"
                    | b"minecraft:item_name"
                    | b"item_name" => {
                        (self.0)(entity, components, value, codec, FieldKind::ItemName, None)?;
                    }
                    b"minecraft:lore" | b"lore" => self.lore(entity, value, codec)?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn lore(&mut self, entity: Tag<'_>, list: Tag<'_>, codec: Codec) -> Result<(), String> {
        for (index, line) in list.list().take(256).enumerate() {
            (self.0)(
                entity,
                list,
                list_value(line),
                codec,
                FieldKind::ItemLore,
                part_index(index),
            )?;
        }
        Ok(())
    }
}

struct Fields<F> {
    select: F,
    patches: Vec<Patch>,
}

impl<'a, F> Fields<F>
where
    F: FnMut(usize, usize, FieldKind, Option<u16>, &str) -> Result<Selection<'a>, String>,
{
    fn component(
        &mut self,
        tag: Tag<'_>,
        codec: Codec,
        kind: FieldKind,
        part: Option<u16>,
        mut preview: Option<&mut (&mut Preview, &str, usize)>,
    ) -> Result<(), String> {
        let mut index = 0;
        let mut old = Layout::default();
        let mut new = Layout::default();
        let mut dynamic = ComponentFlags::default();
        let mut patches = Vec::new();
        let mut literals = |text: &str, style: &Style| -> Result<Selection<'a>, String> {
            let leaf = index;
            index += 1;
            let editable = eligible(text, kind);
            if let Some((view, name, slot)) = &mut preview {
                let key = editable.then(|| format!("{name}#{slot}:{}:{leaf}", tag.start));
                view.push(key.as_deref(), text, style, false);
            }
            let replacement = if editable {
                (self.select)(tag.start, leaf, kind, part, text)?
            } else {
                None
            };
            let replacement = replacement.filter(|replacement| *replacement != text);
            if let Some(replacement) = replacement {
                check_leaf(kind, text, replacement)?;
            }
            old.add(kind, text);
            new.add(kind, replacement.unwrap_or(text));
            Ok(replacement)
        };
        if matches!(codec, Codec::Legacy) && tag.ty == STRING {
            let Some(text) = tag.string() else {
                return Ok(());
            };
            let trim = text.trim_start();
            if trim.starts_with(['"', '{', '[']) {
                let Ok(raw) = serde_json::from_str::<&RawValue>(text.as_ref()) else {
                    return Ok(());
                };
                let mut json_patches = Vec::new();
                styled_json(
                    raw,
                    0,
                    &mut dynamic,
                    &Style::default(),
                    &mut |raw, text, style| {
                        if let Some(replacement) = literals(text, style)? {
                            json_patches.push((
                                raw,
                                serde_json::to_vec(replacement)
                                    .map_err(|error| error.to_string())?,
                            ));
                        }
                        Ok(())
                    },
                )?;
                if !json_patches.is_empty() {
                    json_patches.sort_unstable_by_key(|(raw, _)| raw.as_ptr() as usize);
                    let mut rewritten = Vec::new();
                    let mut at = 0;
                    for (raw, replacement) in json_patches {
                        let start = raw.as_ptr() as usize - text.as_ptr() as usize;
                        rewritten.extend_from_slice(&text.as_bytes()[at..start]);
                        rewritten.extend_from_slice(&replacement);
                        at = start + raw.len();
                    }
                    rewritten.extend_from_slice(&text.as_bytes()[at..]);
                    let rewritten =
                        std::str::from_utf8(&rewritten).expect("UTF-8 component patches");
                    patches.push(Patch {
                        span: tag.range(),
                        bytes: nbt::encoded_string(rewritten)?,
                    });
                }
            } else if let Some(replacement) = literals(&text, &Style::default())? {
                if replacement.trim_start().starts_with(['"', '{', '[']) {
                    return Err(
                        "A legacy plain string cannot be replaced with a JSON component.".into(),
                    );
                }
                patches.push(Patch {
                    span: tag.range(),
                    bytes: nbt::encoded_string(replacement)?,
                });
            }
        } else {
            styled_direct(
                tag,
                &mut dynamic,
                &Style::default(),
                &mut |leaf, text, style| {
                    if let Some(replacement) = literals(text, style)? {
                        patches.push(Patch {
                            span: leaf.range(),
                            bytes: nbt::encoded_string(replacement)?,
                        });
                    }
                    Ok(())
                },
            )?;
        }
        if dynamic.unresolved
            && let Some((view, _, _)) = preview
        {
            view.unresolved();
        }
        if !patches.is_empty() {
            check_layout(kind, old, new, dynamic.unresolved || dynamic.font)?;
            self.patches.extend(patches);
        }
        Ok(())
    }
}

fn namespaced<'a>(tag: Tag<'a>, full: &[u8], short: &[u8]) -> Option<Tag<'a>> {
    tag.get(full).or_else(|| tag.get(short))
}

fn part_index(index: usize) -> Option<u16> {
    u16::try_from(index + 1).ok()
}

// From 1.21.5, a heterogeneous TAG_List on disk contains only compounds;
// non-compound values are wrapped in a sole empty-name member.
pub(crate) fn list_value(tag: Tag<'_>) -> Tag<'_> {
    let mut members = tag.compound();
    if let Some((b"", value)) = members.next()
        && members.next().is_none()
    {
        value
    } else {
        tag
    }
}

#[derive(Deserialize)]
struct JsonSlots<'a> {
    #[serde(borrow)]
    text: Option<&'a RawValue>,
    #[serde(borrow)]
    extra: Option<&'a RawValue>,
    #[serde(borrow)]
    translate: Option<&'a RawValue>,
    #[serde(borrow)]
    keybind: Option<&'a RawValue>,
    #[serde(borrow)]
    score: Option<&'a RawValue>,
    #[serde(borrow)]
    selector: Option<&'a RawValue>,
    #[serde(borrow)]
    nbt: Option<&'a RawValue>,
    #[serde(borrow)]
    font: Option<&'a RawValue>,
    #[serde(borrow)]
    bold: Option<&'a RawValue>,
}

#[derive(Default)]
struct ComponentFlags {
    unresolved: bool,
    font: bool,
}

impl JsonSlots<'_> {
    fn style(&self, parent: &Style) -> Style {
        Style {
            font: self
                .font
                .and_then(|v| serde_json::from_str::<serde_json::Value>(v.get()).ok())
                .and_then(|v| {
                    v.as_str()
                        .or_else(|| v.get("id")?.as_str())
                        .map(str::to_owned)
                })
                .or_else(|| parent.font.clone()),
            bold: self
                .bold
                .and_then(|v| serde_json::from_str(v.get()).ok())
                .unwrap_or(parent.bold),
        }
    }
}

pub(crate) fn json<'a>(
    raw: &'a RawValue,
    depth: usize,
    dynamic: &mut bool,
    select: &mut impl FnMut(&'a str, &str) -> Result<(), String>,
) -> Result<(), String> {
    let mut flags = ComponentFlags::default();
    styled_json(
        raw,
        depth,
        &mut flags,
        &Style::default(),
        &mut |raw, text, _| select(raw, text),
    )?;
    *dynamic |= flags.unresolved || flags.font;
    Ok(())
}

fn styled_json<'a>(
    raw: &'a RawValue,
    depth: usize,
    dynamic: &mut ComponentFlags,
    style: &Style,
    select: &mut impl FnMut(&'a str, &str, &Style) -> Result<(), String>,
) -> Result<(), String> {
    if depth > 48 {
        return Err("Java text-component nesting exceeds the world-copy limit.".into());
    }
    let raw = raw.get();
    match raw.as_bytes().first() {
        Some(b'"') => {
            if let Ok(text) = serde_json::from_str::<String>(raw) {
                select(raw, &text, style)?;
            }
        }
        Some(b'{') => {
            let Ok(slots) = serde_json::from_str::<JsonSlots>(raw) else {
                dynamic.unresolved = true;
                return Ok(());
            };
            let style = slots.style(style);
            if slots.translate.is_some()
                || slots.keybind.is_some()
                || slots.score.is_some()
                || slots.selector.is_some()
                || slots.nbt.is_some()
            {
                dynamic.unresolved = true;
            } else if let Some(literal) = slots.text.filter(|t| t.get().starts_with('"')) {
                styled_json(literal, depth + 1, dynamic, &style, select)?;
            }
            dynamic.font |= slots.font.is_some();
            if let Some(extra) = slots.extra.filter(|t| t.get().starts_with('['))
                && let Ok(children) = serde_json::from_str::<Vec<&RawValue>>(extra.get())
            {
                for child in children {
                    styled_json(child, depth + 2, dynamic, &style, select)?;
                }
            }
        }
        Some(b'[') => {
            if let Ok(children) = serde_json::from_str::<Vec<&RawValue>>(raw) {
                let first = children
                    .first()
                    .and_then(|raw| serde_json::from_str::<JsonSlots>(raw.get()).ok())
                    .map(|v| v.style(style));
                for child in children {
                    styled_json(
                        child,
                        depth + 1,
                        dynamic,
                        first.as_ref().unwrap_or(style),
                        select,
                    )?;
                }
            }
        }
        _ => dynamic.unresolved = true,
    }
    Ok(())
}

pub(crate) fn direct(
    tag: Tag<'_>,
    dynamic: &mut bool,
    select: &mut impl FnMut(Tag<'_>, &str) -> Result<(), String>,
) -> Result<(), String> {
    let mut flags = ComponentFlags::default();
    styled_direct(tag, &mut flags, &Style::default(), &mut |tag, text, _| {
        select(tag, text)
    })?;
    *dynamic |= flags.unresolved || flags.font;
    Ok(())
}

fn styled_direct(
    tag: Tag<'_>,
    dynamic: &mut ComponentFlags,
    style: &Style,
    select: &mut impl FnMut(Tag<'_>, &str, &Style) -> Result<(), String>,
) -> Result<(), String> {
    match tag.ty {
        STRING => {
            if let Some(text) = tag.string() {
                select(tag, &text, style)?;
            }
        }
        COMPOUND => {
            let mut text = None;
            let mut extra = None;
            let style = style.tag(tag);
            let mut resolved = true;
            for (key, member) in tag.compound() {
                match key {
                    b"text" if text.is_none() => text = Some(member),
                    b"text" => resolved = false,
                    b"extra" if extra.is_none() => extra = Some(member),
                    b"extra" => {
                        dynamic.unresolved = true;
                        extra = None;
                    }
                    b"translate" | b"keybind" | b"score" | b"selector" | b"nbt" => resolved = false,
                    b"font" => dynamic.font = true,
                    _ => {}
                }
            }
            dynamic.unresolved |= !resolved;
            if resolved && let Some(literal) = text.filter(|tag| tag.ty == STRING) {
                styled_direct(literal, dynamic, &style, select)?;
            }
            if let Some(extra) = extra.filter(|tag| tag.ty == LIST) {
                for child in extra.list() {
                    styled_direct(list_value(child), dynamic, &style, select)?;
                }
            }
        }
        LIST => {
            let first = tag.list().next().map(|v| style.tag(list_value(v)));
            for child in tag.list() {
                styled_direct(
                    list_value(child),
                    dynamic,
                    first.as_ref().unwrap_or(style),
                    select,
                )?;
            }
        }
        _ => dynamic.unresolved = true,
    }
    Ok(())
}

pub(super) fn eligible(text: &str, kind: FieldKind) -> bool {
    text.chars().any(char::is_alphabetic) && visible(text, kind)
}

pub(super) fn visible(text: &str, kind: FieldKind) -> bool {
    // Keep numbers, dates and countdowns, but leave decorative separators intact.
    text.len() <= kind.max_units() * 4
        && text.chars().any(char::is_alphanumeric)
        && !text
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
}

pub(super) fn check_suggestion(kind: FieldKind, source: &str, text: &str) -> Result<(), String> {
    check_leaf(kind, source, text)?;
    let mut layout = Layout::default();
    layout.add(kind, text);
    check_layout(kind, Layout::default(), layout, false)
}

fn check_leaf(kind: FieldKind, source: &str, text: &str) -> Result<(), String> {
    if text.trim().is_empty()
        || text.len() > kind.max_units() * 4
        || text.chars().any(|ch| ch.is_control() && ch != '\n')
        || text.encode_utf16().count() > kind.max_units()
        || text.bytes().filter(|&byte| byte == b'\n').count() >= kind.max_lines()
    {
        return Err("World text is blank or exceeds the field's character or line limit.".into());
    }
    if crate::placeholder::has_placeholder(source) || crate::placeholder::has_placeholder(text) {
        let before = crate::placeholder::protect(source);
        let after = crate::placeholder::protect(text);
        // Real line breaks may change on multi-line components; formatting,
        // variables and Java formatting arguments must remain in order.
        let before = before
            .placeholders
            .iter()
            .filter(|p| p.original != "\n")
            .map(|p| &p.original);
        let after = after
            .placeholders
            .iter()
            .filter(|p| p.original != "\n")
            .map(|p| &p.original);
        if before.ne(after) {
            return Err("World text changed a formatting code or placeholder.".into());
        }
    }
    Ok(())
}

// Conservative width estimates for vanilla fonts, not a promise about custom
// resource-pack fonts. Budgets are checked for the whole sign line/book page,
// not just its individually editable rich-text fragments.
#[derive(Default)]
struct Layout {
    units: usize,
    breaks: usize,
    column: usize,
    widest: usize,
    word: usize,
    spaces: usize,
}

impl Layout {
    fn add(&mut self, kind: FieldKind, text: &str) {
        self.units += text.encode_utf16().count();
        let mut chars = text.chars();
        while let Some(ch) = chars.next() {
            if ch == '§' {
                chars.next();
                continue;
            }
            if ch == '\n' {
                self.flush_word();
                self.new_line();
                continue;
            }
            let width = if ch == ' ' {
                4
            } else if ch.is_ascii() {
                7
            } else if ('가'..='힣').contains(&ch) {
                // Both legacy glyph sizes and the Unihex Hangul override
                // advance by eight pixels for an unstyled syllable.
                8
            } else {
                12
            };
            if kind == FieldKind::BookPage {
                if ch.is_whitespace() {
                    self.flush_word();
                    self.spaces += width;
                } else {
                    if self.word + width > Self::BOOK_WIDTH {
                        self.flush_word();
                        self.new_line();
                    }
                    self.word += width;
                }
            } else {
                self.column += width;
                self.widest = self.widest.max(self.column);
            }
        }
    }

    const BOOK_WIDTH: usize = 114;

    fn new_line(&mut self) {
        self.breaks += 1;
        self.column = 0;
        self.spaces = 0;
    }

    fn flush_word(&mut self) {
        if self.word == 0 {
            return;
        }
        if self.column + self.spaces + self.word > Self::BOOK_WIDTH {
            self.new_line();
        }
        self.column += self.spaces + self.word;
        self.widest = self.widest.max(self.column);
        self.word = 0;
        self.spaces = 0;
    }
}

fn check_layout(
    kind: FieldKind,
    mut old: Layout,
    mut new: Layout,
    dynamic: bool,
) -> Result<(), String> {
    old.flush_word();
    new.flush_word();
    let max_px = match kind {
        FieldKind::Sign => 90,
        FieldKind::HangingSign => 60,
        _ => usize::MAX,
    };
    if new.units > kind.max_units()
        || new.breaks >= kind.max_lines()
        || new.widest > max_px
        || (dynamic
            && (new.units > old.units || new.widest > old.widest || new.breaks > old.breaks))
    {
        return Err("Edited Minecraft text exceeds the whole line/page's space; shorten it or leave that field unchanged.".into());
    }
    Ok(())
}
