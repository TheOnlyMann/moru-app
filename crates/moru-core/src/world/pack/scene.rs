//! Derive names and compact location hints from visible components only.
//! Never put the world path, commands or selectors into a model request.
use super::{BTreeMap, BTreeSet, Dedup, FieldKind, LIMIT, Path, Tag};
use crate::structured::datapack::world::{Site, Source};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Default)]
struct SignLine {
    keys: BTreeSet<String>,
    dimension: Option<String>,
    ambiguous: bool,
    placed: bool,
}

#[derive(Debug)]
struct Occurrence {
    location: String,
    function: Option<String>,
    sign: Option<String>,
    partner: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Scenes {
    stem: String,
    detail: String,
    click: Option<&'static str>,
    sign: Option<String>,
    sign_dimension: Option<String>,
    signs: BTreeMap<String, SignLine>,
    base: String,
    group: String,
    line: Option<u16>,
    fragment: usize,
    location: String,
    function: Option<String>,
    counts: BTreeMap<String, usize>,
    shared: BTreeMap<(String, String), String>,
    sites: BTreeMap<String, Vec<Occurrence>>,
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
        self.detail.clear();
        self.click = None;
        self.sign = None;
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
            let side = if index < 4 { "front" } else { "back" };
            if position.len() == 3 {
                let address = format!("{} {side} #{}", position.join(", "), index % 4 + 1);
                self.sign_dimension = Some(dimension.clone());
                self.sign = Some(address);
            }
            place.push(' ');
            place.push_str(side);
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

    pub(super) fn site(&mut self, input: Source<'_>, site: Site<'_>) {
        self.detail.clear();
        self.click = site.clicked.then_some(site.category);
        if matches!(input, Source::Function(_) | Source::Block) {
            self.sign = None;
        }
        if let Source::Function(function) = input {
            self.command(function, site.line, site.category);
        }
        if let Some(coords) = site.coords {
            let xyz = coords.join(", ");
            self.detail = format!(" at ({xyz})");
            if let Some((face, n)) = site.row {
                self.detail.push_str(&format!(" {face} #{n}"));
                if !site.clicked && coords.iter().all(|v| v.parse::<i32>().is_ok()) {
                    let address = format!("{xyz} {face} #{n}");
                    self.sign_dimension = None;
                    self.sign = Some(address);
                }
            }
        }
    }

    pub(super) fn end_click(&mut self) {
        self.click = None;
    }

    fn command(&mut self, function: &str, line: usize, kind: &str) {
        let scene = function
            .split_once(':')
            .map_or(function, |(_, s)| s)
            .split('/')
            .next()
            .unwrap_or("map");
        let scene = scene.replace(['.', ' '], "_");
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
        let sign = self.sign.as_ref().filter(|_| self.click.is_none());
        if let Some(sign) = sign {
            let group = self.signs.entry(sign.clone()).or_default();
            if let Some(dimension) = &self.sign_dimension {
                if let Some(other) = &group.dimension {
                    group.ambiguous |= other != dimension;
                } else {
                    group.dimension = Some(dimension.clone());
                }
            } else {
                group.placed = true;
            }
            group.keys.insert(key.to_owned());
        }
        let sites = self.sites.entry(key.to_owned()).or_default();
        if sites.len() < 3 {
            let mut location = format!("{}{}", self.location, self.detail);
            if let Some(category) = self.click {
                location.push_str(" click ");
                location.push_str(category);
            }
            sites.push(Occurrence {
                location,
                function: self.function.clone(),
                sign: sign.cloned(),
                partner: None,
            });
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

    pub(super) fn pair(&mut self, a: &str, b: &str, references: &BTreeMap<String, usize>) {
        // Keys can be shared across levels. Only annotate these two occurrences,
        // and never overwrite a saved hint when later sites exceed the cap.
        if a != b {
            for (key, other) in [(a, b), (b, a)] {
                if let Some(site) = self
                    .sites
                    .get_mut(key)
                    .and_then(|sites| sites.get_mut(references[key] - 1))
                {
                    site.partner = Some(other.to_owned());
                }
            }
        }
    }

    pub(super) fn finish(
        self,
        generated: &BTreeMap<String, String>,
        sources: &BTreeMap<String, String>,
    ) -> BTreeMap<String, Vec<String>> {
        // Same coordinates are evidence, not proof of runtime order or dimension.
        // Share a visible line, never command text, selectors or event payloads.
        let mut samples = BTreeMap::new();
        let visible = |key: &String| generated.get(key).or_else(|| sources.get(key));
        for (address, line) in self.signs {
            if line.placed
                && !line.ambiguous
                && line.keys.len() > 1
                && let Some(sample) = line
                    .keys
                    .iter()
                    .filter_map(visible)
                    .max_by_key(|v| v.trim().chars().count())
            {
                samples.insert(address, sample.trim().chars().take(80).collect::<String>());
            }
        }
        self.sites
            .into_iter()
            .map(|(key, sites)| {
                let locations = sites
                    .into_iter()
                    .map(|site| {
                        let mut location = site.location;
                        if let Some(callers) = site.function.and_then(|f| self.callers.get(&f)) {
                            location.push_str(" called by ");
                            location
                                .push_str(&callers.iter().cloned().collect::<Vec<_>>().join(", "));
                        }
                        if let Some(sample) = site.sign.and_then(|address| samples.get(&address)) {
                            location.push_str(" · same sign coordinates: ");
                            location.push_str(sample);
                        }
                        if let Some(text) = site.partner.as_ref().and_then(visible) {
                            location.push_str(" · paired title/subtitle: ");
                            location.extend(text.chars().take(100));
                        }
                        location.chars().take(300).collect()
                    })
                    .collect();
                (key, locations)
            })
            .collect()
    }
}
