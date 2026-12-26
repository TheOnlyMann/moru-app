//! Embedded Java resources.zip. The scan owns the edit plan, never the UI.
//! Recheck the full save before publishing any reviewed translations.
mod components;
mod scene;

use sha2::{Digest, Sha256};

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

use super::{
    FieldKind, LIMIT, MAX_FIELDS, MAX_TEXT_BYTES, NOT_REVIEWED, WorldChange, WorldField, WorldScan,
    apply_patches,
    fields::{self, Contents, Patch},
    nbt::Tag,
    region::{Buffers, Chunk, Region},
    snapshot::{Snapshot, context, expect_digest},
    validate_proposal,
};
use crate::{
    archive, glossary::store::is_locale, output, parsers::is_metadata_key, structured::datapack,
};

const PACK: &str = "resources.zip";
const MODERN: &str = "resourcepacks/resources.zip";
const INVALID: &str = "world-pack-invalid: Invalid or ambiguous resources.zip or language file.";
const MAX_FILE: u64 = 4 * 1024 * 1024;
type Language = BTreeMap<String, String>;
type Files = BTreeMap<String, Language>;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Dedup {
    Global,
    #[default]
    Context,
    None,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub source: String,
    pub target: String,
    pub force: bool,
    #[serde(default)]
    pub dedup: Dedup,
    #[serde(default)]
    pub external: bool,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub options: Options,
    pub existing: bool,
    pub input: Option<String>,
    pub destination: &'static str,
    pub fallback: bool,
    pub contexts: BTreeMap<String, Vec<String>>,
    pub references: BTreeMap<String, usize>,
    pub missing: Vec<String>,
    pub extracted: usize,
    #[serde(skip)]
    pub(super) preview: super::preview::Preview,
    #[serde(skip)]
    plan: Plan,
}

#[derive(Debug, Default)]
struct Plan {
    // One key can be referenced by several namespaces. Reject conflicting meanings.
    sources: BTreeMap<String, String>,
    targets: BTreeMap<String, Vec<String>>,
    languages: Files,
    generated: Language,
    kinds: BTreeMap<String, Vec<FieldKind>>,
    occupied: BTreeSet<String>,
    regions: BTreeMap<PathBuf, BTreeMap<usize, Vec<Patch>>>,
    functions: BTreeMap<PathBuf, Vec<Patch>>,
    archives: BTreeMap<PathBuf, BTreeMap<usize, Vec<Patch>>>,
    members: usize,
    function_bytes: usize,
    metadata: String,
    bytes: usize,
    occurrences: usize,
    input: Option<PathBuf>,
    fingerprint: [u8; 32],
    scenes: scene::Scenes,
    modern_components: bool,
}

fn check_member(name: &str, symlink: bool, names: &mut BTreeSet<String>) -> Result<(), String> {
    if !archive::is_safe_name(name)
        || name.contains('\\')
        || symlink
        || !names.insert(name.to_ascii_lowercase())
    {
        return Err(INVALID.into());
    }
    Ok(())
}

fn fingerprint(file: &mut File) -> Result<[u8; 32], String> {
    let metadata = file.metadata().map_err(detail)?;
    if !metadata.is_file() || metadata.len() > 1024 * 1024 * 1024 {
        return Err(INVALID.into());
    }
    file.rewind().map_err(detail)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let n = file.read(&mut buffer).map_err(detail)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    file.rewind().map_err(detail)?;
    Ok(hash.finalize().into())
}

fn detail(error: impl std::fmt::Display) -> String {
    format!("world-pack-invalid: {error}")
}

fn language_path(namespace: &str, locale: &str) -> String {
    format!("assets/{namespace}/lang/{locale}.json")
}

pub(super) fn embedded_pack(snapshot: &Snapshot) -> (&'static str, Option<&'static str>) {
    // https://launchercontent.mojang.com/v2/javaPatchNotes/4ace2852c44a19e2849d481ba3d816ca5f0b4c97f13aa91641e41398d2ba03bf.json
    // Java 26.1 moved resources.zip into resourcepacks/. Check the other
    // location too, for saves carried forward without a full migration.
    let (preferred, alternate) = if snapshot.version >= 4786 {
        (MODERN, PACK)
    } else {
        (PACK, MODERN)
    };
    let embedded = [preferred, alternate]
        .into_iter()
        .find(|name| snapshot.paths().any(|path| path == Path::new(name)));
    (preferred, embedded)
}

