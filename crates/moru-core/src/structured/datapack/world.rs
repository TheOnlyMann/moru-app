//! Locate visible components. Track decoded strings back to their enclosing
//! tokens so nested commands can be edited without rebuilding the command.
use super::{
    command::{self, SourceMap},
    value::{self, Kind, Value},
};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Json,
    Function(&'a str),
    Block,
    Click,
}

#[derive(Clone, Copy)]
pub(crate) struct Site<'a> {
    pub line: usize,
    pub category: &'static str,
    pub macro_line: bool,
    pub clicked: bool,
    pub dynamic: bool,
    pub font: Option<&'a str>,
    pub bold: bool,
    pub coords: Option<[&'a str; 3]>,
    pub row: Option<(&'static str, usize)>,
    pub title_target: Option<&'a str>,
    pub source: &'a str,
    map: SourceMap<'a>,
    modern: bool,
    depth: u8,
}

impl Site<'_> {
    pub(crate) fn lift(&self, range: Range<usize>, text: String) -> Option<(Range<usize>, String)> {
        match self.map {
            SourceMap::Direct(base) => Some((base + range.start..base + range.end, text)),
            SourceMap::Nested(layer) => layer.lift(range, text),
            SourceMap::Continued(_) => None,
        }
    }
}

type Emit<'a> = dyn FnMut(&str, bool, Range<usize>, bool, Site<'_>) -> Result<(), String> + 'a;

pub(crate) fn visit(
    source: &str,
    input: Source<'_>,
    modern: bool,
    mut emit: impl FnMut(&str, bool, Range<usize>, bool, Site<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let site = Site {
        line: 1,
        category: "",
        macro_line: false,
        clicked: matches!(input, Source::Click),
        dynamic: false,
        font: None,
        bold: false,
        coords: None,
        row: None,
        title_target: None,
        source,
        map: SourceMap::Direct(0),
        modern,
        depth: 0,
    };
    if matches!(input, Source::Json) {
        let value = value::parse_json(source, 0).map_err(|err| err.to_string())?;
        return component(value, site, &mut emit);
    }
    if !matches!(input, Source::Function(_)) && source.contains(['\n', '\r']) {
        return Ok(());
    }
    command::lines(source, |line, raw, map| {
        if !matches!(map, SourceMap::Direct(_)) {
            return Ok(());
        }
        let function = matches!(input, Source::Function(_));
        let macro_line = function && raw.starts_with('$');
        let command = if macro_line {
            raw[1..].trim_ascii_start()
        } else if !function {
            raw.strip_prefix('/').unwrap_or(raw)
        } else {
            raw
        };
        visible_command(
            command,
            Site {
                source: raw,
                line,
                macro_line,
                map,
                ..site
            },
            function && !macro_line,
            &mut emit,
        )
    })
}

fn visible_command<'a>(
    command: &'a str,
    mut site: Site<'a>,
    strict: bool,
    emit: &mut Emit<'_>,
) -> Result<(), String> {
    if let Some(argument) = command::component_argument(command) {
        let value = match value::parse_command(argument, site.source.len() - argument.len()) {
            Ok(v) => v,
            Err(e) if strict => return Err(format!("mcfunction line {}: {e}", site.line)),
            Err(_) => return Ok(()),
        };
        let prefix = site.source[..value.start].trim_ascii_end();
        site.category = match prefix.split_ascii_whitespace().next_back() {
            Some("title") => "title",
            Some("subtitle") => "subtitle",
            Some("actionbar") => "actionbar",
            _ if prefix
                .split_ascii_whitespace()
                .any(|s| s.ends_with("bossbar")) =>
            {
                "bossbar"
            }
            _ => "chat",
        };
        if !site.clicked && matches!(site.category, "title" | "subtitle") {
            site.title_target = prefix.strip_suffix(site.category);
        }
        return component(value, site, emit);
    }
    if site.clicked {
        return Ok(());
    }
    let Some(place) = command::placement(command) else {
        return Ok(());
    };
    let base = site.source.len() - command.len() + place.start;
    let Ok(tag) = value::parse_command(place.nbt, base) else {
        return Ok(());
    };
    site.coords = Some(place.coords);
    if place.sign {
        site.category = if place.id.ends_with("hanging_sign") {
            "hanging_sign"
        } else {
            "sign"
        };
        for (name, side) in [("front_text", "front"), ("back_text", "back")] {
            if let [Some(face)] = tag.fields([name])?
                && let [Some(lines)] = face.fields(["messages"])?
            {
                for (index, child) in children(lines)?.into_iter().take(4).enumerate() {
                    site.row = Some((side, index + 1));
                    embedded(child, site, emit)?;
                }
            }
        }
        for (i, line) in tag
            .fields(["Text1", "Text2", "Text3", "Text4"])?
            .into_iter()
            .enumerate()
        {
            if let Some(line) = line {
                site.row = Some(("front", i + 1));
                embedded(
                    line,
                    Site {
                        modern: false,
                        ..site
                    },
                    emit,
                )?;
            }
        }
    } else {
        let [name, alias, text] = tag.fields(["CustomName", "custom_name", "text"])?;
        if let Some(name) = name.or(alias) {
            embedded(
                name,
                Site {
                    category: "name",
                    ..site
                },
                emit,
            )?;
        }
        if place.id == "text_display"
            && let Some(text) = text
        {
            embedded(
                text,
                Site {
                    category: "display",
                    ..site
                },
                emit,
            )?;
        }
    }
    Ok(())
}

