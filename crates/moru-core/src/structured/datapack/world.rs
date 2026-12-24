//! Locate translation keys and replace literal components in place. Only
//! change the content field, keeping command selectors, styles and events.
use super::{
    command,
    value::{self, Kind, Value},
};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(crate) enum Source<'a> {
    Json,
    Function(&'a str),
    Block,
}

pub(crate) struct Site {
    pub line: usize,
    pub category: &'static str,
    pub macro_line: bool,
}

pub(crate) fn visit(
    source: &str,
    input: Source<'_>,
    mut emit: impl FnMut(&str, bool, Range<usize>, bool, Option<&Site>) -> Result<(), String>,
) -> Result<(), String> {
    if matches!(input, Source::Json) {
        let value = value::parse_json(source, 0).map_err(|err| err.to_string())?;
        return component(value, 0, &mut |text, reference, range, named| {
            emit(text, reference, range, named, None)
        });
    }
    // Only a single command can run from a block.
    if matches!(input, Source::Block) && source.contains(['\n', '\r']) {
        return Ok(());
    }
    command::lines(source, |line, raw, map| {
        let command::SourceMap::Direct(base) = map else {
            return Ok(());
        };
        let macro_line = matches!(input, Source::Function(_)) && raw.starts_with('$');
        let command = if macro_line {
            raw[1..].trim_ascii_start()
        } else if matches!(input, Source::Block) {
            raw.strip_prefix('/').unwrap_or(raw)
        } else {
            raw
        };
        let Some(argument) = command::component_argument(command) else {
            return Ok(());
        };
        let value = match value::parse_command(argument, raw.len() - argument.len()) {
            Ok(value) => value,
            // Whole components built at runtime cannot be parsed safely.
            Err(_) if macro_line || matches!(input, Source::Block) => return Ok(()),
            Err(error) => return Err(format!("mcfunction line {line}: {error}")),
        };
        let prefix = &raw[..value.start];
        let category = match prefix.split_ascii_whitespace().next_back() {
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
        let site = Site {
            line,
            category,
            macro_line,
        };
        component(value, base, &mut |text, reference, range, named| {
            if macro_line && reference && text.contains("$(") {
                return Ok(());
            }
            emit(text, reference, range, named, Some(&site))
        })
    })
}

fn component(
    value: Value<'_>,
    base: usize,
    emit: &mut impl FnMut(&str, bool, Range<usize>, bool) -> Result<(), String>,
) -> Result<(), String> {
    let mut entry = |slot: Value<'_>, reference, named| -> Result<(), String> {
        if let Some(text) = slot.text()? {
            let span = slot.range();
            emit(&text, reference, base + span.start..base + span.end, named)?;
        }
        Ok(())
    };
    match value.kind {
        Kind::String => entry(value, false, false)?,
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
            ])?;
            if let Some(key) = key {
                entry(key, true, false)?;
                if let Some(args) = args {
                    component(args, base, emit)?;
                }
            } else if let Some(text) = literal
                && [ty, score, selector, bind, nbt, args, fallback]
                    .iter()
                    .all(Option::is_none)
            {
                entry(text, false, true)?;
            }
            if let Some(extra) = extra {
                component(extra, base, emit)?;
            }
        }
        Kind::List => {
            let mut values = Vec::new();
            value.items(|v| {
                values.push(v);
                Ok(())
            })?;
            for child in values {
                component(child, base, emit)?;
            }
        }
        Kind::Other => {}
    }
    Ok(())
}