impl Report {
    pub(super) fn new(
        options: Options,
        snapshot: &Snapshot,
        external: Option<PathBuf>,
    ) -> Result<Self, String> {
        if options.source == options.target
            || [&options.source, &options.target]
                .iter()
                .any(|s| s.len() > 32 || !is_locale(s))
        {
            return Err("world-pair: Choose two different Minecraft language codes.".into());
        }
        if snapshot.version < 2566 {
            return Err(
                "world-pack-version: Resource pack translation requires Java 1.16 or later.".into(),
            );
        }
        if external.is_some() != options.external
            || external.as_ref().is_some_and(|p| {
                !p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
            })
        {
            return Err(INVALID.into());
        }
        let (preferred, embedded) = embedded_pack(snapshot);
        let input = external
            .as_deref()
            .and_then(Path::file_name)
            .map(|file| file.to_string_lossy().into_owned())
            .or_else(|| embedded.map(str::to_owned));
        let mut report = Self {
            options,
            existing: input.is_some(),
            input,
            destination: preferred,
            fallback: snapshot.version >= 3337,
            contexts: BTreeMap::new(),
            references: BTreeMap::new(),
            missing: Vec::new(),
            extracted: 0,
            preview: super::preview::Preview::default(),
            plan: Plan {
                modern_components: snapshot.version >= 4298,
                ..Plan::default()
            },
        };
        if let Some(path) = external.or_else(|| embedded.map(|name| snapshot.root.join(name))) {
            let mut file = super::snapshot::open_read(&path).map_err(detail)?;
            report.plan.fingerprint = fingerprint(&mut file)?;
            report.read_pack(&mut file)?;
            if fingerprint(&mut file)? != report.plan.fingerprint {
                return Err(NOT_REVIEWED.into());
            }
            report.plan.input = Some(path);
        } else if !report.options.force {
            return Err(
                "world-pack-missing: Enable Force Extraction to create resources.zip.".into(),
            );
        }
        Ok(report)
    }

    pub fn verify_input(&self) -> Result<(), String> {
        self.open_verified().map(drop)
    }

    pub(super) fn open_verified(&self) -> Result<Option<File>, String> {
        let Some(path) = &self.plan.input else {
            return Ok(None);
        };
        let mut file = super::snapshot::open_read(path).map_err(detail)?;
        if fingerprint(&mut file)? != self.plan.fingerprint {
            return Err(NOT_REVIEWED.into());
        }
        Ok(Some(file))
    }

