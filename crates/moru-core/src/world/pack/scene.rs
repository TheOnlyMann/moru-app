//! Derive names and compact location hints from visible components only.
//! Never put the world path, commands or selectors into a model request.
use super::{BTreeMap, BTreeSet, Dedup, FieldKind, LIMIT, Path, Tag};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Default)]
pub(super) struct Scenes {
    stem: String,
    base: String,
    group: String,
    line: Option<u16>,
    fragment: usize,
    location: String,
    function: Option<String>,
    counts: BTreeMap<String, usize>,
    shared: BTreeMap<(String, String), String>,
    sites: BTreeMap<String, Vec<(String, Option<String>)>>,
    callers: BTreeMap<String, BTreeSet<String>>,
}

pub(super) fn function_id(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let mut parts = path.split('/');
    while let Some(segment) = parts.next() {
        if segment == "data" {
            let mut tail = parts.clone();
            let ns = tail.next()?;
            if matches!(tail.next()?, "function" | "functions") {
                let file = tail.collect::<Vec<_>>().join("/");
                return Some(format!("{ns}:{}", file.strip_suffix(".mcfunction")?));
            }
        }
    }
    None
}

impl Scenes {
    pub(super) fn block(
        &mut self,
        path: &Path,
        slot: usize,
        object: Tag<'_>,
        kind: FieldKind,
        part: Option<u16>,
    ) {
        let position = if let Some(pos) = object.get(b"Pos") {
            pos.list()
                .take(3)
                .filter_map(Tag::double)
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
        } else {
            [b"x", b"y", b"z"]
                .into_iter()
                .filter_map(|key| object.get(key).and_then(Tag::int))
                .map(|v| v.to_string())
                .collect()
        };
        let dimension = path
            .ancestors()
            .nth(2)
            .and_then(Path::to_str)
            .unwrap_or_default()
            .replace('\\', "/");
        let dimension = match dimension.as_str() {
            "" => "minecraft:overworld".into(),
            "DIM-1" => "minecraft:the_nether".into(),
            "DIM1" => "minecraft:the_end".into(),
            other => other
                .trim_start_matches("dimensions/")
                .replacen('/', ":", 1),
        };
        let stem = match kind {
            FieldKind::Sign | FieldKind::HangingSign => "sign",
            FieldKind::BookPage => "book",
            FieldKind::DisplayText => "display",
            FieldKind::ItemName => "name",
            FieldKind::ItemLore => "lore",
            FieldKind::Language => "command_block",
        };
        let mut place = if position.len() == 3 {
            format!("{dimension} ({})", position.join(", "))
        } else {
            format!("{dimension} region slot {slot}")
        };
        let line = if stem == "sign" {
            let index = part.unwrap_or(1) - 1;
            place.push_str(if index < 4 { " front" } else { " back" });
            Some(index % 4 + 1)
        } else {
            part
        };
        let group = format!("{}:{slot}:{}:{place}:{stem}", path.display(), object.start);
        self.start(stem.to_owned(), group, line);
        self.location = format!("{stem} {place}");
        if let Some(n) = line {
            self.location.push_str(&format!(" #{n}"));
        }
        self.function = None;
    }

    pub(super) fn block_calls(&mut self, command: &str) -> Result<(), String> {
        if command.contains(['\r', '\n']) {
            return Ok(());
        }
        let caller = self.location.clone();
        self.calls(&caller, command.trim().trim_start_matches('/'))
    }

    pub(super) fn command(&mut self, function: &str, line: usize, kind: &str) {
        let scene = function
            .split_once(':')
            .map_or(function, |(_, s)| s)
            .split('/')
            .next()
            .unwrap_or("map");
        let scene = scene.replace('.', "_");
        let stem = format!("{scene}.{kind}");
        self.start(stem, format!("{function}:{line}"), None);
        self.location = format!("{kind} {function}:{line}");
        self.function = Some(function.to_owned());
    }

    fn start(&mut self, stem: String, group: String, line: Option<u16>) {
        if group != self.group || self.stem != stem {
            self.group = group;
            self.stem = stem;
            self.base.clear();
            self.fragment = 0;
        }
        if line != self.line {
            self.fragment = 0;
        }
        self.line = line;
    }

    pub(super) fn key(
        &mut self,
        text: &str,
        dedup: Dedup,
        occupied: &BTreeSet<String>,
    ) -> (String, bool) {
        let scope = if dedup == Dedup::Global {
            String::new()
        } else {
            self.stem.clone()
        };
        let group = (scope, text.to_owned());
        if self.base.is_empty() {
            let n = self.counts.entry(self.stem.clone()).or_default();
            *n += 1;
            self.base = format!("moru.world.{}.{n}", self.stem);
        }
        self.fragment += 1;
        if dedup != Dedup::None
            && let Some(key) = self.shared.get(&group)
        {
            return (key.clone(), false);
        }
        let mut key = self.base.clone();
        if let Some(line) = self.line {
            key.push_str(&format!(".{line}"));
        }
        if self.fragment > 1 || (self.line.is_none() && self.function.is_some()) {
            key.push_str(&format!(".{}", self.fragment));
        }
        while occupied.contains(&key) || self.sites.contains_key(&key) {
            key.push_str(".new");
        }
        if dedup != Dedup::None {
            self.shared.insert(group, key.clone());
        }
        (key, true)
    }

    pub(super) fn record(&mut self, key: &str) {
        let sites = self.sites.entry(key.to_owned()).or_default();
        if sites.len() < 3 {
            sites.push((self.location.clone(), self.function.clone()));
        }
    }

    pub(super) fn calls(&mut self, function: &str, source: &str) -> Result<(), String> {
        static CALL: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"^\$?(?:(?:minecraft:)?execute\s+.*?\s+run\s+)?((?:minecraft:)?schedule\s+)?(?:minecraft:)?function\s+([a-z0-9_.-]+:[a-z0-9_./-]+)(?:\s+(\d+[dst]?))?(?:\s|$)"
        ).unwrap()
        });
        for line in source.lines() {
            if let Some(parts) = CALL.captures(line.trim())
                && parts[2].len() <= 512
            {
                if self.callers.len() >= 32768 {
                    return Err(LIMIT.into());
                }
                let parents = self.callers.entry(parts[2].to_owned()).or_default();
                if parents.len() < 3 {
                    let mut caller = function.to_owned();
                    if let Some(delay) = parts.get(3) {
                        caller.push_str(&format!(" after {}", delay.as_str()));
                    }
                    parents.insert(caller);
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(self) -> BTreeMap<String, Vec<String>> {
        self.sites
            .into_iter()
            .map(|(key, sites)| {
                let locations = sites
                    .into_iter()
                    .map(|(mut location, function)| {
                        if let Some(callers) = function.and_then(|f| self.callers.get(&f)) {
                            location.push_str(" called by ");
                            location
                                .push_str(&callers.iter().cloned().collect::<Vec<_>>().join(", "));
                        }
                        location.chars().take(300).collect()
                    })
                    .collect();
                (key, locations)
            })
            .collect()
    }
}
