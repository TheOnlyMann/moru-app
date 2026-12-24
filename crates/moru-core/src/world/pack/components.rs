use super::*;
use crate::world::{
    fields::{Codec, list_value},
    nbt::{self, COMPOUND, LIST, STRING},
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
            |object, parent, tag, codec, kind, part| {
                edits.pack.plan.scenes.block(path, slot, object, kind, part);
                if matches!(codec, Codec::Command | Codec::Legacy) && tag.ty == STRING {
                    let Some(source) = tag.string() else {
                        return Ok(());
                    };
                    let input = if matches!(codec, Codec::Command) {
                        edits.pack.plan.scenes.block_calls(&source)?;
                        Source::Block
                    } else if source.trim_start().starts_with(['"', '[', '{'])
                        && serde_json::from_str::<&serde_json::value::RawValue>(&source).is_ok()
                    {
                        Source::Json
                    } else {
                        return Ok(());
                    };
                    let patches = edits.pack.text(&source, input, kind)?;
                    if !patches.is_empty() {
                        let data = apply_patches(source.as_bytes(), &patches)?;
                        edits.patches.push(Patch {
                            span: tag.range(),
                            bytes: nbt::encoded_string(
                                std::str::from_utf8(&data).map_err(detail)?,
                            )?,
                        });
                    }
                    return Ok(());
                }
                edits.direct(parent, tag, kind)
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
        datapack::world::visit(source, input, |text, reference, mut span, named, site| {
            if let (Source::Function(id), Some(site)) = (input, site) {
                self.plan.scenes.command(id, site.line, site.category);
            }
            if reference {
                return self.reference(text);
            }
            let (key, args) = if site.is_some_and(|s| s.macro_line) && text.contains("$(") {
                if !self.options.force || !fields::eligible(text, kind) {
                    return Ok(());
                }
                let Some((template, args)) = macro_template(text) else {
                    return Ok(());
                };
                // Only literal substitutions in quoted strings are safe here.
                let token = &source[span.clone()];
                if !token.starts_with(['"', '\'']) || token.matches("$(").count() != args.len() {
                    return Ok(());
                }
                (self.insert_literal(kind, template)?, args)
            } else {
                let Some(key) = self.literal(text, kind)? else {
                    return Ok(());
                };
                (key, Vec::new())
            };
            let mut content = format!("\"translate\":\"{key}\"");
            if self.fallback {
                let value = serde_json::to_string(&self.plan.generated[&key]).map_err(detail)?;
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
            patches.push(Patch {
                span,
                bytes: replacement.into_bytes(),
            });
            Ok(())
        })?;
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
    fn direct(&mut self, parent: Tag<'_>, tag: Tag<'_>, kind: FieldKind) -> Result<(), String> {
        match tag.ty {
            COMPOUND => {
                if let Some(key) = tag.get(b"translate").and_then(Tag::string) {
                    self.pack.reference(&key)?;
                    if let Some(args) = tag.get(b"with") {
                        self.direct(tag, args, kind)?;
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
                    && let Some(key) = self.pack.literal(&value, kind)?
                {
                    // Replace the named TAG_String "text", keeping all siblings.
                    self.patches.push(Patch {
                        span: literal.start - 6..literal.range().end,
                        bytes: self.pack.member(&key)?,
                    });
                }
                if let Some(extra) = tag.get(b"extra").filter(|v| v.ty == LIST) {
                    self.direct(tag, extra, kind)?;
                }
            }
            LIST => {
                for child in tag.list() {
                    self.direct(tag, list_value(child), kind)?;
                }
            }
            STRING => {
                if let Some(text) = tag.string()
                    && let Some(key) = self.pack.literal(&text, kind)?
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