    pub(super) fn inspect(&mut self, path: &Path, file: &mut File) -> Result<(), String> {
        if !path.starts_with("datapacks") {
            return Ok(());
        }
        if path.parent() == Some(Path::new("datapacks"))
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            return self
                .read_datapack(path, file)
                .map_err(|err| context(path, err));
        }
        if let Some(name) = path.to_str()
            && name.ends_with(".mcfunction")
        {
            file.rewind().map_err(detail)?;
            let edits = self
                .function(name, file)
                .map_err(|err| context(path, err))?;
            if !edits.is_empty() {
                self.plan.functions.insert(path.to_owned(), edits);
            }
        }
        Ok(())
    }

    fn function(&mut self, name: &str, reader: impl Read) -> Result<Vec<Patch>, String> {
        // Map authors keep spare functions with spaces in their filenames.
        // Inspect their text without renaming them or changing vanilla lookup.
        let path = name.replace('\\', "/");
        let Some((dir, file)) = path.rsplit_once('/') else {
            return Ok(Vec::new());
        };
        if !datapack::accepts(&format!("{dir}/{}", file.replace(' ', "_"))) {
            return Ok(Vec::new());
        }
        let Some(function) = scene::function_id(name) else {
            return Ok(Vec::new());
        };
        let mut source = String::new();
        reader
            .take(MAX_FILE + 1)
            .read_to_string(&mut source)
            .map_err(detail)?;
        self.plan.function_bytes += source.len();
        if function.len() > 512
            || source.len() as u64 > MAX_FILE
            || self.plan.function_bytes > 256 * 1024 * 1024
        {
            return Err(LIMIT.into());
        }
        self.plan.scenes.calls(&function, &source)?;
        self.text(
            &source,
            datapack::world::Source::Function(&function),
            FieldKind::Language,
        )
    }

    fn read_datapack(&mut self, path: &Path, file: &mut File) -> Result<(), String> {
        file.rewind().map_err(detail)?;
        let mut zip = ZipArchive::new(file).map_err(detail)?;
        self.plan.members += zip.len();
        if self.plan.members > 100_000 {
            return Err(LIMIT.into());
        }
        if zip.index_for_name("pack.mcmeta").is_none() {
            return Ok(());
        }
        if zip.has_overlapping_entries().map_err(detail)? {
            return Err(INVALID.into());
        }
        let mut names = BTreeSet::new();
        let mut functions = Vec::new();
        for index in 0..zip.len() {
            let entry = zip.by_index(index).map_err(detail)?;
            let name = entry.name().map_err(detail)?.into_owned();
            check_member(&name, entry.is_symlink(), &mut names)?;
            if name.ends_with(".mcfunction") {
                functions.push((name, index));
            }
        }
        // Number keys in the same order as a loose pack, independent of
        // central-directory order. Write back by index in the original order.
        functions.sort_unstable_by(|a, b| Path::new(&a.0).cmp(Path::new(&b.0)));
        let mut patches = BTreeMap::new();
        for (name, index) in functions {
            let entry = zip.by_index(index).map_err(detail)?;
            let edits = self
                .function(&name, entry)
                .map_err(|err| format!("{name}: {err}"))?;
            if !edits.is_empty() {
                patches.insert(index, edits);
            }
        }
        if !patches.is_empty() {
            self.plan.archives.insert(path.to_owned(), patches);
        }
        Ok(())
    }

    fn read_pack(&mut self, file: &mut File) -> Result<(), String> {
        let mut zip = ZipArchive::new(file).map_err(detail)?;
        if zip.len() > 100_000 {
            return Err(LIMIT.into());
        }
        let mut names = BTreeSet::new();
        let mut total = 0;
        let mut metadata = false;
        let mut key_count = 0;
        for i in 0..zip.len() {
            let entry = zip.by_index(i).map_err(detail)?;
            let name = entry.name().map_err(detail)?.into_owned();
            check_member(&name, entry.is_symlink(), &mut names)?;
            let parts: Vec<_> = name.split('/').collect();
            let language = match parts.as_slice() {
                ["assets", ns, "lang", file]
                    if super::resource_part(ns) && file.ends_with(".json") =>
                {
                    Some(*ns)
                }
                _ => None,
            };
            if name != "pack.mcmeta" && language.is_none() {
                continue;
            }
            let mut contents = String::new();
            entry
                .take(MAX_FILE + 1)
                .read_to_string(&mut contents)
                .map_err(detail)?;
            total += contents.len();
            if contents.len() as u64 > MAX_FILE || total > 32 * 1024 * 1024 {
                return Err(LIMIT.into());
            }
            let contents = contents.trim_start_matches('\u{feff}');
            let Some(ns) = language else {
                let value: serde_json::Value = serde_json::from_str(contents).map_err(detail)?;
                if !value["pack"].is_object() {
                    return Err(INVALID.into());
                }
                metadata = true;
                continue;
            };
            let entries: Language = serde_json::from_str(contents).map_err(detail)?;
            key_count += entries.len();
            if key_count > 500_000 {
                return Err(LIMIT.into());
            }
            let target = language_path(ns, &self.options.target);
            if name == language_path(ns, &self.options.source) {
                for (key, value) in &entries {
                    if is_metadata_key(key) || value.trim().is_empty() {
                        continue;
                    }
                    self.reserve(key.len() + value.len())?;
                    if let Some(old) = self.plan.sources.insert(key.clone(), value.clone())
                        && old != *value
                    {
                        return Err(INVALID.into());
                    }
                    self.plan
                        .targets
                        .entry(key.clone())
                        .or_default()
                        .push(target.clone());
                }
            }
            self.plan.occupied.extend(entries.keys().cloned());
            if name == target || ns == "moru_world" {
                self.plan.languages.insert(name, entries);
            }
        }
        if !metadata {
            return Err(INVALID.into());
        }
        Ok(())
    }

    fn reserve(&mut self, bytes: usize) -> Result<(), String> {
        self.plan.bytes += bytes;
        if self.plan.bytes > MAX_TEXT_BYTES
            || self.plan.sources.len() + self.plan.generated.len() >= MAX_FIELDS
        {
            return Err(LIMIT.into());
        }
        Ok(())
    }

    fn reference(&mut self, key: &str) -> Result<(), String> {
        self.plan.occurrences += 1;
        if self.plan.occurrences > 100_000 {
            return Err(LIMIT.into());
        }
        if !self.references.contains_key(key) {
            if self.references.len() >= MAX_FIELDS || key.len() > 1024 {
                return Err(LIMIT.into());
            }
            self.references.insert(key.to_owned(), 0);
        }
        *self.references.get_mut(key).expect("reference inserted") += 1;
        self.plan.scenes.record(key);
        Ok(())
    }

    fn literal(&mut self, text: &str, kind: FieldKind) -> Result<Option<String>, String> {
        if !self.options.force || !fields::visible(text, kind) {
            return Ok(None);
        }
        self.insert_literal(kind, text.replace('%', "%%")).map(Some)
    }

    fn insert_literal(&mut self, kind: FieldKind, template: String) -> Result<String, String> {
        let (key, fresh) = self
            .plan
            .scenes
            .key(&template, self.options.dedup, &self.plan.occupied);
        if fresh {
            self.reserve(template.len())?;
            self.extracted += 1;
            self.plan.generated.insert(key.clone(), template);
        }
        self.reference(&key)?;
        let kinds = self.plan.kinds.entry(key.clone()).or_default();
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
        Ok(key)
    }

    pub(super) fn finish(&mut self, format: u32) -> Result<Vec<WorldField>, String> {
        if !self.existing {
            self.plan.metadata = if format == 97 {
                serde_json::json!({"pack":{"description":"Moru world translations","min_format":[97,1],"max_format":[97,1]}}).to_string()
            } else {
                output::pack_metadata(format, "Moru world translations")
            };
        }
        self.contexts =
            std::mem::take(&mut self.plan.scenes).finish(&self.plan.generated, &self.plan.sources);
        self.missing = self
            .references
            .keys()
            .filter(|k| {
                !self.plan.sources.contains_key(*k) && !self.plan.generated.contains_key(*k)
            })
            .cloned()
            .collect();
        for (key, value) in &self.plan.generated {
            for locale in [&*self.options.source, "en_us"] {
                self.plan
                    .languages
                    .entry(language_path("moru_world", locale))
                    .or_default()
                    .insert(key.clone(), value.clone());
            }
            self.plan.targets.insert(
                key.clone(),
                vec![language_path("moru_world", &self.options.target)],
            );
        }
        Ok(self
            .plan
            .sources
            .iter()
            .chain(&self.plan.generated)
            .map(|(key, text)| WorldField {
                id: key.clone(),
                source: text.clone(),
                kind: self
                    .plan
                    .kinds
                    .get(key)
                    .and_then(|kinds| kinds.iter().min_by_key(|k| k.max_units()))
                    .copied()
                    .unwrap_or(FieldKind::Language),
                part: None,
            })
            .collect())
    }

    fn reviewed(&self, scan: &WorldScan, changes: &[WorldChange]) -> Result<Files, String> {
        if changes.is_empty() && self.extracted == 0 {
            return Err("world-no-changes: Select at least one translation.".into());
        }
        if changes.len() > MAX_FIELDS
            || changes.iter().map(|c| c.text.len()).sum::<usize>() > MAX_TEXT_BYTES
        {
            return Err(LIMIT.into());
        }
        let by_id: BTreeMap<_, _> = scan.fields.iter().map(|f| (f.id.as_str(), f)).collect();
        let mut changed = BTreeSet::new();
        let mut modified = BTreeSet::new();
        if self.extracted > 0 {
            for locale in [&*self.options.source, "en_us"] {
                modified.insert(language_path("moru_world", locale));
            }
        }
        let mut languages = self.plan.languages.clone();
        for change in changes {
            let field = by_id.get(change.id.as_str()).ok_or(NOT_REVIEWED)?;
            if !changed.insert(&change.id) {
                return Err(NOT_REVIEWED.into());
            }
            validate_proposal(field, &change.text).map_err(|err| format!("world-text: {err}"))?;
            if let Some(kinds) = self.plan.kinds.get(&change.id) {
                for &kind in kinds {
                    if kind != field.kind {
                        fields::check_suggestion(kind, &field.source, &change.text)
                            .map_err(|err| format!("world-text: {err}"))?;
                    }
                }
            }
            for path in self.plan.targets.get(&change.id).ok_or(NOT_REVIEWED)? {
                modified.insert(path.clone());
                languages
                    .entry(path.clone())
                    .or_default()
                    .insert(change.id.clone(), change.text.clone());
            }
        }
        languages.retain(|path, _| modified.contains(path));
        Ok(languages)
    }

    fn rewrite(&self, root: &Path) -> Result<(), String> {
        let mut buffers = Buffers::default();
        for (path, slots) in &self.plan.regions {
            let mut file = File::options()
                .read(true)
                .write(true)
                .open(root.join(path))
                .map_err(detail)?;
            let mut region = Region::read(&mut file).map_err(detail)?;
            for (&index, patches) in slots {
                let slot = region.slot(index).ok_or(NOT_REVIEWED)?;
                let Chunk::Nbt { bytes, compression } =
                    buffers.read_chunk(&mut file, slot).map_err(detail)?
                else {
                    return Err(NOT_REVIEWED.into());
                };
                let edited = apply_patches(bytes, patches)?;
                Tag::root(&edited).map_err(detail)?;
                region
                    .write_chunk(&mut file, slot, compression, &edited)
                    .map_err(detail)?;
            }
        }
        for (path, patches) in &self.plan.archives {
            rewrite_datapack(&root.join(path), patches).map_err(|err| context(path, err))?;
        }
        for (path, patches) in &self.plan.functions {
            let path = root.join(path);
            let bytes = fs::read(&path).map_err(detail)?;
            fs::write(path, edit_function(&bytes, patches)?).map_err(detail)?;
        }
        Ok(())
    }
}

