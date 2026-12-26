//! Optional local Java assets. Keep game data out of exports and model requests.
use std::{collections::BTreeSet, fs::File, io::BufReader, path::Path};

use super::{Preview, bounded, member};
use crate::world::snapshot::open_read;
use serde::Serialize;
use serde_json::Value;
use zip::ZipArchive;

#[derive(Debug, Serialize)]
pub struct Version {
    pub name: String,
    pub data_version: i32,
}

fn json(path: &Path, limit: u64) -> Option<Value> {
    let file = open_read(path).ok()?;
    serde_json::from_slice(&bounded(file, limit)?).ok()
}

fn jar(versions: &Path, name: &str) -> Option<ZipArchive<BufReader<File>>> {
    let file = open_read(&versions.join(name).join(format!("{name}.jar"))).ok()?;
    if file.metadata().ok()?.len() > 512 * 1024 * 1024 {
        return None;
    }
    ZipArchive::new(BufReader::new(file)).ok()
}

fn index(root: &Path, name: &str) -> Option<Value> {
    let manifest = json(
        &root
            .join("versions")
            .join(name)
            .join(format!("{name}.json")),
        4 * 1024 * 1024,
    )?;
    let id = manifest["assetIndex"]["id"].as_str()?;
    if id.len() > 64 || !crate::world::resource_part(id) {
        return None;
    }
    json(
        &root.join("assets/indexes").join(format!("{id}.json")),
        8 * 1024 * 1024,
    )
}

fn object(root: &Path, index: &Value, path: &str, limit: u64) -> Option<Vec<u8>> {
    let hash = index["objects"][path.strip_prefix("assets/")?]["hash"].as_str()?;
    if hash.len() != 40 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    bounded(
        open_read(&root.join("assets/objects").join(&hash[..2]).join(hash)).ok()?,
        limit,
    )
}

impl Preview {
    pub fn load_client_fonts(&mut self, root: &Path, version: i32) {
        if self.surfaces.is_empty() || self.client.is_some() {
            return;
        }
        let versions = root.join("versions");
        let Ok(entries) = versions.read_dir() else {
            return;
        };
        let mut candidates = Vec::new();
        for entry in entries.flatten().take(256) {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !name.split('.').all(|n| n.parse::<u16>().is_ok())
                || !entry.file_type().is_ok_and(|t| t.is_dir())
            {
                continue;
            }
            let Some(info) = jar(&versions, &name)
                .and_then(|mut zip| member(&mut zip, "version.json", 65536))
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            else {
                continue;
            };
            let Some(data_version) = info["world_version"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
            else {
                continue;
            };
            if data_version >= 2566 {
                candidates.push(Version { name, data_version });
            }
        }
        candidates.sort_by_key(|v| (v.data_version.abs_diff(version), v.data_version));
        for candidate in candidates {
            let Some(mut zip) = jar(&versions, &candidate.name) else {
                continue;
            };
            let index = index(root, &candidate.name).unwrap_or_default();
            // The JAR can contain an empty include/unifont.json stub. The
            // launcher's indexed assets take precedence over that stub.
            let mut read = |path: &str, limit| {
                object(root, &index, path, limit).or_else(|| member(&mut zip, path, limit))
            };
            if read("assets/minecraft/font/default.json", 512 * 1024).is_none() {
                continue;
            }
            if candidate.data_version >= 3463
                && read("assets/minecraft/font/unifont.zip", 3 * 1024 * 1024).is_none()
            {
                continue;
            }
            self.read_fonts(
                BTreeSet::from(["minecraft:default".into(), "minecraft:uniform".into()]),
                read,
            );
            self.client = Some(candidate);
            break;
        }
    }
}
