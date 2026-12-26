//! Local review metadata. Keep display fragments, never raw commands or NBT.
use super::{FieldKind, nbt::Tag};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Cursor, Read, Write},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use zip::ZipArchive;

mod client;

#[derive(Debug, Default, Serialize)]
pub struct Preview {
    pub surfaces: Vec<Surface>,
    pub fonts: BTreeMap<String, Vec<serde_json::Value>>,
    pub assets: BTreeMap<String, String>,
    pub truncated: bool,
    pub client: Option<client::Version>,
    pub editable_fonts: BTreeSet<String>,
    #[serde(skip)]
    bytes: usize,
    #[serde(skip)]
    current: Option<(usize, usize, u16)>,
}

#[derive(Debug, Serialize)]
pub struct Surface {
    pub kind: FieldKind,
    // Sign face 1/2 or one-based page number.
    pub part: u16,
    pub runs: Vec<Run>,
    pub dynamic: bool,
}

#[derive(Debug, Serialize)]
pub struct Run {
    pub line: u16,
    pub key: Option<String>,
    pub text: String,
    pub font: Option<String>,
    pub bold: bool,
}

#[derive(Default, Clone)]
pub(crate) struct Style {
    pub font: Option<String>,
    pub bold: bool,
}

impl Style {
    pub fn tag(&self, tag: Tag<'_>) -> Self {
        Self {
            font: tag
                .get(b"font")
                .and_then(|font| {
                    font.string()
                        .or_else(|| font.get(b"id").and_then(Tag::string))
                })
                .map(|v| v.into_owned())
                .or_else(|| self.font.clone()),
            bold: tag.get(b"bold").and_then(Tag::boolean).unwrap_or(self.bold),
        }
    }
}

impl Preview {
    pub(super) fn unresolved(&mut self) {
        if let Some((_, i, _)) = self.current {
            self.surfaces[i].dynamic = true;
        }
    }

    pub(super) fn reset(&mut self) {
        self.current = None;
    }

    pub(super) fn begin(&mut self, object: usize, kind: FieldKind, part: Option<u16>) {
        let index = part.unwrap_or(1) - 1;
        let (page, line) = match kind {
            FieldKind::Sign | FieldKind::HangingSign => (index / 4 + 1, index % 4),
            FieldKind::BookPage => (index + 1, 0),
            _ => return self.reset(),
        };
        if let Some((last, i, _)) = self.current
            && object == last
            && self.surfaces[i].kind == kind
            && self.surfaces[i].part == page
        {
            self.current = Some((object, i, line));
            return;
        }
        if self.surfaces.last().is_some_and(|s| s.runs.is_empty()) {
            self.surfaces.pop();
        }
        self.current = Some((object, self.surfaces.len(), line));
        self.surfaces.push(Surface {
            kind,
            part: page,
            dynamic: false,
            runs: Vec::new(),
        });
    }

    pub(super) fn push(&mut self, key: Option<&str>, text: &str, style: &Style, separate: bool) {
        let font = style
            .font
            .as_deref()
            .filter(|v| !matches!(*v, "minecraft:default" | "default"));
        let current = self.current.filter(|_| !separate);
        if current.is_none() && (font.is_none() || key.is_none()) {
            return;
        }
        if key.is_none() && text.is_empty() {
            return;
        }
        // Bound repeated references independently of the translation budget.
        let bytes = 96
            + key.unwrap_or_default().len()
            + font.unwrap_or_default().len()
            + if key.is_none() { text.len() } else { 0 };
        if self.bytes + bytes > 4 * 1024 * 1024 || font.is_some_and(|v| v.len() > 256) {
            self.truncated = true;
            self.unresolved();
            return;
        }
        self.bytes += bytes;
        let run = Run {
            line: current.map_or(0, |x| x.2),
            key: key.map(str::to_owned),
            text: if key.is_none() {
                text.to_owned()
            } else {
                String::new()
            },
            font: font.map(|id| resource(id).unwrap_or_else(|| id.to_owned())),
            bold: style.bold,
        };
        if let Some((_, i, _)) = current {
            self.surfaces[i].runs.push(run);
        } else {
            self.surfaces.push(Surface {
                kind: FieldKind::Language,
                part: 1,
                dynamic: false,
                runs: vec![run],
            });
        }
    }