fn edit_function(source: &[u8], patches: &[Patch]) -> Result<Vec<u8>, String> {
    let data = apply_patches(source, patches)?;
    if data.len() as u64 > MAX_FILE {
        return Err(LIMIT.into());
    }
    Ok(data)
}

// Keep member names inside the archive. Only decompress changed functions,
// never expand pack contents to filesystem paths.
fn rewrite_datapack(path: &Path, patches: &BTreeMap<usize, Vec<Patch>>) -> Result<(), String> {
    let mut input = ZipArchive::new(File::open(path).map_err(detail)?).map_err(detail)?;
    let mut output =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(INVALID)?).map_err(detail)?;
    let mut writer = ZipWriter::new(output.as_file_mut());
    writer
        .set_raw_comment(input.comment().into())
        .map_err(detail)?;
    for i in 0..input.len() {
        let entry = input.by_index(i).map_err(detail)?;
        if let Some(edits) = patches.get(&i) {
            let options = entry.options();
            let name = entry.name().map_err(detail)?.into_owned();
            let mut bytes = Vec::new();
            entry
                .take(MAX_FILE + 1)
                .read_to_end(&mut bytes)
                .map_err(detail)?;
            if bytes.len() as u64 > MAX_FILE {
                return Err(LIMIT.into());
            }
            let data = edit_function(&bytes, edits)?;
            writer.start_file(name, options).map_err(detail)?;
            writer.write_all(&data).map_err(detail)?;
        } else {
            writer.raw_copy_file(entry).map_err(detail)?;
        }
    }
    writer.finish().map_err(detail)?;
    drop(input);
    output.persist(path).map_err(detail)?;
    Ok(())
}