// Before 1.21.5 the NBT field contains a quoted JSON document.
fn embedded(value: Value<'_>, site: Site<'_>, emit: &mut Emit<'_>) -> Result<(), String> {
    if site.modern {
        return component(value, site, emit);
    }
    if let Some(layer) = value.layer(site.map)
        && let Ok(json) = value::parse_json(&layer.text, 0)
    {
        component(
            json,
            Site {
                source: &layer.text,
                map: SourceMap::Nested(&layer),
                ..site
            },
            emit,
        )?;
    }
    Ok(())
}

fn children(value: Value<'_>) -> Result<Vec<Value<'_>>, String> {
    let mut values = Vec::new();
    value.items(|child| {
        values.push(child);
        Ok(())
    })?;
    Ok(values)
}

fn style(value: Value<'_>) -> Result<(Option<std::borrow::Cow<'_, str>>, Option<bool>), String> {
    let [font, bold] = value.fields(["font", "bold"])?;
    let font = match font {
        Some(v) if v.kind == Kind::Object => v.fields(["id"])?[0],
        other => other,
    };
    Ok((
        font.map(|v| v.text()).transpose()?.flatten(),
        bold.map(|v| matches!(v.raw, "true" | "1b" | "1B" | "1")),
    ))
}

// An array used as one component inherits its first child's style.
// Siblings in extra/with inherit from the parent instead.
fn children_or_single(value: Value<'_>, site: Site<'_>, emit: &mut Emit<'_>) -> Result<(), String> {
    if value.kind == Kind::List {
        for child in children(value)? {
            component(child, site, emit)?;
        }
        Ok(())
    } else {
        component(value, site, emit)
    }
}

fn component(value: Value<'_>, site: Site<'_>, emit: &mut Emit<'_>) -> Result<(), String> {
    fn entry(
        slot: Value<'_>,
        reference: bool,
        named: bool,
        site: Site<'_>,
        emit: &mut Emit<'_>,
    ) -> Result<(), String> {
        if let Some(text) = slot.text()? {
            if site.macro_line && reference && text.contains("$(") {
                return Ok(());
            }
            emit(&text, reference, slot.range(), named, site)?;
        }
        Ok(())
    }
    match value.kind {
        Kind::String => entry(value, false, false, site, emit)?,
        Kind::Object => {
            let [
                literal,
                key,
                extra,
                args,
                ty,
                score,
                selector,
                bind,
                nbt,
                fallback,
                click,
                legacy,
            ] = value.fields([
                "text",
                "translate",
                "extra",
                "with",
                "type",
                "score",
                "selector",
                "keybind",
                "nbt",
                "fallback",
                "click_event",
                "clickEvent",
            ])?;
            let (font, bold) = style(value)?;
            let site = Site {
                font: font.as_deref().or(site.font),
                bold: bold.unwrap_or(site.bold),
                ..site
            };
            if [score, selector, bind, nbt, args]
                .iter()
                .any(Option::is_some)
            {
                emit(
                    "",
                    false,
                    value.range(),
                    false,
                    Site {
                        dynamic: true,
                        ..site
                    },
                )?;
            }
            if let Some(key) = key {
                entry(key, true, false, site, emit)?;
                if let Some(args) = args {
                    children_or_single(args, site, emit)?;
                }
            } else if let Some(text) = literal
                && [ty, score, selector, bind, nbt, args, fallback]
                    .iter()
                    .all(Option::is_none)
            {
                entry(text, false, true, site, emit)?;
            }
            if let Some(extra) = extra {
                children_or_single(extra, site, emit)?;
            }
            // Only the command's displayed argument is a translation target.
            // Never interpret open_url, suggest_command, or arbitrary values.
            if site.depth < 3
                && let Some(click) = click.or(legacy)
                && let [Some(action), Some(command)] =
                    click.fields(["action", if legacy.is_some() { "value" } else { "command" }])?
                && action.text()?.as_deref() == Some("run_command")
                && let Some(layer) = command.layer(site.map)
                && !layer.text.contains(['\r', '\n'])
            {
                let raw = layer.text.trim_ascii_start();
                visible_command(
                    raw.strip_prefix('/').unwrap_or(raw),
                    Site {
                        source: &layer.text,
                        map: SourceMap::Nested(&layer),
                        clicked: true,
                        font: None,
                        bold: false,
                        depth: site.depth + 1,
                        title_target: None,
                        ..site
                    },
                    false,
                    emit,
                )?;
            }
        }
        Kind::List => {
            let children = children(value)?;
            let (font, bold) = match children.first() {
                Some(first) if first.kind == Kind::Object => style(*first)?,
                _ => (None, None),
            };
            let inherited = Site {
                font: font.as_deref().or(site.font),
                bold: bold.unwrap_or(site.bold),
                ..site
            };
            for child in children {
                component(child, inherited, emit)?;
            }
        }
        Kind::Other => {}
    }
    Ok(())
}