    pub(super) fn finish(&mut self) {
        self.surfaces
            .retain(|s| s.runs.iter().any(|r| r.key.is_some()));
        self.reset();
    }
}

// All resource IDs stay inside archives. Only the launcher's validated hash
// names are resolved against the local asset store.
fn resource(id: &str) -> Option<String> {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    (id.len() <= 256
        && super::resource_part(ns)
        && !matches!(ns, "." | "..")
        && path
            .split('/')
            .all(|v| super::resource_part(v) && !matches!(v, "." | "..")))
    .then(|| format!("{ns}:{path}"))
}

fn bounded(reader: impl Read, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn member(
    zip: &mut ZipArchive<impl Read + std::io::Seek>,
    path: &str,
    limit: u64,
) -> Option<Vec<u8>> {
    let entry = zip.by_name(path).ok()?;
    if entry.is_symlink() || entry.size() > limit {
        return None;
    }
    bounded(entry, limit)
}

// Send only hex tables to the webview. Bound the nested ZIP before
// recompressing for IPC so archive metadata never controls browser allocation.
fn hex_table(bytes: Vec<u8>, budget: &mut u64) -> Option<Vec<u8>> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).ok()?;
    if zip.len() > 128 {
        return None;
    }
    let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut found = false;
    for i in 0..zip.len() {
        let entry = zip.by_index(i).ok()?;
        if !entry.name().ok()?.ends_with(".hex") {
            continue;
        }
        if entry.is_symlink() || entry.size() > *budget {
            return None;
        }
        let bytes = bounded(entry, *budget)?;
        *budget -= bytes.len() as u64;
        out.write_all(&bytes).ok()?;
        out.write_all(b"\n").ok()?;
        found = true;
    }
    if found { out.finish().ok() } else { None }
}

impl Preview {
    pub(super) fn load_fonts(&mut self, file: File) {
        if file
            .metadata()
            .map_or(true, |m| m.len() > 1024 * 1024 * 1024)
        {
            self.truncated = true;
            return;
        }
        let Ok(mut zip) = ZipArchive::new(file) else {
            self.truncated = true;
            return;
        };
        if zip.len() > 100_000 {
            self.truncated = true;
            return;
        }
        let mut roots: BTreeSet<_> = self
            .surfaces
            .iter()
            .flat_map(|s| &s.runs)
            .filter_map(|r| resource(r.font.as_deref()?))
            .collect();
        roots.insert("minecraft:default".into());
        self.read_fonts(roots.clone(), |path, limit| member(&mut zip, path, limit));

        // Never introduce a reference cycle from the default font back to itself.
        let mut protected = BTreeSet::from([
            "minecraft:default".to_owned(),
            "minecraft:uniform".to_owned(),
            "minecraft:include/default".to_owned(),
            "minecraft:include/space".to_owned(),
            "minecraft:include/unifont".to_owned(),
        ]);
        let mut todo = protected.clone();
        while let Some(id) = todo.pop_first() {
            for p in self.fonts.get(&id).into_iter().flatten() {
                if let Some(target) = p["id"].as_str().and_then(resource)
                    && protected.insert(target.clone())
                {
                    todo.insert(target);
                }
            }
        }
        self.editable_fonts = roots
            .into_iter()
            .filter(|id| {
                !protected.contains(id)
                    && self.fonts.get(id).is_some_and(|providers| {
                        !providers.iter().any(|p| {
                            p["id"].as_str().and_then(resource).as_deref()
                                == Some("minecraft:default")
                                || matches!(
                                    p["type"].as_str(),
                                    Some("legacy_unicode" | "minecraft:legacy_unicode")
                                )
                        })
                    })
            })
            .collect();
    }

