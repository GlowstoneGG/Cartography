//! Reader and writer for Cartography (`.carto`) maps. `SPEC.md` at the repository root is the
//! format; this crate follows it and knows nothing about any server.
//!
//! ```no_run
//! let bytes = std::fs::read("lobby.carto")?;
//! let map = cartography::read(&bytes)?;
//! let again = cartography::write(&map, cartography::Compression::Zlib)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    io::{Read, Write},
};

mod nbt;

pub const MAGIC: &[u8; 8] = b"CARTOMAP";
pub const VERSION: u16 = 1;
pub const EXTENSION: &str = "carto";

pub const MAX_TABLE: usize = 1 << 20;
pub const MAX_CHUNKS: usize = 1 << 20;
pub const MAX_CHUNK_BYTES: usize = 16 << 20;
pub const MAX_NBT_BYTES: usize = 2 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }

    fn context(self, what: impl fmt::Display) -> Self {
        Error(format!("{what}: {}", self.0))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn fail<T>(message: impl Into<String>) -> Result<T, Error> {
    Err(Error::new(message))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    None = 0,
    Zlib = 1,
}

/// Namespaced opaque bytes, by key, in key order.
pub type UserData = BTreeMap<String, Vec<u8>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Map {
    pub data_version: i32,
    pub min_section: i8,
    pub max_section: i8,
    pub block_states: Vec<String>,
    pub biomes: Vec<String>,
    pub user_data: UserData,
    /// Sorted by (x, z).
    pub chunks: Vec<Chunk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub x: i32,
    pub z: i32,
    /// Ascending y. A missing section is air over plains.
    pub sections: Vec<Section>,
    pub block_entities: Vec<BlockEntity>,
    pub heightmaps: BTreeMap<String, Heightmap>,
    pub user_data: UserData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub y: i8,
    /// Values index [`Map::block_states`].
    pub blocks: Container,
    /// Values index [`Map::biomes`].
    pub biomes: Container,
    pub block_light: Light,
    pub sky_light: Light,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Light {
    NotStored,
    Zero,
    Full,
    /// One nibble per block, the even index in the low nibble.
    Array(Box<[u8; 2048]>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockEntity {
    /// Within the chunk, 0 to 15.
    pub x: u8,
    pub y: i32,
    pub z: u8,
    /// Empty when it is the block's own type.
    pub id: String,
    /// Network-form NBT: tag type 10 and an unnamed compound payload.
    pub nbt: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heightmap {
    pub bits: u8,
    pub data: Vec<u64>,
}

/// What a container holds: its entry count and the narrowest width it may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Blocks,
    Biomes,
}

impl Kind {
    pub const fn entries(self) -> usize {
        match self {
            Kind::Blocks => 4096,
            Kind::Biomes => 64,
        }
    }

    /// The width the spec requires for a palette of `n` entries; 0 when there is one.
    pub fn bits(self, n: usize) -> u8 {
        if n <= 1 {
            return 0;
        }
        let min = match self {
            Kind::Blocks => 4,
            Kind::Biomes => 1,
        };
        ceil_log2(n).max(min)
    }
}

fn ceil_log2(n: usize) -> u8 {
    (usize::BITS - (n - 1).leading_zeros()) as u8
}

fn longs_for(entries: usize, bits: u8) -> usize {
    if bits == 0 {
        0
    } else {
        entries.div_ceil(64 / bits as usize)
    }
}

/// A paletted container in vanilla's packing (`SimpleBitStorage`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub palette: Vec<u32>,
    pub bits: u8,
    pub data: Vec<u64>,
}

impl Container {
    pub fn single(value: u32) -> Self {
        Container {
            palette: vec![value],
            bits: 0,
            data: vec![],
        }
    }

    /// Packs `values` (one per entry, in index order) with the palette in first-seen order.
    pub fn from_values(kind: Kind, values: &[u32]) -> Result<Self, Error> {
        if values.len() != kind.entries() {
            return fail(format!(
                "expected {} values, got {}",
                kind.entries(),
                values.len()
            ));
        }
        let mut palette: Vec<u32> = vec![];
        let mut slots = std::collections::HashMap::new();
        let indexes: Vec<u32> = values
            .iter()
            .map(|&v| {
                *slots.entry(v).or_insert_with(|| {
                    palette.push(v);
                    palette.len() as u32 - 1
                })
            })
            .collect();
        let bits = kind.bits(palette.len());
        let mut data = vec![0u64; longs_for(kind.entries(), bits)];
        if bits > 0 {
            let per = 64 / bits as usize;
            for (i, index) in indexes.into_iter().enumerate() {
                data[i / per] |= u64::from(index) << ((i % per) * bits as usize);
            }
        }
        Ok(Container {
            palette,
            bits,
            data,
        })
    }

    /// Calls `f` with each entry's palette index, in index order.
    pub fn for_each_index(&self, entries: usize, mut f: impl FnMut(u32)) {
        if self.bits == 0 {
            (0..entries).for_each(|_| f(0));
            return;
        }
        let per = 64 / self.bits as usize;
        let mask = (1u64 << self.bits) - 1;
        let mut left = entries;
        for &word in &self.data {
            let mut word = word;
            for _ in 0..per.min(left) {
                f((word & mask) as u32);
                word >>= self.bits;
            }
            left = left.saturating_sub(per);
        }
    }

    /// Each entry's value (a table index), in index order.
    pub fn values(&self, kind: Kind) -> Vec<u32> {
        let mut out = Vec::with_capacity(kind.entries());
        self.for_each_index(kind.entries(), |i| out.push(self.palette[i as usize]));
        out
    }

    fn check(&self, kind: Kind, table: usize) -> Result<(), Error> {
        let n = self.palette.len();
        if n == 0 || n > kind.entries() {
            return fail(format!("palette of {n} entries"));
        }
        if self.palette.iter().any(|&v| v as usize >= table) {
            return fail("palette entry outside its table");
        }
        if self.palette.iter().collect::<HashSet<_>>().len() != n {
            return fail("palette entries repeat");
        }
        if self.bits != kind.bits(n) {
            return fail(format!("{} bits for a palette of {n}", self.bits));
        }
        if self.data.len() != longs_for(kind.entries(), self.bits) {
            return fail("wrong data length");
        }
        if self.bits > 0 && n < 1 << self.bits {
            let mut ok = true;
            self.for_each_index(kind.entries(), |i| ok &= (i as usize) < n);
            if !ok {
                return fail("data index outside the palette");
            }
        }
        Ok(())
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend((self.palette.len() as u16).to_be_bytes());
        self.palette
            .iter()
            .for_each(|v| out.extend(v.to_be_bytes()));
        if self.palette.len() > 1 {
            out.push(self.bits);
            self.data.iter().for_each(|w| out.extend(w.to_be_bytes()));
        }
    }

    fn read(r: &mut Bytes, kind: Kind, table: usize) -> Result<Self, Error> {
        let n = r.u16()? as usize;
        let palette = (0..n).map(|_| r.u32()).collect::<Result<Vec<_>, _>>()?;
        let (bits, data) = if n > 1 {
            let bits = r.u8()?;
            if bits != kind.bits(n) {
                return fail(format!("{bits} bits for a palette of {n}"));
            }
            let longs = longs_for(kind.entries(), bits);
            (
                bits,
                (0..longs).map(|_| r.u64()).collect::<Result<Vec<_>, _>>()?,
            )
        } else {
            (0, vec![])
        };
        let container = Container {
            palette,
            bits,
            data,
        };
        container.check(kind, table)?;
        Ok(container)
    }
}

impl Light {
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Light::NotStored => out.push(0),
            Light::Zero => out.push(1),
            Light::Full => out.push(2),
            Light::Array(a) => {
                out.push(3);
                out.extend_from_slice(&a[..]);
            }
        }
    }

    fn read(r: &mut Bytes) -> Result<Self, Error> {
        Ok(match r.u8()? {
            0 => Light::NotStored,
            1 => Light::Zero,
            2 => Light::Full,
            3 => Light::Array(Box::new(r.take(2048)?.try_into().unwrap())),
            kind => return fail(format!("light kind {kind}")),
        })
    }
}

/// A forward-only reader over a byte slice.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let (head, rest) = self
            .0
            .split_at_checked(n)
            .ok_or_else(|| Error::new("truncated"))?;
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn i8(&mut self) -> Result<i8, Error> {
        Ok(self.u8()? as i8)
    }

    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, Error> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    fn string(&mut self) -> Result<&'a str, Error> {
        let n = self.u16()? as usize;
        std::str::from_utf8(self.take(n)?).map_err(|_| Error::new("string is not UTF-8"))
    }

    fn table(&mut self) -> Result<Vec<String>, Error> {
        let n = self.u32()? as usize;
        if n > MAX_TABLE || n > self.0.len() / 2 {
            return fail(format!("table of {n} names"));
        }
        let names: Vec<String> = (0..n)
            .map(|_| self.string().map(str::to_owned))
            .collect::<Result<_, _>>()?;
        if names.iter().collect::<HashSet<_>>().len() != n {
            return fail("table names repeat");
        }
        Ok(names)
    }

    fn user_data(&mut self) -> Result<UserData, Error> {
        let n = self.u16()?;
        let mut out = UserData::new();
        let mut last: Option<&str> = None;
        for _ in 0..n {
            let key = self.string()?;
            if !valid_key(key) || last.is_some_and(|l| l >= key) {
                return fail(format!("user data key {key:?} is invalid or out of order"));
            }
            last = Some(key);
            let len = self.u32()? as usize;
            out.insert(key.to_owned(), self.take(len)?.to_vec());
        }
        Ok(out)
    }
}

