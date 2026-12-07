//! The conformance files in `testdata/`. Every implementation must decode each `valid/*.carto`
//! to its `.json`, write the uncompressed ones back byte for byte, and refuse every
//! `invalid/*.carto`.
//!
//! Regenerate with `cargo test --test vectors -- --ignored generate`.
use cartography::*;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};

fn testdata() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../testdata")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn light(l: &Light) -> Value {
    match l {
        Light::NotStored => json!("none"),
        Light::Zero => json!("zero"),
        Light::Full => json!("full"),
        Light::Array(a) => json!(hex(&a[..])),
    }
}

fn user_data(d: &UserData) -> Value {
    Value::Object(d.iter().map(|(k, v)| (k.clone(), json!(hex(v)))).collect())
}

/// The expected decoding, with every container and heightmap unpacked.
fn describe(map: &Map) -> Value {
    let chunks: Vec<Value> = map
        .chunks
        .iter()
        .map(|c| {
            let heightmaps: serde_json::Map<String, Value> = c
                .heightmaps
                .iter()
                .map(|(name, h)| {
                    let container = Container {
                        palette: (0..1 << h.bits).collect(),
                        bits: h.bits,
                        data: h.data.clone(),
                    };
                    let mut values = vec![];
                    container.for_each_index(256, |v| values.push(v));
                    (name.clone(), json!(values))
                })
                .collect();
            json!({
                "x": c.x,
                "z": c.z,
                "sections": c.sections.iter().map(|s| json!({
                    "y": s.y,
                    "blocks": s.blocks.values(Kind::Blocks),
                    "biomes": s.biomes.values(Kind::Biomes),
                    "block_light": light(&s.block_light),
                    "sky_light": light(&s.sky_light),
                })).collect::<Vec<_>>(),
                "block_entities": c.block_entities.iter().map(|e| json!({
                    "x": e.x, "y": e.y, "z": e.z, "id": e.id, "nbt": hex(&e.nbt),
                })).collect::<Vec<_>>(),
                "heightmaps": heightmaps,
                "user_data": user_data(&c.user_data),
            })
        })
        .collect();
    json!({
        "data_version": map.data_version,
        "min_section": map.min_section,
        "max_section": map.max_section,
        "block_states": map.block_states,
        "biomes": map.biomes,
        "user_data": user_data(&map.user_data),
        "chunks": chunks,
    })
}

/// NBT `{CustomName: "loot"}` in network form.
fn chest_nbt() -> Vec<u8> {
    let mut nbt = vec![10, 8];
    nbt.extend(10u16.to_be_bytes());
    nbt.extend(b"CustomName");
    nbt.extend(4u16.to_be_bytes());
    nbt.extend(b"loot");
    nbt.push(0);
    nbt
}

/// One chunk, one section of stone with one block of air, nothing else.
fn minimal() -> Map {
    let mut blocks = vec![0u32; 4096];
    blocks[0] = 1;
    Map {
        data_version: 5023,
        min_section: -4,
        max_section: 19,
        block_states: vec!["minecraft:stone".into(), "minecraft:air".into()],
        biomes: vec!["minecraft:plains".into()],
        user_data: UserData::new(),
        chunks: vec![Chunk {
            x: 0,
            z: 0,
            sections: vec![Section {
                y: 4,
                blocks: Container::from_values(Kind::Blocks, &blocks).unwrap(),
                biomes: Container::single(0),
                block_light: Light::NotStored,
                sky_light: Light::NotStored,
            }],
            block_entities: vec![],
            heightmaps: BTreeMap::new(),
            user_data: UserData::new(),
        }],
    }
}