    fn read_fonts(
        &mut self,
        mut todo: BTreeSet<String>,
        mut source: impl FnMut(&str, u64) -> Option<Vec<u8>>,
    ) {
        let mut visited = BTreeSet::new();
        let mut budget = 6 * 1024 * 1024u64;
        let mut hex_budget = 12 * 1024 * 1024u64;
        let mut pixels = 0u64;
        let mut read = |path: &str, limit: u64| {
            let bytes = source(path, limit.min(budget))?;
            budget -= bytes.len() as u64;
            Some(bytes)
        };
        while let Some(id) = todo.pop_first() {
            if !visited.insert(id.clone()) {
                continue;
            }
            if visited.len() > 128 {
                self.truncated = true;
                break;
            }
            let (ns, name) = id.split_once(':').unwrap();
            let Some(bytes) = read(&format!("assets/{ns}/font/{name}.json"), 512 * 1024) else {
                continue;
            };
            let Some(mut providers) = serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .and_then(|mut v| match v.get_mut("providers")?.take() {
                    serde_json::Value::Array(p) => Some(p),
                    _ => None,
                })
            else {
                continue;
            };
            if providers.len() > 256 {
                self.truncated = true;
                continue;
            }
            for provider in &mut providers {
                let Some(fields) = provider.as_object_mut() else {
                    continue;
                };
                fields.retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "type"
                            | "id"
                            | "file"
                            | "height"
                            | "ascent"
                            | "chars"
                            | "advances"
                            | "filter"
                            | "size"
                            | "shift"
                            | "skip"
                            | "hex_file"
                            | "size_overrides"
                            | "template"
                            | "sizes"
                    )
                });
                let ty = provider["type"]
                    .as_str()
                    .unwrap_or("")
                    .trim_start_matches("minecraft:");
                if ty == "reference"
                    && let Some(target) = provider["id"].as_str().and_then(resource)
                {
                    todo.insert(target);
                }
                if ty == "legacy_unicode" {
                    if provider["sizes"] == "minecraft:font/glyph_sizes.bin"
                        && provider["template"] == "minecraft:font/unicode_page_%s.png"
                    {
                        self.legacy_pages(&mut read);
                    }
                    continue;
                }
                if provider["filter"]["jp"] == true || provider["filter"]["uniform"] == true {
                    continue;
                }
                let key = if ty == "unihex" { "hex_file" } else { "file" };
                let Some(file) = provider[key].as_str().and_then(resource) else {
                    continue;
                };
                if self.assets.contains_key(&file) {
                    continue;
                }
                let (owner, path) = file.split_once(':').unwrap();
                let path = match ty {
                    "bitmap" if path.ends_with(".png") => format!("textures/{path}"),
                    "ttf" if path.ends_with(".ttf") => format!("font/{path}"),
                    "unihex" if path.ends_with(".zip") => path.to_owned(),
                    _ => continue,
                };
                let Some(mut bytes) = read(&format!("assets/{owner}/{path}"), 3 * 1024 * 1024)
                else {
                    continue;
                };
                if ty == "unihex" {
                    let Some(table) = hex_table(bytes, &mut hex_budget) else {
                        self.truncated = true;
                        continue;
                    };
                    bytes = table;
                }
                if ty == "bitmap" {
                    let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
                    let Ok(info) = decoder.read_header_info() else {
                        continue;
                    };
                    if info.width > 4096 || info.height > 4096 {
                        self.truncated = true;
                        continue;
                    }
                    pixels += u64::from(info.width) * u64::from(info.height);
                    if pixels > 8 * 1024 * 1024 {
                        self.truncated = true;
                        continue;
                    }
                }
                self.assets.insert(file, STANDARD.encode(bytes));
            }
            self.fonts.entry(id).or_default().extend(providers);
        }
        if budget == 0 {
            self.truncated = true;
        }
    }

    // Java 1.16–1.19.4. Keep only the pages needed for Hangul and jamo.
    fn legacy_pages(&mut self, read: &mut impl FnMut(&str, u64) -> Option<Vec<u8>>) {
        let key = "minecraft:font/glyph_sizes.bin";
        if !self.assets.contains_key(key)
            && let Some(sizes) = read("assets/minecraft/font/glyph_sizes.bin", 65536)
            && sizes.len() == 65536
        {
            self.assets.insert(key.into(), STANDARD.encode(sizes));
        }
        for page in [0x11, 0x31, 0xa9].into_iter().chain(0xac..=0xd7) {
            let path = format!("font/unicode_page_{page:02x}.png");
            let key = format!("minecraft:{path}");
            if self.assets.contains_key(&key) {
                continue;
            }
            if let Some(bytes) = read(&format!("assets/minecraft/textures/{path}"), 256 * 1024)
                && png::Decoder::new(Cursor::new(&bytes))
                    .read_header_info()
                    .is_ok_and(|h| h.width == 256 && h.height == 256)
            {
                self.assets.insert(key, STANDARD.encode(bytes));
            }
        }
    }
}