fn valid_key(key: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'))
    };
    key.split_once(':')
        .is_some_and(|(ns, path)| ok(ns) && ok(path))
}

fn put_string(out: &mut Vec<u8>, s: &str) -> Result<(), Error> {
    let len = u16::try_from(s.len()).map_err(|_| Error::new("string longer than 65535 bytes"))?;
    out.extend(len.to_be_bytes());
    out.extend(s.as_bytes());
    Ok(())
}

fn put_user_data(out: &mut Vec<u8>, data: &UserData) -> Result<(), Error> {
    let n = u16::try_from(data.len()).map_err(|_| Error::new("too many user data keys"))?;
    out.extend(n.to_be_bytes());
    for (key, bytes) in data {
        if !valid_key(key) {
            return fail(format!("user data key {key:?} is invalid"));
        }
        put_string(out, key)?;
        out.extend(
            u32::try_from(bytes.len())
                .map_err(|_| Error::new("user data too long"))?
                .to_be_bytes(),
        );
        out.extend(bytes);
    }
    Ok(())
}

/// One chunk's place in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry {
    pub x: i32,
    pub z: i32,
    pub offset: usize,
    pub stored_length: usize,
    pub raw_length: usize,
    pub crc: u32,
}

/// A file whose header is read and checked. Chunks are read on demand.
pub struct Reader<'a> {
    bytes: &'a [u8],
    pub data_version: i32,
    pub compression: Compression,
    pub min_section: i8,
    pub max_section: i8,
    pub block_states: Vec<String>,
    pub biomes: Vec<String>,
    pub user_data: UserData,
    pub index: Vec<IndexEntry>,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        let mut r = Bytes(bytes);
        if r.take(8)? != MAGIC {
            return fail("not a Cartography map");
        }
        let version = r.u16()?;
        if version != VERSION {
            return fail(format!("unsupported Cartography version {version}"));
        }
        let data_version = r.i32()?;
        let compression = match r.u8()? {
            0 => Compression::None,
            1 => Compression::Zlib,
            c => return fail(format!("unknown compression {c}")),
        };
        let (min_section, max_section) = (r.i8()?, r.i8()?);
        if min_section > max_section {
            return fail("min_section is above max_section");
        }
        let block_states = r.table().map_err(|e| e.context("block states"))?;
        let biomes = r.table().map_err(|e| e.context("biomes"))?;
        let user_data = r.user_data()?;

        let count = r.u32()? as usize;
        if count > MAX_CHUNKS || count > r.0.len() / 20 {
            return fail(format!("{count} chunks"));
        }
        let mut raw_index = Vec::with_capacity(count);
        for _ in 0..count {
            raw_index.push((
                r.i32()?,
                r.i32()?,
                r.u32()? as usize,
                r.u32()? as usize,
                r.u32()?,
            ));
        }
        let header_end = bytes.len() - r.0.len();
        if crc32fast::hash(&bytes[..header_end]).to_be_bytes() != r.array::<4>()? {
            return fail("header checksum mismatch");
        }

        let mut offset = header_end + 4;
        let mut index: Vec<IndexEntry> = Vec::with_capacity(count);
        for (x, z, stored_length, raw_length, crc) in raw_index {
            if index.last().is_some_and(|l| (l.x, l.z) >= (x, z)) {
                return fail("chunk index is not sorted");
            }
            if raw_length > MAX_CHUNK_BYTES {
                return fail(format!("chunk {x},{z} inflates to {raw_length} bytes"));
            }
            if compression == Compression::None && raw_length != stored_length {
                return fail(format!("chunk {x},{z}: stored and raw lengths differ"));
            }
            index.push(IndexEntry {
                x,
                z,
                offset,
                stored_length,
                raw_length,
                crc,
            });
            offset = offset
                .checked_add(stored_length)
                .ok_or_else(|| Error::new("chunk lengths overflow"))?;
        }
        if offset != bytes.len() {
            return fail("chunk lengths don't match the file size");
        }
        Ok(Reader {
            bytes,
            data_version,
            compression,
            min_section,
            max_section,
            block_states,
            biomes,
            user_data,
            index,
        })
    }

    /// The chunk at (x, z), if the map has one.
    pub fn chunk(&self, x: i32, z: i32) -> Option<Result<Chunk, Error>> {
        let at = self
            .index
            .binary_search_by_key(&(x, z), |e| (e.x, e.z))
            .ok()?;
        Some(self.read_chunk(&self.index[at]))
    }

    pub fn read_chunk(&self, entry: &IndexEntry) -> Result<Chunk, Error> {
        let IndexEntry { x, z, .. } = *entry;
        self.inflate_and_parse(entry)
            .map_err(|e| e.context(format!("chunk {x},{z}")))
    }

    fn inflate_and_parse(&self, entry: &IndexEntry) -> Result<Chunk, Error> {
        let stored = &self.bytes[entry.offset..entry.offset + entry.stored_length];
        if crc32fast::hash(stored) != entry.crc {
            return fail("checksum mismatch");
        }
        let raw;
        let bytes = match self.compression {
            Compression::None => stored,
            Compression::Zlib => {
                let mut out = Vec::with_capacity(entry.raw_length);
                let mut decoder = flate2::read::ZlibDecoder::new(stored);
                (&mut decoder)
                    .take(entry.raw_length as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| Error::new(format!("inflate: {e}")))?;
                if out.len() != entry.raw_length {
                    return fail("inflated length differs from the index");
                }
                if decoder.total_in() != stored.len() as u64 {
                    return fail("bytes after the zlib stream");
                }
                raw = out;
                &raw[..]
            }
        };
        self.parse_chunk(entry.x, entry.z, bytes)
    }

    fn parse_chunk(&self, x: i32, z: i32, bytes: &[u8]) -> Result<Chunk, Error> {
        let mut r = Bytes(bytes);
        let count = r.u16()?;
        let mut sections: Vec<Section> = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let y = r.i8()?;
            if y < self.min_section || y > self.max_section {
                return fail(format!(
                    "section {y} outside {}..={}",
                    self.min_section, self.max_section
                ));
            }
            if sections.last().is_some_and(|s| s.y >= y) {
                return fail("sections are not in ascending y");
            }
            let blocks = Container::read(&mut r, Kind::Blocks, self.block_states.len())
                .map_err(|e| e.context(format!("section {y} blocks")))?;
            let biomes = Container::read(&mut r, Kind::Biomes, self.biomes.len())
                .map_err(|e| e.context(format!("section {y} biomes")))?;
            let block_light = Light::read(&mut r)?;
            let sky_light = Light::read(&mut r)?;
            sections.push(Section {
                y,
                blocks,
                biomes,
                block_light,
                sky_light,
            });
        }

        let (lowest, highest) = (
            i32::from(self.min_section) * 16,
            i32::from(self.max_section) * 16 + 15,
        );
        let count = r.u16()?;
        let mut block_entities = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let xz = r.u8()?;
            let y = r.i32()?;
            if !(lowest..=highest).contains(&y) {
                return fail(format!("block entity at y {y} outside the map"));
            }
            let id = r.string()?.to_owned();
            let len = r.u32()? as usize;
            if len > MAX_NBT_BYTES {
                return fail("block entity NBT over 2 MiB");
            }
            let nbt = r.take(len)?.to_vec();
            nbt::check_compound(&nbt)?;
            block_entities.push(BlockEntity {
                x: xz >> 4,
                y,
                z: xz & 15,
                id,
                nbt,
            });
        }

        let count = r.u8()?;
        let bits = heightmap_bits(self.min_section, self.max_section);
        let mut heightmaps = BTreeMap::new();
        for _ in 0..count {
            let name = r.string()?.to_owned();
            if heightmaps
                .last_key_value()
                .is_some_and(|(last, _)| *last >= name)
            {
                return fail("heightmaps are not in ascending name order");
            }
            if r.u8()? != bits {
                return fail(format!("heightmap {name} must be {bits} bits"));
            }
            let data = (0..longs_for(256, bits))
                .map(|_| r.u64())
                .collect::<Result<Vec<_>, _>>()?;
            heightmaps.insert(name, Heightmap { bits, data });
        }
        let user_data = r.user_data()?;
        if !r.0.is_empty() {
            return fail("trailing chunk data");
        }
        Ok(Chunk {
            x,
            z,
            sections,
            block_entities,
            heightmaps,
            user_data,
        })
    }
}