/// Write only resources.zip in normal mode. In extraction mode publish the
/// embedded pack and all structural edits together in a new world directory.
pub fn export(
    source: &Path,
    scan: &WorldScan,
    parent: &Path,
    changes: &[WorldChange],
) -> Result<PathBuf, String> {
    export_with_fonts(source, scan, parent, changes, &[])
}

pub fn export_with_fonts(
    source: &Path,
    scan: &WorldScan,
    parent: &Path,
    changes: &[WorldChange],
    fonts: &[String],
) -> Result<PathBuf, String> {
    let pack = scan.pack.as_ref().ok_or(NOT_REVIEWED)?;
    let languages = pack.reviewed(scan, changes)?;
    let mut font_paths = BTreeSet::new();
    for id in fonts {
        let (ns, name) = id.split_once(':').ok_or(NOT_REVIEWED)?;
        if !scan.preview.editable_fonts.contains(id)
            || !font_paths.insert(format!("assets/{ns}/font/{name}.json"))
        {
            return Err(NOT_REVIEWED.into());
        }
    }
    let snapshot = Snapshot::open(source)?;
    let destination = snapshot.destination(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".moru-world-")
        .tempdir_in(destination.parent().expect("destination parent"))
        .map_err(detail)?;
    let mut out = tempfile::NamedTempFile::new_in(stage.path()).map_err(detail)?;
    let mut writer = ZipWriter::new(out.as_file_mut());
    let copy = pack.options.force.then_some(stage.path());
    let digest = snapshot.fingerprint(copy, |_, _| Ok(()))?;
    expect_digest(&digest, &scan.digest)?;
    if let Some(mut file) = pack.open_verified()? {
        let mut archive = ZipArchive::new(&mut file).map_err(detail)?;
        for index in 0..archive.len() {
            let entry = archive.by_index(index).map_err(detail)?;
            let path = entry.name().map_err(detail)?;
            if font_paths.remove(path.as_ref()) {
                // Re-read the verified original. Preview providers omit fields
                // that must survive round trips (including pack extensions).
                let path = path.into_owned();
                let options = entry.options();
                let mut bytes = Vec::new();
                entry
                    .take(512 * 1024 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(detail)?;
                if bytes.len() > 512 * 1024 {
                    return Err(INVALID.into());
                }
                let mut font: serde_json::Value = serde_json::from_slice(&bytes).map_err(detail)?;
                let providers = font["providers"].as_array_mut().ok_or(INVALID)?;
                providers.push(if scan.data_version >= 3463 {
                    serde_json::json!({"type":"reference","id":"minecraft:default"})
                } else {
                    serde_json::json!({"type":"legacy_unicode","sizes":"minecraft:font/glyph_sizes.bin",
                        "template":"minecraft:font/unicode_page_%s.png"})
                });
                writer.start_file(path, options).map_err(detail)?;
                serde_json::to_writer_pretty(&mut writer, &font).map_err(detail)?;
            } else if !languages.contains_key(path.as_ref()) {
                writer.raw_copy_file(entry).map_err(detail)?;
            }
        }
        drop(archive);
        if fingerprint(&mut file)? != pack.plan.fingerprint {
            return Err(NOT_REVIEWED.into());
        }
    }
    if !font_paths.is_empty() {
        return Err(NOT_REVIEWED.into());
    }
    if !pack.existing {
        writer
            .start_file("pack.mcmeta", SimpleFileOptions::default())
            .map_err(detail)?;
        writer
            .write_all(pack.plan.metadata.as_bytes())
            .map_err(detail)?;
    }
    for (path, entries) in languages {
        writer
            .start_file(&path, SimpleFileOptions::default())
            .map_err(detail)?;
        serde_json::to_writer_pretty(&mut writer, &entries).map_err(detail)?;
    }
    writer.finish().map_err(detail)?;
    let location = if pack.options.force {
        pack.destination
    } else {
        PACK
    };
    let pack_path = stage.path().join(location);
    fs::create_dir_all(pack_path.parent().expect("staged pack")).map_err(detail)?;
    out.persist(pack_path).map_err(detail)?;
    if pack.options.force {
        pack.rewrite(stage.path())?;
    }
    snapshot.verify_inventory()?;
    output::publish_new_directory(stage.path(), &destination)
        .map_err(|err| format!("world-destination: {err}"))?;
    Ok(destination)
}