/// Everything the format holds: two chunks, a wide section, biomes, light, block entities,
/// heightmaps and user data.
fn mixed() -> Map {
    let mut block_states: Vec<String> = vec![
        "minecraft:air".into(),
        "minecraft:stone".into(),
        "minecraft:chest[facing=north,type=single,waterlogged=false]".into(),
        "minecraft:oak_stairs[facing=east,half=bottom,shape=straight,waterlogged=false]".into(),
    ];
    block_states.extend((0..300).map(|i| format!("example:tile[shade={i}]")));
    let biomes = vec![
        "minecraft:plains".into(),
        "minecraft:desert".into(),
        "minecraft:river".into(),
    ];

    let low: Vec<u32> = (0..4096u32)
        .map(|i| {
            if i < 256 {
                1
            } else if i == 300 {
                2
            } else if i % 7 == 0 {
                3
            } else {
                0
            }
        })
        .collect();
    let wide: Vec<u32> = (0..4096u32).map(|i| 4 + i % 300).collect();
    let cells: Vec<u32> = (0..64u32).map(|i| i % 3).collect();
    let mut nibbles = Box::new([0u8; 2048]);
    for (i, b) in nibbles.iter_mut().enumerate() {
        *b = (i % 16) as u8 | (15 - (i % 16) as u8) << 4;
    }
    let bits = heightmap_bits(-4, 19);
    let height = |seed: u32| {
        let values: Vec<u32> = (0..256u32).map(|i| (i * seed) % 385).collect();
        let per = 64 / bits as usize;
        let mut data = vec![0u64; 256usize.div_ceil(per)];
        for (i, v) in values.into_iter().enumerate() {
            data[i / per] |= u64::from(v) << ((i % per) * bits as usize);
        }
        Heightmap { bits, data }
    };

    let first = Chunk {
        x: -1,
        z: 0,
        sections: vec![
            Section {
                y: -4,
                blocks: Container::from_values(Kind::Blocks, &low).unwrap(),
                biomes: Container::from_values(Kind::Biomes, &cells).unwrap(),
                block_light: Light::Array(nibbles),
                sky_light: Light::Full,
            },
            Section {
                y: 0,
                blocks: Container::from_values(Kind::Blocks, &wide).unwrap(),
                biomes: Container::single(1),
                block_light: Light::Zero,
                sky_light: Light::NotStored,
            },
        ],
        // Block index 300 of section -4 is x 12, y 1, z 2: y = -64 + 1.
        block_entities: vec![BlockEntity {
            x: 12,
            y: -63,
            z: 2,
            id: String::new(),
            nbt: chest_nbt(),
        }],
        heightmaps: BTreeMap::from([
            ("MOTION_BLOCKING".into(), height(7)),
            ("WORLD_SURFACE".into(), height(11)),
        ]),
        user_data: UserData::from([("example:note".into(), b"first".to_vec())]),
    };
    let second = Chunk {
        x: 0,
        z: 3,
        sections: vec![Section {
            y: 19,
            blocks: Container::single(1),
            biomes: Container::single(2),
            block_light: Light::NotStored,
            sky_light: Light::NotStored,
        }],
        block_entities: vec![],
        heightmaps: BTreeMap::new(),
        user_data: UserData::new(),
    };
    Map {
        data_version: 5023,
        min_section: -4,
        max_section: 19,
        block_states,
        biomes,
        user_data: UserData::from([
            ("example.vectors:about".into(), b"conformance".to_vec()),
            ("example:empty".into(), vec![]),
        ]),
        chunks: vec![first, second],
    }
}

/// Edits chunk 0's payload in an uncompressed single-chunk file and fixes its lengths and
/// checksums, so the reader gets past them to the defect.
fn patch_chunk(bytes: &[u8], edit: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let reader = Reader::new(bytes).unwrap();
    assert_eq!(reader.index.len(), 1);
    let entry = reader.index[0];
    let header_end = entry.offset - 4;
    let mut payload = bytes[entry.offset..].to_vec();
    edit(&mut payload);
    let mut out = bytes[..header_end].to_vec();
    let at = header_end - 20;
    out[at + 8..at + 12].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    out[at + 12..at + 16].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    out[at + 16..at + 20].copy_from_slice(&crc32fast::hash(&payload).to_be_bytes());
    let crc = crc32fast::hash(&out);
    out.extend(crc.to_be_bytes());
    out.extend(payload);
    out
}