/// The heightmap width for a map of these sections: `ceil(log2(height + 1))`.
pub fn heightmap_bits(min_section: i8, max_section: i8) -> u8 {
    let height = (i32::from(max_section) - i32::from(min_section) + 1) as usize * 16;
    ceil_log2(height + 1)
}

/// Reads and checks a whole map.
pub fn read(bytes: &[u8]) -> Result<Map, Error> {
    let reader = Reader::new(bytes)?;
    let chunks = reader
        .index
        .iter()
        .map(|e| reader.read_chunk(e))
        .collect::<Result<_, _>>()?;
    Ok(Map {
        data_version: reader.data_version,
        min_section: reader.min_section,
        max_section: reader.max_section,
        block_states: reader.block_states,
        biomes: reader.biomes,
        user_data: reader.user_data,
        chunks,
    })
}

fn encode_chunk(map: &Map, chunk: &Chunk) -> Result<Vec<u8>, Error> {
    let mut out = vec![];
    out.extend(
        u16::try_from(chunk.sections.len())
            .map_err(|_| Error::new("too many sections"))?
            .to_be_bytes(),
    );
    let mut last = None;
    for s in &chunk.sections {
        if s.y < map.min_section || s.y > map.max_section || last.is_some_and(|l| l >= s.y) {
            return fail(format!("section {} is out of range or order", s.y));
        }
        last = Some(s.y);
        s.blocks
            .check(Kind::Blocks, map.block_states.len())
            .map_err(|e| e.context(format!("section {} blocks", s.y)))?;
        s.biomes
            .check(Kind::Biomes, map.biomes.len())
            .map_err(|e| e.context(format!("section {} biomes", s.y)))?;
        out.push(s.y as u8);
        s.blocks.write(&mut out);
        s.biomes.write(&mut out);
        s.block_light.write(&mut out);
        s.sky_light.write(&mut out);
    }

    out.extend(
        u16::try_from(chunk.block_entities.len())
            .map_err(|_| Error::new("too many block entities"))?
            .to_be_bytes(),
    );
    let (lowest, highest) = (
        i32::from(map.min_section) * 16,
        i32::from(map.max_section) * 16 + 15,
    );
    for e in &chunk.block_entities {
        if e.x > 15 || e.z > 15 || !(lowest..=highest).contains(&e.y) {
            return fail("block entity outside the map");
        }
        if e.nbt.len() > MAX_NBT_BYTES {
            return fail("block entity NBT over 2 MiB");
        }
        nbt::check_compound(&e.nbt)?;
        out.push(e.x << 4 | e.z);
        out.extend(e.y.to_be_bytes());
        put_string(&mut out, &e.id)?;
        out.extend((e.nbt.len() as u32).to_be_bytes());
        out.extend(&e.nbt);
    }

    let bits = heightmap_bits(map.min_section, map.max_section);
    out.push(u8::try_from(chunk.heightmaps.len()).map_err(|_| Error::new("too many heightmaps"))?);
    for (name, h) in &chunk.heightmaps {
        if h.bits != bits || h.data.len() != longs_for(256, bits) {
            return fail(format!("heightmap {name} must be {bits} bits"));
        }
        put_string(&mut out, name)?;
        out.push(h.bits);
        h.data.iter().for_each(|w| out.extend(w.to_be_bytes()));
    }
    put_user_data(&mut out, &chunk.user_data)?;
    if out.len() > MAX_CHUNK_BYTES {
        return fail(format!("chunk {},{} is over 16 MiB", chunk.x, chunk.z));
    }
    Ok(out)
}

