//! Authored fixtures; no user saves or generated third-party world data.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use flate2::{
    Compression,
    write::{GzEncoder, ZlibEncoder},
};

use super::{
    FieldKind, WorldChange, copy_reviewed,
    nbt::{self, Tag},
    pack, scan, scan_with_pack, snapshot, verify,
};

const TERRAIN: &str = "region/r.0.0.mca";
const ENTITY: &str = "dimensions/moru/quest/intro/entities/r.-1.2.mca";
const OLD: &str = "DIM-1/region/r.0.0.mca";
const UNCHANGED: &str = "DIM1/region/r.-1.1.mca";
const PLAYER: &str = "playerdata/region/r.0.0.mca";
const COMMANDS: &str = "dimensions/moru/quest/data/commands/region/r.0.0.mca";
const EXTERNAL: &str = "region/c.2.0.mcc";
const SECTOR: usize = 4096;

struct World {
    _dir: tempfile::TempDir,
    source: PathBuf,
    output: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("demo");
        let output = dir.path().join("out");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&output).unwrap();
        let world = Self {
            _dir: dir,
            source,
            output,
        };
        world.file("session.lock", "☃".as_bytes());
        world.file(
            "level.dat",
            &gzip(&root(&compound(&[named(
                10,
                "Data",
                compound(&[
                    named(3, "version", int(19133)),
                    named(3, "DataVersion", int(4325)),
                    named(8, "LevelName", string("Original name")),
                    named(
                        10,
                        "Player",
                        compound(&[named(8, "Private", string("Don't translate"))]),
                    ),
                ]),
            )]))),
        );
        world
    }

    fn file(&self, path: &str, contents: &[u8]) {
        let target = self.source.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, contents).unwrap();
    }

    fn sample() -> Self {
        let world = Self::new();
        world.file(
            TERRAIN,
            &anvil(&[
                (0, 3, &terrain("Exit", "Turn", "West")),
                (1, 2, &untouched()),
                (2, 0x82, &[]),
                (3, 4, b"unknown bytes"),
            ]),
        );
        world.file(EXTERNAL, b"separate compressed data");
        world.file(OLD, &anvil(&[(0, 1, &legacy("Shop", "Rare", "Journal"))]));
        world.file(
            ENTITY,
            &anvil(&[
                (0, 2, &entities("First", "Compass", "Keeper")),
                (1000, 1, &untouched()),
            ]),
        );
        world.file(UNCHANGED, &anvil(&[(0, 1, &untouched())]));
        world.file(PLAYER, b"opaque player bytes");
        world.file(COMMANDS, b"opaque command storage");
        world.file("data/other.dat", b"not a target");
        fs::create_dir(world.source.join("empty")).unwrap();
        world
    }
}

fn named(ty: u8, name: &str, payload: Vec<u8>) -> Vec<u8> {
    let mut tag = vec![ty];
    tag.extend(string(name));
    tag.extend(payload);
    tag
}

fn compound(members: &[Vec<u8>]) -> Vec<u8> {
    let mut body: Vec<_> = members.iter().flatten().copied().collect();
    body.push(0);
    body
}

fn list(ty: u8, children: &[Vec<u8>]) -> Vec<u8> {
    let mut body = vec![ty];
    body.extend_from_slice(&i32::try_from(children.len()).unwrap().to_be_bytes());
    for child in children {
        body.extend_from_slice(child);
    }
    body
}

