use super::*;
use crate::world::{
    fields::{Codec, list_value},
    nbt::{self, COMPOUND, LIST, STRING},
    preview::Style,
};
use datapack::world::Source;

impl Report {
    pub(in crate::world) fn chunk(
        &mut self,
        path: &Path,
        slot: usize,
        bytes: &[u8],
        contents: Contents,
        version: i32,
    ) -> Result<(), String> {
        self.preview.reset();
        let mut edits = Components {
            pack: self,
            patches: Vec::new(),
            promoted: BTreeSet::new(),
            bytes,
        };
        fields::components(
            bytes,
            contents,
            version,
            true,
            |object, parent, tag, codec, kind, part| {
                edits.pack.preview.begin(object.start, kind, part);
                edits.pack.plan.scenes.block(path, slot, object, kind, part);
                if let Codec::BookName { modern } = codec {
                    return edits.book_name(tag, modern);
                }
                if matches!(codec, Codec::Command | Codec::Legacy) && tag.ty == STRING {
                    let input = if matches!(codec, Codec::Command) {
                        Source::Block
                    } else {
                        Source::Json
                    };
                    return edits.encoded(tag, input, kind);
                }
                edits.direct(parent, tag, kind, &Style::default())
            },
        )?;
        if !edits.patches.is_empty() {
            edits.patches.sort_by_key(|patch| patch.span.start);
            edits
                .pack
                .plan
                .regions
                .entry(path.to_owned())
                .or_default()
                .insert(slot, edits.patches);
        }
        Ok(())
    }

    pub(super) fn text(
        &mut self,
        source: &str,
        input: Source<'_>,
        kind: FieldKind,
    ) -> Result<Vec<Patch>, String> {
        let mut patches = Vec::new();
        if matches!(input, Source::Function(_) | Source::Block) {
            self.preview.reset();
        }
        let mut previous: Option<(usize, String, &str, String)> = None;
        datapack::world::visit(
            source,
            input,
            self.plan.modern_components,
            |text, reference, mut span, named, site| {
                let source = site.source;
                self.plan.scenes.site(input, site);
                let kind = match site.category {
                    "name" => FieldKind::ItemName,
                    "display" => FieldKind::DisplayText,
                    "sign" => FieldKind::Sign,
                    "hanging_sign" => FieldKind::HangingSign,
                    _ if site.clicked => FieldKind::Language,
                    _ => kind,
                };
                let style = Style {
                    font: site.font.map(str::to_owned),
                    bold: site.bold,
                };
                if !site.clicked && matches!(input, Source::Function(_) | Source::Block) {
                    let part = site
                        .row
                        .map(|(side, n)| n as u16 + if side == "back" { 4 } else { 0 });
                    self.preview.begin(site.line, kind, part);
                }
                if site.dynamic {
                    if !site.clicked {
                        self.preview.unresolved();
                    }
                    return Ok(());
                }
                let (key, args) = if reference {
                    self.reference(text)?;
                    (text.to_owned(), Vec::new())
                } else if site.macro_line && text.contains("$(") {
                    if !self.options.force || !fields::eligible(text, kind) {
                        return Ok(());
                    }
                    let Some((template, args)) = macro_template(text) else {
                        return Ok(());
                    };
                    // Only literal substitutions in quoted strings are safe here.
                    let token = &source[span.clone()];
                    if !token.starts_with(['"', '\'']) || token.matches("$(").count() != args.len()
                    {
                        return Ok(());
                    }
                    (self.insert_literal(kind, template)?, args)
                } else {
                    let Some(key) = self.literal(text, kind)? else {
                        self.preview.push(None, text, &style, site.clicked);
                        return Ok(());
                    };
                    (key, Vec::new())
                };
                self.preview.push(Some(&key), text, &style, site.clicked);
                if let Some(target) = site.title_target {
                    if let Some((line, other, role, prior)) = &previous
                        && *line + 1 == site.line
                        && other == target
                        && *role != site.category
                    {
                        self.plan.scenes.pair(prior, &key, &self.references);
                    }
                    previous = Some((site.line, target.to_owned(), site.category, key.clone()));
                }
                if reference {
                    return Ok(());
                }
                let mut content = format!("\"translate\":\"{key}\"");
                if self.fallback {
                    let value =
                        serde_json::to_string(&self.plan.generated[&key]).map_err(detail)?;
                    content.push_str(&format!(",\"fallback\":{value}"));
                }
                if !args.is_empty() {
                    // Variables are validated identifiers. Use the original
                    // quote so SNBT substitution sees the same delimiters.
                    let quote = char::from(source.as_bytes()[span.start]);
                    let with = args.join(&format!("{quote},{quote}"));
                    content.push_str(&format!(",\"with\":[{quote}{with}{quote}]"));
                }
                let replacement = if named {
                    // The parser identified a literal member. Check its exact key
                    // spelling before replacing the key and value together.
                    let left = source[..span.start]
                        .trim_end()
                        .strip_suffix(':')
                        .ok_or(INVALID)?
                        .trim_end();
                    let before = ["\"text\"", "'text'", "text"]
                        .into_iter()
                        .find_map(|name| left.strip_suffix(name))
                        .ok_or(INVALID)?;
                    span.start = before.len();
                    content
                } else {
                    format!("{{{content}}}")
                };
                let (span, replacement) = site.lift(span, replacement).ok_or(INVALID)?;
                patches.push(Patch {
                    span,
                    bytes: replacement.into_bytes(),
                });
                Ok(())
            },
        )?;
        patches.sort_by_key(|patch| patch.span.start);
        Ok(patches)
    }
}