fn invalid() -> Vec<(&'static str, Vec<u8>)> {
    let base = write(&minimal(), Compression::None).unwrap();
    // The payload: u16 sections, i8 y, u16 palette length, u32 × 2 palette, u8 bits, longs.
    let mut bad_magic = base.clone();
    bad_magic[0] = b'X';
    let mut header_crc = base.clone();
    header_crc[30] ^= 1;
    let mut chunk_crc = base.clone();
    *chunk_crc.last_mut().unwrap() ^= 1;
    vec![
        ("bad-magic", bad_magic),
        ("header-checksum", header_crc),
        ("chunk-checksum", chunk_crc),
        ("truncated", base[..base.len() - 1].to_vec()),
        ("section-outside-map", patch_chunk(&base, |p| p[2] = 20)),
        (
            "palette-outside-table",
            patch_chunk(&base, |p| p[9..13].copy_from_slice(&9u32.to_be_bytes())),
        ),
        (
            "palette-repeats",
            patch_chunk(&base, |p| p[9..13].copy_from_slice(&1u32.to_be_bytes())),
        ),
        ("wrong-bits", patch_chunk(&base, |p| p[13] = 5)),
        ("data-outside-palette", patch_chunk(&base, |p| p[21] = 0x02)),
        ("trailing-chunk-data", patch_chunk(&base, |p| p.push(0))),
        (
            "bad-light-kind",
            patch_chunk(&base, |p| {
                let at = 14 + 256 * 8 + 2 + 4;
                p[at] = 4;
            }),
        ),
    ]
}

fn valid() -> Vec<(&'static str, Map, Compression)> {
    vec![
        ("minimal", minimal(), Compression::None),
        ("mixed", mixed(), Compression::Zlib),
        ("mixed-uncompressed", mixed(), Compression::None),
    ]
}

#[test]
#[ignore]
fn generate() {
    let root = testdata();
    for dir in ["valid", "invalid"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    for (name, map, compression) in valid() {
        fs::write(
            root.join(format!("valid/{name}.carto")),
            write(&map, compression).unwrap(),
        )
        .unwrap();
        let text = serde_json::to_string(&describe(&map)).unwrap();
        fs::write(root.join(format!("valid/{name}.json")), text + "\n").unwrap();
    }
    for (name, bytes) in invalid() {
        fs::write(root.join(format!("invalid/{name}.carto")), bytes).unwrap();
    }
}

#[test]
fn valid_files_decode_to_their_json_and_write_back() {
    for (name, _, compression) in valid() {
        let bytes = fs::read(testdata().join(format!("valid/{name}.carto"))).unwrap();
        let map = read(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let expected: Value = serde_json::from_str(
            &fs::read_to_string(testdata().join(format!("valid/{name}.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(describe(&map), expected, "{name}");
        if compression == Compression::None {
            assert_eq!(
                write(&map, Compression::None).unwrap(),
                bytes,
                "{name} rewrites differently"
            );
        }
    }
}

#[test]
fn invalid_files_are_refused() {
    let dir = testdata().join("invalid");
    let mut seen = 0;
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let bytes = fs::read(&path).unwrap();
        assert!(read(&bytes).is_err(), "{} was accepted", path.display());
        seen += 1;
    }
    assert_eq!(seen, invalid().len());
}

#[test]
fn one_chunk_reads_without_the_others() {
    let bytes = write(&mixed(), Compression::Zlib).unwrap();
    let reader = Reader::new(&bytes).unwrap();
    let chunk = reader.chunk(0, 3).unwrap().unwrap();
    assert_eq!(chunk, mixed().chunks[1]);
    assert!(reader.chunk(5, 5).is_none());

    // A damaged first chunk doesn't stop the second from loading.
    let mut damaged = bytes.clone();
    damaged[reader.index[0].offset + 5] ^= 0xff;
    let reader = Reader::new(&damaged).unwrap();
    assert!(reader.chunk(-1, 0).unwrap().is_err());
    assert_eq!(reader.chunk(0, 3).unwrap().unwrap(), mixed().chunks[1]);
}