fn string(text: &str) -> Vec<u8> {
    nbt::encoded_string(text).unwrap()
}
fn int(value: i32) -> Vec<u8> {
    value.to_be_bytes().to_vec()
}
fn root(compound: &[u8]) -> Vec<u8> {
    [b"\x0a\0\0".as_slice(), compound].concat()
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn anvil(chunks: &[(usize, u8, &[u8])]) -> Vec<u8> {
    let mut out = vec![0; 2 * SECTOR];
    out[SECTOR..].fill(0xD5);
    for &(slot, compression, chunk) in chunks {
        let payload = match compression {
            1 => gzip(chunk),
            2 => {
                let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(chunk).unwrap();
                encoder.finish().unwrap()
            }
            _ => chunk.to_vec(),
        };
        let sector = out.len() / SECTOR;
        let allocated = (5 + payload.len()).div_ceil(SECTOR);
        out[slot * 4..slot * 4 + 4].copy_from_slice(
            &u32::try_from((sector << 8) | allocated)
                .unwrap()
                .to_be_bytes(),
        );
        out.extend_from_slice(&u32::try_from(payload.len() + 1).unwrap().to_be_bytes());
        out.push(compression);
        out.extend_from_slice(&payload);
        out.resize((sector + allocated) * SECTOR, 0xEE);
    }
    out
}

fn payload(data: &[u8], slot: usize) -> (u8, Vec<u8>) {
    use std::io::Read;
    let record = sectors(data, slot);
    let len = u32::from_be_bytes(record[..4].try_into().unwrap()) as usize;
    let mut raw = Vec::new();
    let payload = &record[5..4 + len];
    match record[4] {
        1 => {
            flate2::read::GzDecoder::new(payload)
                .read_to_end(&mut raw)
                .unwrap();
        }
        2 => {
            flate2::read::ZlibDecoder::new(payload)
                .read_to_end(&mut raw)
                .unwrap();
        }
        _ => raw.extend_from_slice(payload),
    }
    (record[4], raw)
}

fn sectors(data: &[u8], slot: usize) -> &[u8] {
    let entry = u32::from_be_bytes(data[slot * 4..slot * 4 + 4].try_into().unwrap());
    let start = (entry >> 8) as usize * SECTOR;
    let end = start + (entry & 255) as usize * SECTOR;
    &data[start..end]
}

fn action() -> Vec<u8> {
    named(
        10,
        "click_event",
        compound(&[
            named(8, "action", string("run_command")),
            named(8, "command", string("/say DO NOT SHARE")),
        ]),
    )
}

fn terrain(exit: &str, turn: &str, west: &str) -> Vec<u8> {
    let sign = compound(&[
        named(8, "id", string("minecraft:sign")),
        named(3, "x", int(3)),
        named(3, "y", int(73)),
        named(3, "z", int(9)),
        named(
            10,
            "front_text",
            compound(&[
                named(
                    9,
                    "messages",
                    list(
                        10,
                        &[
                            // Direct component + modern wrapper + two empty lines.
                            compound(&[
                                action(),
                                named(8, "text", string(exit)),
                                named(
                                    9,
                                    "extra",
                                    list(
                                        10,
                                        &[compound(&[named(
                                            8,
                                            "translate",
                                            string("quest.direction.key"),
                                        )])],
                                    ),
                                ),
                            ]),
                            compound(&[named(8, "", string(turn))]),
                            compound(&[named(8, "", string(""))]),
                            compound(&[named(8, "", string(""))]),
                        ],
                    ),
                ),
                named(
                    9,
                    "filtered_messages",
                    list(8, &[string("Do not send filtered message")]),
                ),
                named(8, "color", string("blue")),
                named(1, "has_glowing_text", vec![1]),
            ]),
        ),
        named(
            10,
            "back_text",
            compound(&[named(
                9,
                "messages",
                list(8, &[string("Back"), string(""), string(""), string("")]),
            )]),
        ),
    ]);
    let hanging = compound(&[
        named(8, "id", string("minecraft:hanging_sign")),
        named(
            10,
            "front_text",
            compound(&[named(
                9,
                "messages",
                list(8, &[string(west), string(""), string(""), string("")]),
            )]),
        ),
    ]);
    let command = compound(&[
        named(8, "id", string("minecraft:command_block")),
        named(8, "Text1", string("Command block fake sign")),
        action(),
    ]);
    root(&compound(&[
        named(3, "DataVersion", int(4325)),
        named(3, "xPos", int(0)),
        named(3, "zPos", int(0)),
        named(
            9,
            "sections",
            list(
                10,
                &[compound(&[named(
                    10,
                    "block_states",
                    compound(&[
                        named(
                            9,
                            "palette",
                            list(
                                10,
                                &[compound(&[named(8, "Name", string("minecraft:blue_wool"))])],
                            ),
                        ),
                        named(
                            12,
                            "data",
                            [int(1), 0x1234_5678_9abc_def0u64.to_be_bytes().to_vec()].concat(),
                        ),
                    ]),
                )])],
            ),
        ),
        named(9, "block_entities", list(10, &[sign, hanging, command])),
    ]))
}

fn legacy(shop: &str, lore: &str, journal: &str) -> Vec<u8> {
    let sign_line = format!(
        r#"{{"extra" : [{{"translate":"sign.original"}}], "clickEvent" : {{"action":"run_command", "value":"/say secret"}}, "text" : "{shop}"}}"#
    );
    let sign = compound(&[
        named(8, "id", string("Sign")),
        named(8, "Text1", string(&sign_line)),
    ]);
    let lectern = compound(&[
        named(8, "id", string("minecraft:lectern")),
        named(3, "Page", int(1)),
        named(
            10,
            "Book",
            compound(&[
                named(8, "id", string("minecraft:written_book")),
                named(
                    10,
                    "tag",
                    compound(&[
                        named(
                            9,
                            "pages",
                            list(
                                8,
                                &[
                                    string(r#"{"text":"Old page"}"#),
                                    string(&format!(r#""{journal}""#)),
                                ],
                            ),
                        ),
                        named(8, "author", string("Private author")),
                    ]),
                ),
            ]),
        ),
    ]);
    let frame = compound(&[
        named(8, "id", string("minecraft:item_frame")),
        named(
            10,
            "Item",
            compound(&[
                named(8, "id", string("minecraft:map")),
                named(
                    10,
                    "tag",
                    compound(&[named(
                        10,
                        "display",
                        compound(&[
                            named(8, "Name", string(r#"{"text":"Treasure Map"}"#)),
                            named(
                                9,
                                "Lore",
                                list(8, &[string(&format!(r#"{{"text":"{lore}"}}"#))]),
                            ),
                        ]),
                    )]),
                ),
            ]),
        ),
    ]);
    root(&compound(&[
        named(3, "DataVersion", int(2586)),
        named(
            10,
            "Level",
            compound(&[
                named(9, "TileEntities", list(10, &[sign, lectern])),
                named(9, "Entities", list(10, &[frame])),
            ]),
        ),
    ]))
}

fn entities(first: &str, compass: &str, keeper: &str) -> Vec<u8> {
    let displayed = compound(&[
        named(8, "id", string("minecraft:item_display")),
        named(
            10,
            "item",
            compound(&[
                named(8, "id", string("minecraft:compass")),
                named(
                    10,
                    "components",
                    compound(&[
                        named(
                            10,
                            "minecraft:custom_name",
                            compound(&[
                                named(8, "text", string(compass)),
                                named(8, "color", string("red")),
                            ]),
                        ),
                        named(
                            9,
                            "minecraft:lore",
                            list(8, &[string("North"), string("South")]),
                        ),
                        named(
                            10,
                            "minecraft:custom_data",
                            compound(&[named(8, "text", string("Item custom data"))]),
                        ),
                    ]),
                ),
            ]),
        ),
    ]);
    let text = compound(&[
        named(8, "id", string("minecraft:text_display")),
        named(
            9,
            "text",
            list(
                10,
                &[
                    compound(&[named(8, "", string(first))]),
                    compound(&[named(8, "text", string(" direction"))]),
                ],
            ),
        ),
        named(8, "CustomName", string(keeper)),
        named(5, "view_range", 0x7fc0_4242u32.to_be_bytes().to_vec()),
    ]);
    let mob = compound(&[
        named(8, "id", string("minecraft:zombie")),
        named(8, "CustomName", string("Lookalike")),
        named(9, "Passengers", list(10, &[displayed, text])),
    ]);
    root(&compound(&[
        named(3, "DataVersion", int(4325)),
        named(9, "Entities", list(10, &[mob])),
    ]))
}

fn untouched() -> Vec<u8> {
    root(&compound(&[named(
        8,
        "text",
        string("Not an actual entity"),
    )]))
}

fn pick(scan: &super::WorldScan, source: &str, text: &str) -> WorldChange {
    let field = scan
        .fields
        .iter()
        .find(|field| field.source == source)
        .unwrap_or_else(|| panic!("missing {source}"));
    WorldChange {
        id: field.id.clone(),
        text: text.into(),
    }
}

#[test]
fn scoped_scan_and_byte_exact_world_copy() {
    let world = World::sample();
    let reviewed = scan(&world.source).unwrap();
    assert_eq!((reviewed.regions, reviewed.chunks), (4, 8));
    let mut found: Vec<_> = reviewed
        .fields
        .iter()
        .map(|field| field.source.as_str())
        .collect();
    found.sort_unstable();
    assert_eq!(
        found,
        [
            " direction",
            "Back",
            "Compass",
            "Exit",
            "First",
            "Journal",
            "Keeper",
            "North",
            "Old page",
            "Rare",
            "Shop",
            "South",
            "Treasure Map",
            "Turn",
            "West"
        ]
    );
    assert_eq!(
        reviewed
            .unsupported
            .iter()
            .map(|c| (c.compression, c.external, c.count))
            .collect::<Vec<_>>(),
        [(2, true, 1), (4, false, 1)]
    );
    let terrain_before = fs::read(world.source.join(TERRAIN)).unwrap();
    let old_before = fs::read(world.source.join(OLD)).unwrap();
    let entity_before = fs::read(world.source.join(ENTITY)).unwrap();
    let copy = copy_reviewed(
        &world.source,
        &reviewed.digest,
        &world.output,
        &[
            pick(&reviewed, "Exit", "출구"),
            pick(&reviewed, "West", "서쪽"),
            pick(&reviewed, "Shop", "상"),
            pick(&reviewed, "Rare", "희귀"),
            pick(&reviewed, "Journal", "일지"),
            pick(&reviewed, "First", "첫 번째"),
            pick(&reviewed, "Compass", "나침반"),
            pick(&reviewed, "Keeper", "관리인"),
        ],
    )
    .unwrap();
    assert_eq!(copy, world.output.canonicalize().unwrap().join("demo-moru"));
    let terrain_after = fs::read(copy.join(TERRAIN)).unwrap();
    let old_after = fs::read(copy.join(OLD)).unwrap();
    let entity_after = fs::read(copy.join(ENTITY)).unwrap();
    assert_eq!(
        payload(&terrain_after, 0),
        (3, terrain("출구", "Turn", "서쪽"))
    );
    assert_eq!(payload(&old_after, 0), (1, legacy("상", "희귀", "일지")));
    assert_eq!(
        payload(&entity_after, 0),
        (2, entities("첫 번째", "나침반", "관리인"))
    );
    assert_eq!(sectors(&entity_before, 1000), sectors(&entity_after, 1000));
    for slot in 1..=3 {
        assert_eq!(
            sectors(&terrain_before, slot),
            sectors(&terrain_after, slot)
        );
    }
    assert_eq!(&terrain_before[..2 * SECTOR], &terrain_after[..2 * SECTOR]);
    assert_eq!(
        terrain_before,
        fs::read(world.source.join(TERRAIN)).unwrap()
    );
    assert_eq!(old_before, fs::read(world.source.join(OLD)).unwrap());
    assert_eq!(entity_before, fs::read(world.source.join(ENTITY)).unwrap());
    for path in [
        PLAYER,
        COMMANDS,
        EXTERNAL,
        UNCHANGED,
        "level.dat",
        "session.lock",
        "data/other.dat",
    ] {
        assert_eq!(
            fs::read(world.source.join(path)).unwrap(),
            fs::read(copy.join(path)).unwrap()
        );
    }
    assert!(copy.join("empty").is_dir());
}

#[test]
fn direct_book_pages_keep_filtering_and_segmentation() {
    let world = World::new();
    fn book(first: &str, second: &str) -> Vec<u8> {
        let block = compound(&[
            named(8, "id", string("minecraft:lectern")),
            named(3, "Page", int(1)),
            named(
                10,
                "Book",
                compound(&[
                    named(8, "id", string("minecraft:written_book")),
                    named(
                        10,
                        "components",
                        compound(&[named(
                            10,
                            "minecraft:written_book_content",
                            compound(&[
                                named(
                                    9,
                                    "pages",
                                    list(
                                        10,
                                        &[
                                            compound(&[
                                                named(8, "filtered", string("Filtered value")),
                                                named(
                                                    10,
                                                    "raw",
                                                    compound(&[
                                                        action(),
                                                        named(8, "text", string(first)),
                                                    ]),
                                                ),
                                            ]),
                                            compound(&[named(8, "", string(second))]),
                                        ],
                                    ),
                                ),
                                named(8, "title", string("Do not translate title")),
                                named(8, "author", string("Do not translate author")),
                            ]),
                        )]),
                    ),
                ]),
            ),
        ]);
        root(&compound(&[named(9, "block_entities", list(10, &[block]))]))
    }
    world.file(
        TERRAIN,
        &anvil(&[(0, 2, &book("Open page", "Another page"))]),
    );
    let reviewed = scan(&world.source).unwrap();
    assert_eq!(
        reviewed
            .fields
            .iter()
            .map(|field| (field.kind, field.part, field.source.as_str()))
            .collect::<Vec<_>>(),
        [
            (FieldKind::BookPage, Some(1), "Open page"),
            (FieldKind::BookPage, Some(2), "Another page"),
        ]
    );
    let out = copy_reviewed(
        &world.source,
        &reviewed.digest,
        &world.output,
        &[pick(&reviewed, "Open page", "첫째 쪽\n열기")],
    )
    .unwrap();
    assert_eq!(
        payload(&fs::read(out.join(TERRAIN)).unwrap(), 0),
        (2, book("첫째 쪽\n열기", "Another page"))
    );
}

#[test]
fn stale_unreviewed_unsafe_or_overlong_changes_are_not_published() {
    let world = World::sample();
    let reviewed = scan(&world.source).unwrap();
    let safe = || pick(&reviewed, "Turn", "돌기");
    let reject = |digest, parent: &Path, changes: &[WorldChange], code: &str| {
        assert!(
            copy_reviewed(&world.source, digest, parent, changes)
                .unwrap_err()
                .starts_with(code)
        );
        assert!(fs::read_dir(&world.output).unwrap().next().is_none());
    };
    reject("wrong digest", &world.output, &[safe()], "world-changed:");
    reject(
        &reviewed.digest,
        &world.source,
        &[safe()],
        "world-destination:",
    );
    reject(
        &reviewed.digest,
        &world.output,
        &[safe(), safe()],
        "world-changed:",
    );
    reject(
        &reviewed.digest,
        &world.output,
        &[WorldChange {
            id: "../../unreviewed#0:0:0".into(),
            text: "No".into(),
        }],
        "world-changed:",
    );
    reject(
        &reviewed.digest,
        &world.output,
        &[pick(&reviewed, "West", "Too wide for the hanging sign")],
        "world-text:",
    );
    reject(
        &reviewed.digest,
        &world.output,
        &[pick(&reviewed, "Turn", "Two\nlines")],
        "world-text:",
    );
    reject(
        &reviewed.digest,
        &world.output,
        &[pick(&reviewed, "Journal", &"1234567890".repeat(60))],
        "world-text:",
    );
    fs::write(world.source.join(PLAYER), b"opaque player data!").unwrap();
    assert!(
        verify(&world.source, &reviewed.digest)
            .unwrap_err()
            .starts_with("world-changed:")
    );
    reject(&reviewed.digest, &world.output, &[safe()], "world-changed:");
}

#[test]
fn existing_destination_is_never_replaced() {
    let world = World::sample();
    let reviewed = scan(&world.source).unwrap();
    let existing = world.output.join("demo-moru");
    fs::create_dir(&existing).unwrap();
    assert!(
        copy_reviewed(
            &world.source,
            &reviewed.digest,
            &world.output,
            &[pick(&reviewed, "Turn", "돌기")]
        )
        .unwrap_err()
        .starts_with("world-destination:")
    );
    assert!(existing.is_dir());
    let scratch = tempfile::tempdir_in(&world.output).unwrap();
    assert!(crate::output::publish_new_directory(scratch.path(), &existing).is_err());
    assert!(existing.is_dir() && scratch.path().is_dir());
}

#[test]
fn chunk_growth_updates_only_its_own_location() {
    let world = World::new();
    fn large(padding: usize, text: &str) -> Vec<u8> {
        root(&compound(&[
            named(
                7,
                "raw",
                [int(padding.try_into().unwrap()), vec![0xBA; padding]].concat(),
            ),
            named(
                9,
                "Entities",
                list(
                    10,
                    &[compound(&[
                        named(8, "id", string("minecraft:text_display")),
                        named(8, "text", string(text)),
                    ])],
                ),
            ),
        ]))
    }
    let padding = SECTOR - 6 - large(0, "Start").len();
    let before = anvil(&[(0, 3, &large(padding, "Start")), (5, 1, &untouched())]);
    world.file(ENTITY, &before);
    let reviewed = scan(&world.source).unwrap();
    let out = copy_reviewed(
        &world.source,
        &reviewed.digest,
        &world.output,
        &[pick(&reviewed, "Start", "Translation grows")],
    )
    .unwrap();
    let after = fs::read(out.join(ENTITY)).unwrap();
    assert_ne!(&before[..4], &after[..4]);
    assert_eq!(&before[4..], &after[4..before.len()]);
    assert_eq!(payload(&after, 0), (3, large(padding, "Translation grows")));
}

#[test]
fn requires_java_level_and_rejects_old_session_lock() {
    let world = World::new();
    world.file("session.lock", &1u64.to_be_bytes());
    assert!(
        scan(&world.source)
            .unwrap_err()
            .starts_with("world-lock-format:")
    );
    world.file("session.lock", "☃".as_bytes());
    world.file("level.dat", b"not a Java level file");
    assert!(
        scan(&world.source)
            .unwrap_err()
            .starts_with("world-invalid:")
    );
    assert!(Tag::root(&[0x0a, 0, 0, 9, 0, 0, 0, 0, 0, 0, 1, 0]).is_err());
}

#[test]
fn detached_backup_does_not_gain_a_lock_and_detects_one_appearing() {
    let world = World::sample();
    let lock = world.source.join("session.lock");
    fs::remove_file(&lock).unwrap();
    let reviewed = scan(&world.source).unwrap();
    verify(&world.source, &reviewed.digest).unwrap();
    let copy = copy_reviewed(
        &world.source,
        &reviewed.digest,
        &world.output,
        &[pick(&reviewed, "Turn", "돌기")],
    )
    .unwrap();
    assert!(!lock.exists() && !copy.join("session.lock").exists());
    let snapshot = snapshot::Snapshot::open(&world.source).unwrap();
    fs::write(lock, "☃").unwrap();
    assert!(
        snapshot
            .verify_inventory()
            .unwrap_err()
            .starts_with("world-changed:")
    );
}

#[cfg(unix)]
#[test]
fn symlink_is_not_copied_or_followed() {
    let world = World::new();
    std::os::unix::fs::symlink(&world.output, world.source.join("alias")).unwrap();
    assert!(scan(&world.source).unwrap_err().contains("Symbolic links"));
}

// A real separate process is necessary: POSIX F_SETLK is scoped per process.
#[cfg(unix)]
#[test]
fn java_lock_child() {
    use std::io::Read;
    let Some(path) = std::env::var_os("MORU_TEST_WORLD_LOCK") else {
        return;
    };
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    rustix::fs::fcntl_lock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).unwrap();
    let mut out = std::io::stdout().lock();
    writeln!(out, "MORU_TEST_LOCK_READY").unwrap();
    out.flush().unwrap();
    let _ = std::io::stdin().read(&mut [0]);
}

#[cfg(unix)]
#[test]
fn active_java_lock_blocks_scan_copy_and_model_rescan() {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };
    let world = World::sample();
    let reviewed = scan(&world.source).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "world::tests::java_lock_child", "--nocapture"])
        .env("MORU_TEST_WORLD_LOCK", world.source.join("session.lock"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Keep the reader alive for libtest's final status line after stdin is closed.
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let ready = (&mut stdout)
        .lines()
        .take(10)
        .any(|line| line.unwrap().contains("MORU_TEST_LOCK_READY"));
    assert!(ready);
    assert!(scan(&world.source).unwrap_err().starts_with("world-open:"));
    assert!(
        verify(&world.source, &reviewed.digest)
            .unwrap_err()
            .starts_with("world-open:")
    );
    assert!(
        copy_reviewed(
            &world.source,
            &reviewed.digest,
            &world.output,
            &[pick(&reviewed, "Turn", "돌기")]
        )
        .unwrap_err()
        .starts_with("world-open:")
    );
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert!(fs::read_dir(&world.output).unwrap().next().is_none());
}

fn options(force: bool) -> Option<pack::Options> {
    Some(pack::Options {
        source: "en_us".into(),
        target: "ko_kr".into(),
        force,
        dedup: pack::Dedup::None,
        external: false,
    })
}

fn resource_pack(world: &World) {
    use crate::archive::{NewMember, write_zip};
    let files = [
        (
            "pack.mcmeta",
            r#"{"pack":{"pack_format":55,"description":"Original"}}"#,
        ),
        (
            "assets/demo/lang/en_us.json",
            r#"{"quest.direction.key":"Forward","unused":"Keep %s"}"#,
        ),
        (
            "assets/demo/lang/ko_kr.json",
            r#"{"unused":"이전 %s","other":"보존"}"#,
        ),
        ("assets/demo/textures/map.png", "texture bytes"),
    ];
    let members: Vec<_> = files
        .iter()
        .map(|(name, text)| NewMember {
            name,
            data: text.as_bytes(),
            deflate: true,
        })
        .collect();
    world.file("resources.zip", &write_zip(&members).unwrap());
}

fn member(root: &Path, path: &str) -> Vec<u8> {
    crate::archive::Archive::open(&root.join("resources.zip"))
        .unwrap()
        .read(path)
        .unwrap()
        .unwrap()
}

#[test]
fn empty_entity_regions_are_preserved_but_truncated_regions_fail() {
    let world = World::sample();
    world.file(ENTITY, &[]);
    let reviewed = scan(&world.source).unwrap();
    assert_eq!(reviewed.empty_entities, [ENTITY]);
    let change = pick(&reviewed, "Exit", "Out");
    let copy = copy_reviewed(&world.source, &reviewed.digest, &world.output, &[change]).unwrap();
    assert_eq!(fs::metadata(copy.join(ENTITY)).unwrap().len(), 0);
    world.file(ENTITY, &[1]);
    assert!(scan(&world.source).is_err());
    world.file(TERRAIN, &[]);
    world.file(ENTITY, &[]);
    assert!(scan(&world.source).is_err());
}

#[test]
fn existing_pack_cross_checks_references_and_exports_only_the_pack() {
    let world = World::sample();
    assert!(
        scan_with_pack(&world.source, options(false))
            .unwrap_err()
            .starts_with("world-pack-missing")
    );
    resource_pack(&world);
    let original = fs::read(world.source.join("resources.zip")).unwrap();
    let scan = scan_with_pack(&world.source, options(false)).unwrap();
    let report = scan.pack.as_ref().unwrap();
    assert_eq!(report.references["quest.direction.key"], 1);
    assert!(report.missing.iter().any(|key| key == "sign.original"));
    assert_eq!(scan.fields.len(), 2);
    assert_eq!(report.extracted, 0);
    let change = pick(&scan, "Forward", "앞으로");
    let copy = pack::export(&world.source, &scan, &world.output, &[change]).unwrap();
    assert_eq!(fs::read_dir(&copy).unwrap().count(), 1);
    let target: serde_json::Value =
        serde_json::from_slice(&member(&copy, "assets/demo/lang/ko_kr.json")).unwrap();
    assert_eq!(
        target,
        serde_json::json!({"other":"보존","unused":"이전 %s","quest.direction.key":"앞으로"})
    );
    for name in [
        "assets/demo/textures/map.png",
        "pack.mcmeta",
        "assets/demo/lang/en_us.json",
    ] {
        assert_eq!(member(&copy, name), member(&world.source, name));
    }
    assert_eq!(
        original,
        fs::read(world.source.join("resources.zip")).unwrap()
    );
}

#[test]
fn extraction_round_trips_new_and_merged_packs() {
    const FUNCTION: &str = "datapacks/demo/data/demo/function/intro.mcfunction";
    for existing in [false, true] {
        let world = World::sample();
        if existing {
            resource_pack(&world);
        }
        world.file(FUNCTION, br#"execute as @a run tellraw @s [{"text":"Hello","bold":true},{"translate":"quest.direction.key"}]
title @a subtitle {text:'Time!',color:'red'}
say Do not change
"#);
        let original = fs::read(world.source.join(TERRAIN)).unwrap();
        let scan = scan_with_pack(&world.source, options(true)).unwrap();
        let report = scan.pack.as_ref().unwrap();
        assert_eq!(report.existing, existing);
        assert_eq!(report.references["quest.direction.key"], 2);
        let mut changes = vec![pick(&scan, "Back", "뒤"), pick(&scan, "Hello", "안녕")];
        if existing {
            changes.push(pick(&scan, "Forward", "앞"));
        }
        let copy = pack::export(&world.source, &scan, &world.output, &changes).unwrap();
        let checked = scan_with_pack(&copy, options(false)).unwrap();
        let after = checked.pack.as_ref().unwrap();
        assert_eq!(checked.fields.len(), scan.fields.len());
        assert_eq!(after.references["quest.direction.key"], 2);
        for field in &scan.fields {
            if field.id.starts_with("moru.world.") {
                assert_eq!(
                    after.references.get(&field.id),
                    Some(&1),
                    "{}",
                    field.source
                );
            }
        }
        let translated: serde_json::Value =
            serde_json::from_slice(&member(&copy, "assets/moru_world/lang/ko_kr.json")).unwrap();
        assert_eq!(translated[&changes[0].id], "뒤");
        assert_eq!(translated[&changes[1].id], "안녕");
        let command = fs::read_to_string(copy.join(FUNCTION)).unwrap();
        assert!(
            command.contains("execute as @a run tellraw @s")
                && command.contains("\"bold\":true")
                && command.contains("color:'red'")
                && command.ends_with("say Do not change\n")
        );
        assert_eq!(fs::read(world.source.join(TERRAIN)).unwrap(), original);
        if existing {
            assert_eq!(
                member(&copy, "pack.mcmeta"),
                member(&world.source, "pack.mcmeta")
            );
            let ko: serde_json::Value =
                serde_json::from_slice(&member(&copy, "assets/demo/lang/ko_kr.json")).unwrap();
            assert_eq!(ko["quest.direction.key"], "앞");
        } else {
            let meta: serde_json::Value =
                serde_json::from_slice(&member(&copy, "pack.mcmeta")).unwrap();
            assert_eq!(meta["pack"]["pack_format"], 55);
            assert!(!world.source.join("resources.zip").exists());
        }
    }
}

#[test]
fn pack_rejects_stale_or_unknown_changes_and_unsafe_names() {
    let world = World::sample();
    resource_pack(&world);
    let scan = scan_with_pack(&world.source, options(true)).unwrap();
    let export = |change| pack::export(&world.source, &scan, &world.output, &[change]);
    assert!(
        export(WorldChange {
            id: "invented".into(),
            text: "new".into()
        })
        .is_err()
    );
    assert!(export(pick(&scan, "Keep %s", "no format")).is_err());
    world.file("extra", b"changed");
    assert!(
        export(pick(&scan, "Forward", "Go"))
            .unwrap_err()
            .starts_with("world-changed")
    );
    assert_eq!(fs::read_dir(&world.output).unwrap().count(), 0);
    let bad = crate::archive::NewMember {
        name: "../other",
        data: b"bad",
        deflate: false,
    };
    world.file("resources.zip", &crate::archive::write_zip(&[bad]).unwrap());
    assert!(scan_with_pack(&world.source, options(true)).is_err());
}

fn version(world: &World, data_version: i32) {
    world.file(
        "level.dat",
        &gzip(&root(&compound(&[named(
            10,
            "Data",
            compound(&[
                named(3, "version", int(19133)),
                named(3, "DataVersion", int(data_version)),
            ]),
        )]))),
    );
}

#[test]
fn pack_path_and_fallback_follow_the_save_version() {
    const FILE: &str = "datapacks/demo/data/demo/functions/start.mcfunction";
    for (v, modern, fallback) in [
        (2566, false, false),
        (3337, false, true),
        (4786, true, true),
        (5023, true, true),
    ] {
        let world = World::new();
        version(&world, v);
        world.file(FILE, br#"tellraw @a {"text":"Win 50%","bold":true}"#);
        let scan = scan_with_pack(&world.source, options(true)).unwrap();
        let out = pack::export(&world.source, &scan, &world.output, &[]).unwrap();
        let pack = if modern {
            "resourcepacks/resources.zip"
        } else {
            "resources.zip"
        };
        assert!(out.join(pack).is_file());
        let text = fs::read_to_string(out.join(FILE)).unwrap();
        let component: serde_json::Value =
            serde_json::from_str(text.strip_prefix("tellraw @a ").unwrap()).unwrap();
        assert_eq!(component["translate"], "moru.world.start.chat.1.1");
        assert_eq!(component["bold"], true);
        if fallback {
            assert_eq!(component["fallback"], "Win 50%%");
        } else {
            assert!(component.get("fallback").is_none());
        }
        let again = scan_with_pack(&out, options(false)).unwrap();
        assert_eq!(again.pack.unwrap().input.as_deref(), Some(pack));
    }
    let world = World::new();
    version(&world, 2230);
    assert!(
        scan_with_pack(&world.source, options(true))
            .unwrap_err()
            .starts_with("world-pack-version")
    );
}

#[test]
fn external_pack_takes_precedence_and_must_not_change() {
    let world = World::sample();
    resource_pack(&world);
    let zip = world.output.join("outside.zip");
    fs::rename(world.source.join("resources.zip"), &zip).unwrap();
    for embedded in [false, true] {
        if embedded {
            world.file("resources.zip", b"ignored");
        }
        let mut opts = options(true).unwrap();
        opts.external = true;
        let scan = super::scan_selected(&world.source, Some(opts), Some(zip.clone())).unwrap();
        assert_eq!(
            scan.pack.as_ref().unwrap().input.as_deref(),
            Some("outside.zip")
        );
        let change = pick(&scan, "Forward", "앞");
        if embedded {
            fs::write(&zip, b"changed").unwrap();
            assert!(
                pack::export(&world.source, &scan, &world.output, &[change])
                    .unwrap_err()
                    .starts_with("world-changed")
            );
        } else {
            let out = pack::export(&world.source, &scan, &world.output, &[change]).unwrap();
            assert_eq!(
                member(&out, "assets/demo/textures/map.png"),
                b"texture bytes"
            );
            fs::rename(out, world.output.join("first")).unwrap();
        }
    }
}

#[test]
fn dedup_preserves_sign_lines_and_function_context() {
    let world = World::new();
    world.file(TERRAIN, &anvil(&[(0, 2, &terrain("Go", "Go", "West"))]));
    world.file(
        "datapacks/test/data/demo/function/start.mcfunction",
        b"schedule function demo:scene/intro 5s",
    );
    world.file(
        "datapacks/test/data/demo/function/scene/intro.mcfunction",
        br#"tellraw @a "Go"
tellraw @a "Go"
title @a subtitle "Go""#,
    );
    for (mode, unique) in [
        (pack::Dedup::Global, 1),
        (pack::Dedup::Context, 3),
        (pack::Dedup::None, 5),
    ] {
        let mut opts = options(true).unwrap();
        opts.dedup = mode;
        let scan = scan_with_pack(&world.source, Some(opts)).unwrap();
        let report = scan.pack.as_ref().unwrap();
        let go: Vec<_> = scan
            .fields
            .iter()
            .filter(|field| field.source == "Go")
            .collect();
        assert_eq!(go.len(), unique);
        assert_eq!(
            go.iter()
                .map(|field| report.references[&field.id])
                .sum::<usize>(),
            5
        );
        if mode == pack::Dedup::Context {
            let sign = &report.contexts["moru.world.sign.1.1"];
            assert!(sign[0].contains("(3, 73, 9) front #1"));
            assert!(sign[1].contains("front #2"));
            let chat = &report.contexts["moru.world.scene.chat.1.1"];
            assert!(chat[0].contains("demo:scene/intro:1 called by demo:start after 5s"));
        }
    }
}

fn datapack_zip(files: &[(&str, &str)]) -> Vec<u8> {
    use crate::archive::{NewMember, write_zip};
    let mut members = vec![NewMember {
        name: "pack.mcmeta",
        data: br#"{"pack":{"pack_format":71,"description":"Test"}}"#,
        deflate: true,
    }];
    members.extend(files.iter().map(|(name, text)| NewMember {
        name,
        data: text.as_bytes(),
        deflate: true,
    }));
    write_zip(&members).unwrap()
}

#[test]
fn zipped_functions_preserve_macros_assets_and_existing_keys() {
    const FILE: &str = "datapacks/dialogue.zip";
    const INTRO: &str = "data/demo/function/scene/intro.mcfunction";
    let world = World::new();
    resource_pack(&world);
    let macro_line = r#"$execute as $(player) run tellraw @s {"text":"Welcome, $(name)! $(points) points, 50% done.","bold":true,"click_event":{"action":"run_command","command":"/say $(name)"}}"#;
    let other = "$tellraw @s $(whole_component)\r\n$tellraw @a {\"text\":\"$(only)\"}\r\n$tellraw @s {\"translate\":\"dynamic.$(key)\"}\r\n";
    let src = format!(
        "\u{feff}# intro\r\n  {macro_line}\r\n{other}tellraw @a {{\"translate\":\"quest.direction.key\"}}\r\n"
    );
    let zip = datapack_zip(&[
        (INTRO, &src),
        ("data/demo/other.txt", "unchanged"),
        (
            "data/demo/function/logic.mcfunction",
            "scoreboard players add @s score 1",
        ),
    ]);
    world.file(FILE, &zip);
    world.file(
        "datapacks/start/data/demo/function/start.mcfunction",
        b"function demo:scene/intro with storage demo:session",
    );
    let normal = scan_with_pack(&world.source, options(false)).unwrap();
    let report = normal.pack.unwrap();
    assert_eq!(report.references["quest.direction.key"], 1);
    assert!(report.missing.is_empty());
    assert_eq!(report.extracted, 0);
    let scan = scan_with_pack(&world.source, options(true)).unwrap();
    let source = "Welcome, %1$s! %2$s points, 50%% done.";
    let change = pick(&scan, source, "환영합니다, %1$s! %2$s 포인트, 50%% 완료.");
    let key = change.id.clone();
    let report = scan.pack.as_ref().unwrap();
    assert_eq!(report.extracted, 1);
    assert!(report.contexts[&key][0].contains("demo:scene/intro:2 called by demo:start"));
    assert!(
        pack::export(
            &world.source,
            &scan,
            &world.output,
            &[pick(&scan, source, "변수 누락")]
        )
        .is_err()
    );
    let copy = pack::export(&world.source, &scan, &world.output, &[change]).unwrap();
    assert_eq!(fs::read(world.source.join(FILE)).unwrap(), zip);
    let mut archive = crate::archive::Archive::open(&copy.join(FILE)).unwrap();
    let rewritten = String::from_utf8(archive.read(INTRO).unwrap().unwrap()).unwrap();
    assert!(rewritten.starts_with("\u{feff}# intro\r\n  $execute as $(player) run tellraw @s "));
    assert!(rewritten.contains(other));
    let row = rewritten
        .lines()
        .nth(1)
        .unwrap()
        .split_once("tellraw @s ")
        .unwrap()
        .1;
    let json: serde_json::Value = serde_json::from_str(row).unwrap();
    assert_eq!(json["translate"], key);
    assert_eq!(json["fallback"], source);
    assert_eq!(json["with"], serde_json::json!(["$(name)", "$(points)"]));
    assert_eq!(json["bold"], true);
    assert_eq!(json["click_event"]["command"], "/say $(name)");
    for name in [
        "pack.mcmeta",
        "data/demo/other.txt",
        "data/demo/function/logic.mcfunction",
    ] {
        let mut original = crate::archive::Archive::from_bytes(zip.clone()).unwrap();
        assert_eq!(archive.read(name).unwrap(), original.read(name).unwrap());
    }
    let again = scan_with_pack(&copy, options(true)).unwrap();
    assert_eq!(again.pack.as_ref().unwrap().extracted, 0);
    assert_eq!(again.pack.unwrap().references[&key], 1);
}

#[test]
fn command_blocks_expose_only_visible_arguments_and_keep_their_locations() {
    let world = World::new();
    let command = |text: &str| {
        compound(&[
            named(8, "id", string("minecraft:command_block")),
            named(3, "x", int(7)),
            named(3, "y", int(63)),
            named(3, "z", int(-4)),
            named(8, "Command", string(text)),
            named(8, "LastOutput", string("Private output")),
            named(1, "auto", vec![1]),
        ])
    };
    let block = r#"/minecraft:execute if score @s gate matches 1 run minecraft:title @a subtitle {"text":"Gate opened","color":"green"}"#;
    let control = r#"data modify storage demo:quest x set value "tellraw @a secret""#;
    let refs = r#"tellraw @a {"translate":"quest.direction.key"}"#;
    let chunk = root(&compound(&[named(
        9,
        "block_entities",
        list(
            10,
            &[
                command(block),
                command(control),
                command(refs),
                command("function demo:start"),
            ],
        ),
    )]));
    world.file(TERRAIN, &anvil(&[(0, 2, &chunk)]));
    world.file(
        "datapacks/test/data/demo/function/start.mcfunction",
        br#"$title @a actionbar "Next: $(area)""#,
    );
    resource_pack(&world);
    assert!(scan(&world.source).unwrap().fields.is_empty());
    let normal = scan_with_pack(&world.source, options(false)).unwrap();
    assert_eq!(normal.pack.unwrap().references["quest.direction.key"], 1);
    let scan = scan_with_pack(&world.source, options(true)).unwrap();
    let report = scan.pack.as_ref().unwrap();
    assert_eq!(report.extracted, 2);
    let change = pick(&scan, "Gate opened", "문 열림");
    let key = change.id.clone();
    assert!(report.contexts[&key][0].contains("command_block minecraft:overworld (7, 63, -4)"));
    let action = pick(&scan, "Next: %1$s", "다음: %1$s");
    assert!(report.contexts[&action.id][0].contains("called by command_block"));
    let copy = pack::export(&world.source, &scan, &world.output, &[change, action]).unwrap();
    let (_, data) = payload(&fs::read(copy.join(TERRAIN)).unwrap(), 0);
    let blocks = Tag::root(&data).unwrap().get(b"block_entities").unwrap();
    let first = blocks.list().next().unwrap();
    let cmd = first.get(b"Command").unwrap().string().unwrap();
    assert!(cmd.starts_with(block.split_once('{').unwrap().0));
    assert!(cmd.contains("\"color\":\"green\""));
    assert_eq!(
        first.get(b"LastOutput").unwrap().string().unwrap(),
        "Private output"
    );
    assert_eq!(
        blocks
            .list()
            .nth(1)
            .unwrap()
            .get(b"Command")
            .unwrap()
            .string()
            .unwrap(),
        control
    );
    assert_eq!(
        blocks
            .list()
            .nth(2)
            .unwrap()
            .get(b"Command")
            .unwrap()
            .string()
            .unwrap(),
        refs
    );
    assert_eq!(
        scan_with_pack(&copy, options(false))
            .unwrap()
            .pack
            .unwrap()
            .references[&key],
        1
    );
}

#[test]
fn reject_unsafe_or_oversized_datapack_entries_before_export() {
    let world = World::new();
    let path = "datapacks/bad.zip";
    world.file(path, &datapack_zip(&[("../outside", "ignored")]));
    assert!(scan_with_pack(&world.source, options(true)).is_err());
    world.file(
        path,
        &datapack_zip(&[(
            "data/demo/functions/x.mcfunction",
            &"x".repeat(4 * 1024 * 1024 + 1),
        )]),
    );
    assert!(
        scan_with_pack(&world.source, options(true))
            .unwrap_err()
            .contains("world-limit")
    );
    assert_eq!(fs::read_dir(&world.output).unwrap().count(), 0);
}

#[test]
fn macros_and_identical_plain_text_stay_distinct_across_global_dedup() {
    let world = World::new();
    let path = "datapacks/data/data/demo/function/intro.mcfunction";
    let lines = r#"$tellraw @a {text:'Hello $(name)',color:'blue'}
tellraw @a {"text":"Hello $(name)"}
$tellraw $(player) {"text":"Ready?"}
$tellraw @a {"text":"$(name)"}
$tellraw @a {"text":$(dynamic)}
say Test
"#;
    world.file(path, lines.as_bytes());
    let mut opts = options(true).unwrap();
    opts.dedup = pack::Dedup::Global;
    let scan = scan_with_pack(&world.source, Some(opts)).unwrap();
    assert_eq!(scan.fields.len(), 3);
    let variable = pick(&scan, "Hello %1$s", "안녕 %1$s");
    let plain = pick(&scan, "Hello $(name)", "안녕 $(name)");
    assert_ne!(variable.id, plain.id);
    assert!(scan.pack.as_ref().unwrap().contexts[&variable.id][0].contains("demo:intro:1"));
    let out = pack::export(&world.source, &scan, &world.output, &[]).unwrap();
    let result = fs::read_to_string(out.join(path)).unwrap();
    assert!(result.contains(r#""with":['$(name)'],color:'blue'"#));
    assert!(result.contains("$tellraw $(player) {\"translate\":"));
    assert!(result.ends_with(&lines[lines.find("$tellraw @a {\"text\":\"$(name)\"}").unwrap()..]));
    assert_eq!(
        scan_with_pack(&out, options(true))
            .unwrap()
            .pack
            .unwrap()
            .extracted,
        0
    );
}

#[test]
fn pack_key_order_does_not_depend_on_zip_member_order() {
    let files = [
        (
            "data/demo/function/intro/z.mcfunction",
            r#"tellraw @a "Last""#,
        ),
        (
            "data/demo/function/intro/a.mcfunction",
            r#"tellraw @a "First""#,
        ),
    ];
    let loose = World::new();
    let zipped = World::new();
    for (name, text) in files {
        loose.file(&format!("datapacks/demo/{name}"), text.as_bytes());
    }
    zipped.file("datapacks/demo.zip", &datapack_zip(&files));
    let scan = |world: &World| scan_with_pack(&world.source, options(true)).unwrap();
    let a = scan(&loose);
    let b = scan(&zipped);
    assert_eq!(pick(&a, "First", "").id, pick(&b, "First", "").id);
    assert_eq!(a.pack.unwrap().contexts, b.pack.unwrap().contexts);
}

#[test]
fn placed_signs_clicks_and_summons_round_trip_without_editing_command_data() {
    let world = World::new();
    const FILE: &str = "datapacks/demo/data/demo/function/signs/step copy.mcfunction";
    let commands = r##"execute as @a[tag=guide] run setblock 3 73 9 minecraft:warped_wall_hanging_sign[facing=east]{front_text:{messages:["",["",{text:"  LEVEL 1   ",color:"yellow"}],"",""]},back_text:{messages:["1","", "",""]}} replace
summon minecraft:text_display ~ ~1 ~ {text:{text:"Taxi",click_event:{action:"run_command",command:'/tellraw @s {text:"Click here",click_event:{action:"open_url",url:"https://example.org"}}'}},Tags:["Taxi"]}
summon villager 1.5 10 -4 {CustomName:"Bob",Tags:["Bob"],NoAI:1b}
tellraw @s {"text":"0"}
title @a subtitle {"text":"Train departs"}
title @a title {"text":"Platform 2"}
title @p subtitle {"text":"Other"}
title @a title {"text":"Platform 2"}
title @a subtitle {"text":"Train delayed"}
setblock 4 73 9 oak_hanging_sign{front_text:{messages:["","  LEVEL 1   ","",""]}}
setblock 3 73 9 chest{Items:[{text:"Private"}]}
execute if entity @e[nbt={CustomName:"Bob"}] run say Nothing
"##;
    world.file(FILE, commands.as_bytes());
    world.file(
        TERRAIN,
        &anvil(&[(0, 2, &terrain("Start", "LEVEL 1", "West"))]),
    );
    let mut opts = options(true).unwrap();
    opts.dedup = pack::Dedup::Context;
    let scan = scan_with_pack(&world.source, Some(opts)).unwrap();
    let report = scan.pack.as_ref().unwrap();
    let check = |text: &str| {
        let field = scan
            .fields
            .iter()
            .find(|f| f.source == text)
            .unwrap_or_else(|| panic!("missing: {text}"));
        &report.contexts[&field.id][0]
    };
    assert!(check("  LEVEL 1   ").contains("(3, 73, 9) front #2"));
    assert!(check("  LEVEL 1   ").contains("LEVEL 1"));
    assert!(check("1").contains("back #1"));
    assert!(check("Taxi").contains("(~, ~1, ~)"));
    assert!(check("Click here").contains("click"));
    assert!(check("Bob").contains("(1.5, 10, -4)"));
    assert!(check("Platform 2").contains("Train departs"));
    assert!(check("Train departs").contains("Platform 2"));
    assert!(!check("Other").contains("Platform 2"));
    let title = &report.contexts[&pick(&scan, "Platform 2", "").id];
    assert_eq!(title.len(), 2);
    assert!(title[1].contains("Train delayed"));
    let signs = &report.contexts[&pick(&scan, "  LEVEL 1   ", "").id];
    assert_eq!(signs.len(), 2);
    assert!(!signs[1].contains("same sign coordinates"));
    assert!(
        !scan
            .fields
            .iter()
            .any(|f| matches!(f.source.as_str(), "Private" | "Nothing"))
    );
    assert!(scan.fields.iter().any(|f| f.source == "0"));
    let copy = pack::export(
        &world.source,
        &scan,
        &world.output,
        &[pick(&scan, "Taxi", "택시")],
    )
    .unwrap();
    let after = fs::read_to_string(copy.join(FILE)).unwrap();
    for untouched in [
        "@a[tag=guide]",
        "https://example.org",
        "Tags:[\"Bob\"]",
        "NoAI:1b",
        "CustomName:\"Bob\"}]",
        "chest{Items:[{text:\"Private\"}]}",
    ] {
        assert!(after.contains(untouched), "{untouched}");
    }
    let checked = scan_with_pack(&copy, options(false)).unwrap();
    let rescanned = checked.pack.unwrap();
    assert_eq!(rescanned.references, report.references);
    assert_eq!(rescanned.contexts, report.contexts);
    assert_eq!(
        fs::read_to_string(world.source.join(FILE)).unwrap(),
        commands
    );
}

#[test]
fn native_click_book_title_and_entity_name_stay_out_of_direct_editing() {
    let world = World::new();
    let command = r##"/tellraw @s {text:"Channel",click_event:{action:"open_url",url:"https://example.org"}}"##;
    let sign = compound(&[
        named(8, "id", string("minecraft:sign")),
        named(
            10,
            "front_text",
            compound(&[named(
                9,
                "messages",
                list(
                    10,
                    &[compound(&[named(
                        9,
                        "extra",
                        list(
                            10,
                            &[
                                compound(&[
                                    named(8, "text", string("Link")),
                                    named(
                                        10,
                                        "click_event",
                                        compound(&[
                                            named(8, "action", string("run_command")),
                                            named(8, "command", string(command)),
                                        ]),
                                    ),
                                ]),
                                compound(&[named(8, "text", string("End"))]),
                            ],
                        ),
                    )])],
                ),
            )]),
        ),
    ]);
    let lectern = compound(&[
        named(8, "id", string("minecraft:lectern")),
        named(
            10,
            "Book",
            compound(&[
                named(8, "id", string("minecraft:written_book")),
                named(
                    10,
                    "components",
                    compound(&[named(
                        10,
                        "minecraft:written_book_content",
                        compound(&[
                            named(10, "title", compound(&[named(8, "raw", string("Journal"))])),
                            named(8, "author", string("Private author")),
                        ]),
                    )]),
                ),
            ]),
        ),
    ]);
    let mob = compound(&[
        named(8, "id", string("minecraft:villager")),
        named(8, "CustomName", string("Alice")),
    ]);
    let chunk = root(&compound(&[
        named(9, "block_entities", list(10, &[sign, lectern])),
        named(9, "Entities", list(10, &[mob])),
    ]));
    world.file(TERRAIN, &anvil(&[(0, 2, &chunk)]));
    let direct = scan(&world.source).unwrap();
    assert!(
        direct
            .fields
            .iter()
            .all(|f| matches!(f.source.as_str(), "Link" | "End"))
    );
    let scan = scan_with_pack(&world.source, options(true)).unwrap();
    let changes = [
        pick(&scan, "Alice", "앨리스"),
        pick(&scan, "Channel", "채널"),
        pick(&scan, "Journal", "일지"),
    ];
    assert_eq!(scan.fields.len(), 5);
    let contexts = &scan.pack.as_ref().unwrap().contexts;
    assert!(!format!("{contexts:?}").contains("https://"));
    assert!(contexts[&changes[1].id][0].contains("click chat"));
    assert!(!contexts[&pick(&scan, "End", "").id][0].contains("click"));
    let copy = pack::export(&world.source, &scan, &world.output, &changes).unwrap();
    let (_, data) = payload(&fs::read(copy.join(TERRAIN)).unwrap(), 0);
    let blocks = Tag::root(&data).unwrap().get(b"block_entities").unwrap();
    let sign = blocks
        .list()
        .next()
        .unwrap()
        .get(b"front_text")
        .unwrap()
        .get(b"messages")
        .unwrap()
        .list()
        .next()
        .unwrap();
    let cmd = sign
        .get(b"extra")
        .unwrap()
        .list()
        .next()
        .unwrap()
        .get(b"click_event")
        .unwrap()
        .get(b"command")
        .unwrap()
        .string()
        .unwrap();
    assert!(
        cmd.starts_with("/tellraw @s ")
            && cmd.contains("https://example.org")
            && cmd.contains(&changes[1].id)
    );
    let book = blocks
        .list()
        .nth(1)
        .unwrap()
        .get(b"Book")
        .unwrap()
        .get(b"components")
        .unwrap();
    assert!(book.get(b"minecraft:custom_name").is_some());
    let content = book.get(b"minecraft:written_book_content").unwrap();
    assert_eq!(
        content
            .get(b"title")
            .unwrap()
            .get(b"raw")
            .unwrap()
            .string()
            .unwrap(),
        "Journal"
    );
    assert_eq!(
        content.get(b"author").unwrap().string().unwrap(),
        "Private author"
    );
    assert_eq!(
        scan_with_pack(&copy, options(false))
            .unwrap()
            .pack
            .unwrap()
            .references,
        scan.pack.unwrap().references
    );
}

#[test]
fn lectern_book_name_uses_the_chunk_version_in_an_upgraded_world() {
    let world = World::new();
    let book = compound(&[
        named(8, "id", string("minecraft:written_book")),
        named(
            10,
            "components",
            compound(&[named(
                10,
                "minecraft:written_book_content",
                compound(&[named(8, "title", string("Guide"))]),
            )]),
        ),
    ]);
    let lectern = compound(&[
        named(8, "id", string("minecraft:lectern")),
        named(10, "Book", book),
    ]);
    let chunk = root(&compound(&[
        named(3, "DataVersion", 4189_i32.to_be_bytes().to_vec()),
        named(9, "block_entities", list(10, &[lectern])),
    ]));
    world.file(TERRAIN, &anvil(&[(0, 2, &chunk)]));
    let scan = scan_with_pack(&world.source, options(true)).unwrap();
    let copy = pack::export(&world.source, &scan, &world.output, &[]).unwrap();
    let (_, data) = payload(&fs::read(copy.join(TERRAIN)).unwrap(), 0);
    let block = Tag::root(&data)
        .unwrap()
        .get(b"block_entities")
        .unwrap()
        .list()
        .next()
        .unwrap();
    let name = block
        .get(b"Book")
        .unwrap()
        .get(b"components")
        .unwrap()
        .get(b"minecraft:custom_name")
        .unwrap();
    let json: serde_json::Value =
        serde_json::from_str(&name.string().expect("1.21.4 stores JSON strings")).unwrap();
    assert_eq!(json["translate"], pick(&scan, "Guide", "").id);
    assert_eq!(
        scan_with_pack(&copy, options(false))
            .unwrap()
            .pack
            .unwrap()
            .references,
        scan.pack.unwrap().references
    );
}

#[test]
fn legacy_sign_commands_in_zip_keep_their_json_layer_and_links() {
    use std::io::Read;
    let world = World::new();
    version(&world, 2586);
    let file = "datapacks/example.zip";
    let member = "data/demo/functions/old.mcfunction";
    let commands = r##"setblock ~ ~1 ~ oak_sign{Text1:'{"text":"Here","clickEvent":{"action":"run_command","value":"/tellraw @s {\\"text\\":\\"Go now\\"}"}}',Text2:'{"text":"2024.12.24"}'}
summon minecraft:villager 1 2 3 {CustomName:'{"text":"Trader"}'}
tellraw @s {"text":"3!","clickEvent":{"action":"suggest_command","value":"/tellraw @s \"Keep\""}}
tellraw @s {"text":"---->"}
"##;
    world.file(file, &datapack_zip(&[(member, commands)]));
    let scan = scan_with_pack(&world.source, options(true)).unwrap();
    let report = scan.pack.as_ref().unwrap();
    assert_eq!(report.extracted, 5);
    for text in ["Here", "Go now", "2024.12.24", "Trader", "3!"] {
        assert!(
            scan.fields.iter().any(|field| field.source == text),
            "{text}"
        );
    }
    let copy = pack::export(&world.source, &scan, &world.output, &[]).unwrap();
    let checked = scan_with_pack(&copy, options(false)).unwrap();
    assert_eq!(checked.pack.unwrap().references, report.references);
    let mut zip = zip::ZipArchive::new(fs::File::open(copy.join(file)).unwrap()).unwrap();
    let mut function = String::new();
    zip.by_name(member)
        .unwrap()
        .read_to_string(&mut function)
        .unwrap();
    assert!(function.contains(r#"\"Keep\""#) && function.contains("---->"));
    assert!(!function.contains("fallback") && !function.contains("Go now"));
}

#[test]
fn preview_groups_faces_and_pages_and_keeps_fonts_out_of_commands() {
    use crate::archive::{NewMember, write_zip};
    let world = World::new();
    let files = [
        (
            "pack.mcmeta",
            r#"{"pack":{"pack_format":55,"description":"Preview"}}"#,
        ),
        ("assets/demo/lang/en_us.json", r#"{"quest.label":"Enter"}"#),
        (
            "assets/demo/font/menu.json",
            r#"{"providers":[{"type":"reference","id":"demo:icons"}]}"#,
        ),
        (
            "assets/demo/font/icons.json",
            r#"{"providers":[{"type":"space","advances":{"A":5}},{"type":"reference","id":"demo:menu"}]}"#,
        ),
        ("assets/demo/font/unused.json", r#"{"providers":[]}"#),
    ];
    let members = files
        .iter()
        .map(|(name, text)| NewMember {
            name,
            data: text.as_bytes(),
            deflate: true,
        })
        .collect::<Vec<_>>();
    world.file("resources.zip", &write_zip(&members).unwrap());
    let sign = compound(&[
        named(8, "id", string("minecraft:sign")),
        named(
            10,
            "front_text",
            compound(&[named(
                9,
                "messages",
                list(
                    10,
                    &[
                        compound(&[
                            named(8, "font", string("demo:menu")),
                            named(8, "text", string("First")),
                            named(
                                9,
                                "extra",
                                list(10, &[compound(&[named(8, "text", string("Second"))])]),
                            ),
                        ]),
                        compound(&[named(8, "text", string(" - "))]),
                    ],
                ),
            )]),
        ),
        named(
            10,
            "back_text",
            compound(&[named(9, "messages", list(8, &[string(""), string("Back")]))]),
        ),
    ]);
    let lectern = compound(&[
        named(8, "id", string("minecraft:lectern")),
        named(
            10,
            "Book",
            compound(&[
                named(8, "id", string("minecraft:written_book")),
                named(
                    10,
                    "components",
                    compound(&[named(
                        10,
                        "minecraft:written_book_content",
                        compound(&[named(
                            9,
                            "pages",
                            list(8, &[string("Page 1"), string("Page 2")]),
                        )]),
                    )]),
                ),
            ]),
        ),
    ]);
    let chunk = root(&compound(&[named(
        9,
        "block_entities",
        list(10, &[sign, lectern]),
    )]));
    world.file(TERRAIN, &anvil(&[(0, 2, &chunk)]));
    let commands = r#"setblock 1 2 3 oak_sign{front_text:{messages:["",{translate:"quest.label",font:"demo:menu"},"",""]}}
tellraw @a {text:"Caption",font:"demo:menu",click_event:{action:"run_command",command:'/tellraw @s "Separate"'}}
"#;
    world.file(
        "datapacks/test/data/demo/function/a.mcfunction",
        commands.as_bytes(),
    );
    for scan in [
        scan(&world.source).unwrap(),
        scan_with_pack(&world.source, options(true)).unwrap(),
    ] {
        let preview = &scan.preview;
        assert_eq!(preview.fonts.len(), 2);
        let surface = |source| {
            let id = pick(&scan, source, "").id;
            preview
                .surfaces
                .iter()
                .find(|s| s.runs.iter().any(|r| r.key.as_ref() == Some(&id)))
                .unwrap()
        };
        let face = surface("First");
        assert_eq!(face.runs.len(), 3);
        assert_eq!(face.runs[1].font.as_deref(), Some("demo:menu"));
        assert_eq!(face.runs[2].text, " - ");
        assert_eq!(face.runs[2].line, 1);
        assert_eq!(surface("Back").part, 2);
        assert_eq!(surface("Back").runs[0].line, 1);
        assert_eq!(surface("Page 1").part, 1);
        assert_eq!(surface("Page 2").part, 2);
        if scan.pack.is_some() {
            let separate = pick(&scan, "Separate", "").id;
            assert!(
                preview
                    .surfaces
                    .iter()
                    .flat_map(|s| &s.runs)
                    .all(|r| r.key.as_ref() != Some(&separate))
            );
            assert_eq!(
                surface("Caption").runs[0].font.as_deref(),
                Some("demo:menu")
            );
        }
    }
    let existing = scan_with_pack(&world.source, options(false)).unwrap();
    let sign = &existing.preview.surfaces[0];
    assert_eq!(sign.kind, FieldKind::Sign);
    assert_eq!(sign.runs[0].line, 1);
    assert_eq!(sign.runs[0].key.as_deref(), Some("quest.label"));
    assert_eq!(sign.runs[0].font.as_deref(), Some("demo:menu"));
}

#[test]
fn preview_inherits_array_style_and_separates_dynamic_lines() {
    let world = World::new();
    let sign = compound(&[
        named(8, "id", string("minecraft:sign")),
        named(
            8,
            "Text1",
            string(r#"[{"text":"","font":"demo:menu"},{"text":"Top"}]"#),
        ),
        named(8, "Text2", string(r#"{"selector":"@s"}"#)),
        named(
            8,
            "Text3",
            string(r#"{"text":"Bottom","extra":[{"text":"X","font":"demo:other"},{"text":"Y"}]}"#),
        ),
    ]);
    let chunk = root(&compound(&[named(9, "block_entities", list(10, &[sign]))]));
    world.file(TERRAIN, &anvil(&[(0, 2, &chunk)]));
    world.file(
        "datapacks/demo/data/demo/function/start.mcfunction",
        br#"tellraw @s [{text:"",font:{id:"demo:menu"}},{text:"Talk"}]"#,
    );
    for scan in [
        scan(&world.source).unwrap(),
        scan_with_pack(&world.source, options(true)).unwrap(),
    ] {
        let meta = serde_json::to_value(&scan.preview).unwrap();
        let find = |name| {
            let key = pick(&scan, name, "").id;
            meta["surfaces"]
                .as_array()
                .unwrap()
                .iter()
                .find_map(|s| {
                    s["runs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|run| run["key"] == key)
                        .map(|run| (s, run))
                })
                .unwrap()
        };
        assert_eq!(find("Top").1["font"], "demo:menu");
        assert_eq!(find("Top").0["dynamic"], true);
        assert_eq!(find("X").1["font"], "demo:other");
        assert!(find("Y").1["font"].is_null());
        if scan.pack.is_some() {
            assert_eq!(find("Talk").1["font"], "demo:menu");
        }
    }
}

#[test]
fn preview_font_fallback_preserves_custom_providers_and_source() {
    let font = "assets/demo/font/menu.json";
    let original =
        r#"{"note":"keep","providers":[{"type":"space","advances":{"A":3},"extra":42}]}"#;
    for (data_version, force) in [(3337, false), (4325, false), (4325, true)] {
        let world = World::new();
        version(&world, data_version);
        let bytes = datapack_zip(&[
            (font, original),
            ("assets/demo/font/unrelated.json", r#"{"providers":[]}"#),
            ("assets/demo/lang/en_us.json", r#"{"quest.label":"Enter"}"#),
        ]);
        world.file("resources.zip", &bytes);
        world.file(
            "datapacks/test/data/demo/functions/a.mcfunction",
            br#"tellraw @a {"translate":"quest.label","font":"demo:menu"}"#,
        );
        let scan = scan_with_pack(&world.source, options(force)).unwrap();
        assert!(scan.preview.editable_fonts.contains("demo:menu"));
        let change = pick(&scan, "Enter", "입장");
        let export = |ids: &[String]| {
            pack::export_with_fonts(
                &world.source,
                &scan,
                &world.output,
                std::slice::from_ref(&change),
                ids,
            )
        };
        for bad in ["demo:unrelated", "minecraft:default", "demo:../escape"] {
            assert!(export(&[bad.into()]).is_err());
        }
        let root = export(&["demo:menu".into()]).unwrap();
        let patched: serde_json::Value = serde_json::from_slice(&member(&root, font)).unwrap();
        assert_eq!(patched["note"], "keep");
        assert_eq!(patched["providers"][0]["extra"], 42);
        assert_eq!(
            patched["providers"][1]["type"],
            if data_version >= 3463 {
                "reference"
            } else {
                "legacy_unicode"
            }
        );
        assert_eq!(fs::read(world.source.join("resources.zip")).unwrap(), bytes);
        let translated: serde_json::Value =
            serde_json::from_slice(&member(&root, "assets/demo/lang/ko_kr.json")).unwrap();
        assert_eq!(translated["quest.label"], "입장");
    }
}

#[test]
fn preview_uses_indexed_font_before_jar_stub_and_keeps_pack_priority() {
    let world = World::sample();
    let mut result = scan(&world.source).unwrap();
    let p = &mut result.preview;
    p.load_client_fonts(&world.source, 4556);
    assert!(p.client.is_none());
    let root = "assets/minecraft/font/default.json";
    let pack = datapack_zip(&[(
        root,
        r#"{"providers":[{"type":"space","advances":{"A":3}}]}"#,
    )]);
    world.file("resources.zip", &pack);
    p.load_fonts(fs::File::open(world.source.join("resources.zip")).unwrap());
    let jar = datapack_zip(&[
        ("version.json", r#"{"world_version":4556}"#),
        (
            root,
            r#"{"providers":[{"type":"reference","id":"minecraft:include/unifont"}]}"#,
        ),
        (
            "assets/minecraft/font/include/unifont.json",
            r#"{"providers":[]}"#,
        ),
    ]);
    world.file("versions/1.21.10/1.21.10.jar", &jar);
    world.file(
        "versions/1.21.10/1.21.10.json",
        br#"{"assetIndex":{"id":"27"}}"#,
    );
    world.file(
        "assets/indexes/27.json",
        br#"{"objects":{
        "minecraft/font/include/unifont.json":{"hash":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
        "minecraft/font/unifont.zip":{"hash":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
    }}"#,
    );
    world.file(
        "assets/objects/aa/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        br#"{"providers":[{"type":"unihex","hex_file":"minecraft:font/unifont.zip"}]}"#,
    );
    world.file(
        "assets/objects/bb/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        &datapack_zip(&[("font.hex", "AC00:11111111111111111111111111111111")]),
    );
    p.load_client_fonts(&world.source, 4900);
    assert_eq!(p.client.as_ref().unwrap().data_version, 4556);
    assert_eq!(p.fonts["minecraft:default"][0]["type"], "space");
    assert_eq!(p.fonts["minecraft:default"][1]["type"], "reference");
    assert_eq!(p.fonts["minecraft:include/unifont"][0]["type"], "unihex");
    assert!(p.assets.contains_key("minecraft:font/unifont.zip"));
    for (kind, n) in [(FieldKind::Sign, 11), (FieldKind::HangingSign, 7)] {
        assert!(super::fields::check_suggestion(kind, "A", &"가".repeat(n)).is_ok());
        assert!(super::fields::check_suggestion(kind, "A", &"가".repeat(n + 1)).is_err());
    }
}