// Function macros are expanded before the command is parsed. Keep the
// actual variables in the function and expose only indexed slots to translators.
fn macro_template(mut text: &str) -> Option<(String, Vec<&str>)> {
    let mut args = Vec::new();
    let mut template = String::new();
    let mut prose = false;
    while let Some((before, tail)) = text.split_once("$(") {
        let (name, rest) = tail.split_once(')')?;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        prose |= before.chars().any(char::is_alphabetic);
        template.push_str(&before.replace('%', "%%"));
        args.push(&text[before.len()..text.len() - rest.len()]);
        template.push_str(&format!("%{}$s", args.len()));
        text = rest;
    }
    if !prose && !text.chars().any(char::is_alphabetic) {
        return None;
    }
    template.push_str(&text.replace('%', "%%"));
    Some((template, args))
}

struct Components<'a> {
    pack: &'a mut Report,
    patches: Vec<Patch>,
    promoted: BTreeSet<usize>,
    bytes: &'a [u8],
}

impl Components<'_> {
    fn encoded(&mut self, tag: Tag<'_>, input: Source<'_>, kind: FieldKind) -> Result<(), String> {
        let Some(source) = tag.string() else {
            return Ok(());
        };
        if matches!(input, Source::Json)
            && (!source.trim_start().starts_with(['"', '[', '{'])
                || serde_json::from_str::<&serde_json::value::RawValue>(&source).is_err())
        {
            return Ok(());
        }
        if matches!(input, Source::Block) {
            self.pack.plan.scenes.block_calls(&source)?;
        }
        let patches = self.pack.text(&source, input, kind)?;
        if !patches.is_empty() {
            let data = apply_patches(source.as_bytes(), &patches)?;
            self.patches.push(Patch {
                span: tag.range(),
                bytes: nbt::encoded_string(std::str::from_utf8(&data).map_err(detail)?)?,
            });
        }
        Ok(())
    }

    // A written book's title is a plain string. Keep it intact and use the
    // item's display component instead. Never bypass a filtered title.
    fn book_name(&mut self, book: Tag<'_>, modern: bool) -> Result<(), String> {
        let kind = FieldKind::ItemName;
        let (parent, name, title, wrap) = if let Some(tags) = book.get(b"components") {
            if let Some(name) = tags
                .get(b"minecraft:custom_name")
                .or_else(|| tags.get(b"custom_name"))
            {
                return if modern {
                    self.direct(tags, name, kind, &Style::default())
                } else {
                    self.encoded(name, Source::Json, kind)
                };
            }
            let Some(title) = tags
                .get(b"minecraft:written_book_content")
                .or_else(|| tags.get(b"written_book_content"))
                .and_then(|c| c.get(b"title"))
            else {
                return Ok(());
            };
            if title.get(b"filtered").is_some()
                || tags.get(b"minecraft:item_name").is_some()
                || tags.get(b"item_name").is_some()
            {
                return Ok(());
            }
            (
                tags,
                "minecraft:custom_name",
                title.get(b"raw").unwrap_or(title),
                false,
            )
        } else if let Some(tag) = book.get(b"tag") {
            let display = tag.get(b"display");
            if let Some(name) = display.and_then(|d| d.get(b"Name")) {
                return self.encoded(name, Source::Json, kind);
            }
            let Some(title) = tag.get(b"title") else {
                return Ok(());
            };
            if tag.get(b"filtered_title").is_some() {
                return Ok(());
            }
            (display.unwrap_or(tag), "Name", title, display.is_none())
        } else {
            return Ok(());
        };
        if parent.ty != COMPOUND {
            return Ok(());
        }
        let Some(text) = title.string() else {
            return Ok(());
        };
        let Some(key) = self.pack.literal(&text, kind)? else {
            return Ok(());
        };
        let mut bytes = Vec::new();
        if wrap {
            bytes.push(COMPOUND);
            bytes.extend(nbt::encoded_string("display")?);
        }
        if name != "Name" && modern {
            bytes.push(COMPOUND);
            bytes.extend(nbt::encoded_string(name)?);
            bytes.push(STRING);
            bytes.extend(self.pack.member(&key)?);
            bytes.push(0);
        } else {
            let mut component = serde_json::json!({"translate":key});
            if self.pack.fallback {
                component["fallback"] = serde_json::json!(self.pack.plan.generated[&key]);
            }
            bytes.push(STRING);
            bytes.extend(nbt::encoded_string(name)?);
            bytes.extend(nbt::encoded_string(&component.to_string())?);
        }
        if wrap {
            bytes.push(0);
        }
        let end = parent.range().end - 1;
        self.patches.push(Patch {
            span: end..end,
            bytes,
        });
        Ok(())
    }

    fn visible(
        &mut self,
        text: &str,
        kind: FieldKind,
        style: &Style,
    ) -> Result<Option<String>, String> {
        let key = self.pack.literal(text, kind)?;
        self.pack.preview.push(key.as_deref(), text, style, false);
        Ok(key)
    }

    fn direct(
        &mut self,
        parent: Tag<'_>,
        tag: Tag<'_>,
        kind: FieldKind,
        style: &Style,
    ) -> Result<(), String> {
        match tag.ty {
            COMPOUND => {
                let style = style.tag(tag);
                if [b"selector".as_slice(), b"score", b"keybind", b"nbt"]
                    .iter()
                    .any(|key| tag.get(key).is_some())
                {
                    self.pack.preview.unresolved();
                }
                if let Some(key) = tag.get(b"translate").and_then(Tag::string) {
                    self.pack.reference(&key)?;
                    self.pack.preview.push(Some(&key), "", &style, false);
                    if let Some(args) = tag.get(b"with") {
                        self.pack.preview.unresolved();
                        for child in args.list() {
                            self.direct(args, list_value(child), kind, &style)?;
                        }
                    }
                } else if [
                    b"type".as_slice(),
                    b"selector",
                    b"keybind",
                    b"score",
                    b"nbt",
                ]
                .iter()
                .all(|key| tag.get(key).is_none())
                    && let Some(literal) = tag.get(b"text")
                    && let Some(value) = literal.string()
                    && let Some(key) = self.visible(&value, kind, &style)?
                {
                    // Replace the named TAG_String "text", keeping all siblings.
                    self.patches.push(Patch {
                        span: literal.start - 6..literal.range().end,
                        bytes: self.pack.member(&key)?,
                    });
                }
                if let Some(extra) = tag.get(b"extra").filter(|v| v.ty == LIST) {
                    for child in extra.list() {
                        self.direct(extra, list_value(child), kind, &style)?;
                    }
                }
                if let Some(click) = tag.get(b"click_event")
                    && click.get(b"action").and_then(Tag::string).as_deref() == Some("run_command")
                    && let Some(command) = click.get(b"command")
                {
                    self.encoded(command, Source::Click, FieldKind::Language)?;
                    self.pack.plan.scenes.end_click();
                }
            }
            LIST => {
                let inherited = tag
                    .list()
                    .next()
                    .map(|first| style.tag(list_value(first)))
                    .unwrap_or_default();
                for child in tag.list() {
                    self.direct(tag, list_value(child), kind, &inherited)?;
                }
            }
            STRING => {
                if let Some(text) = tag.string()
                    && let Some(key) = self.visible(&text, kind, style)?
                {
                    self.string(parent, tag, &key)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn string(&mut self, parent: Tag<'_>, tag: Tag<'_>, key: &str) -> Result<(), String> {
        let mut span = tag.range();
        let mut bytes = vec![STRING];
        bytes.extend(self.pack.member(key)?);
        bytes.push(0);
        if parent.ty == LIST && self.bytes[parent.start] == STRING {
            // Promote the entire list. Keep untouched entries as empty-name
            // wrappers (Java's mixed-list encoding), including blank sign lines.
            if self.promoted.insert(parent.start) {
                self.patches.push(Patch {
                    span: parent.start..parent.start + 1,
                    bytes: vec![COMPOUND],
                });
                for child in parent.list() {
                    let mut wrapped = vec![STRING, 0, 0];
                    wrapped.extend_from_slice(&self.bytes[child.range()]);
                    wrapped.push(0);
                    self.patches.push(Patch {
                        span: child.range(),
                        bytes: wrapped,
                    });
                }
            }
            self.patches
                .iter_mut()
                .rev()
                .find(|p| p.span == span)
                .ok_or(NOT_REVIEWED)?
                .bytes = bytes;
            return Ok(());
        }
        if parent.ty == LIST {
            // list_value unwrapped a sole empty-name member.
            span.start -= 3;
            span.end += 1;
        } else {
            let name = parent
                .compound()
                .find(|(_, child)| child.start == tag.start)
                .ok_or(NOT_REVIEWED)?
                .0;
            span.start -= name.len() + 3;
            let mut named = vec![COMPOUND];
            named.extend_from_slice(&self.bytes[span.start + 1..tag.start]);
            named.extend(bytes);
            bytes = named;
        }
        self.patches.push(Patch { span, bytes });
        Ok(())
    }
}

impl Report {
    fn member(&self, key: &str) -> Result<Vec<u8>, String> {
        let mut bytes = nbt::encoded_string("translate")?;
        bytes.extend(nbt::encoded_string(key)?);
        if self.fallback {
            bytes.push(STRING);
            bytes.extend(nbt::encoded_string("fallback")?);
            bytes.extend(nbt::encoded_string(&self.plan.generated[key])?);
        }
        Ok(bytes)
    }
}