/// Writes a map. Fails, writing nothing, on anything a reader would refuse.
pub fn write(map: &Map, compression: Compression) -> Result<Vec<u8>, Error> {
    if map.min_section > map.max_section {
        return fail("min_section is above max_section");
    }
    let mut header = MAGIC.to_vec();
    header.extend(VERSION.to_be_bytes());
    header.extend(map.data_version.to_be_bytes());
    header.push(compression as u8);
    header.push(map.min_section as u8);
    header.push(map.max_section as u8);
    if map.chunks.len() > MAX_CHUNKS {
        return fail(format!("{} chunks", map.chunks.len()));
    }
    for table in [&map.block_states, &map.biomes] {
        if table.len() > MAX_TABLE {
            return fail(format!("table of {} names", table.len()));
        }
        if table.iter().collect::<HashSet<_>>().len() != table.len() {
            return fail("table names repeat");
        }
        header.extend((table.len() as u32).to_be_bytes());
        for name in table {
            put_string(&mut header, name)?;
        }
    }
    put_user_data(&mut header, &map.user_data)?;

    header.extend((map.chunks.len() as u32).to_be_bytes());
    let mut stored = Vec::with_capacity(map.chunks.len());
    let mut last = None;
    for chunk in &map.chunks {
        if last.is_some_and(|l| l >= (chunk.x, chunk.z)) {
            return fail("chunks are not sorted by (x, z) or repeat");
        }
        last = Some((chunk.x, chunk.z));
        let raw = encode_chunk(map, chunk)
            .map_err(|e| e.context(format!("chunk {},{}", chunk.x, chunk.z)))?;
        let bytes = match compression {
            Compression::None => raw.clone(),
            Compression::Zlib => {
                let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::best());
                z.write_all(&raw)
                    .and_then(|_| z.finish())
                    .map_err(|e| Error::new(e.to_string()))?
            }
        };
        header.extend(chunk.x.to_be_bytes());
        header.extend(chunk.z.to_be_bytes());
        header.extend((bytes.len() as u32).to_be_bytes());
        header.extend((raw.len() as u32).to_be_bytes());
        header.extend(crc32fast::hash(&bytes).to_be_bytes());
        stored.push(bytes);
    }
    let crc = crc32fast::hash(&header);
    header.extend(crc.to_be_bytes());
    for bytes in stored {
        header.extend(bytes);
    }
    Ok(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_follow_the_spec() {
        assert_eq!(Kind::Blocks.bits(1), 0);
        assert_eq!(Kind::Blocks.bits(2), 4);
        assert_eq!(Kind::Blocks.bits(17), 5);
        assert_eq!(Kind::Blocks.bits(257), 9);
        assert_eq!(Kind::Blocks.bits(4096), 12);
        assert_eq!(Kind::Biomes.bits(2), 1);
        assert_eq!(Kind::Biomes.bits(9), 4);
        assert_eq!(heightmap_bits(-4, 19), 9);
    }

    #[test]
    fn packing_round_trips_through_every_width() {
        for n in [1usize, 2, 16, 17, 256, 257, 4096] {
            let values: Vec<u32> = (0..4096).map(|i| (i % n) as u32 * 3).collect();
            let c = Container::from_values(Kind::Blocks, &values).unwrap();
            assert_eq!(c.values(Kind::Blocks), values, "{n}");
            c.check(Kind::Blocks, 3 * n).unwrap();
        }
    }
}
