# Cartography map format, version 1

A Cartography file (`.carto`) holds a Minecraft map: block states, biomes, block entities and,
optionally, light, heightmaps and namespaced user data. It is made for maps that are authored
once and loaded many times, such as lobbies, arenas and tracks.

- **Each chunk is compressed on its own** and listed in an index, so a reader can load one chunk
  without inflating the rest.
- **Names are stored once.** The file has one table of block states and one of biomes. Sections
  refer to entries by number.
- **Sections use vanilla's packing,** so a JVM server can put a section's longs straight into its
  own paletted container.
- **Compression is zlib, or none.** Every language reads it without a native library.

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119.

## Encoding

- Integers are big-endian: `u8`, `i8`, `u16`, `u32`, `i32`, `u64`.
- A `string` is a `u16` byte length, then that many bytes of UTF-8 (not Java's modified UTF-8).
- A section is 16×16×16 blocks. Block index = `y << 8 | z << 4 | x`; biome cell index (4×4×4) =
  `y << 4 | z << 2 | x`. These are vanilla's orders.

## File

```text
header:
  magic            8 bytes  "CARTOMAP"
  version          u16      1
  data_version     i32      Minecraft DataVersion the names belong to (26.3 is 5023)
  compression      u8       0 = none, 1 = zlib (RFC 1950)
  min_section      i8       lowest section y the map was made for (-4 for a vanilla overworld)
  max_section      i8       highest section y, inclusive (19 for a vanilla overworld);
                            min_section ≤ max_section
  block_states     table
  biomes           table
  user_data        user data
  chunk_count      u32
  index            chunk_count × index entry, sorted by (x, z), no duplicates
  header_crc       u32      CRC-32 (ISO-HDLC, as zlib's crc32) of every header byte before it
chunks:
  chunk_count stored chunks, in index order, with no gaps
```

```text
table:
  count            u32
  count × string   distinct names

index entry:
  x, z             i32, i32   chunk coordinates
  stored_length    u32        bytes of this chunk in the file
  raw_length       u32        bytes once inflated; equals stored_length when compression = 0
  crc              u32        CRC-32 of the stored bytes
```

A chunk's offset is the end of the header plus the stored lengths of the chunks before it. The
last chunk ends at the end of the file. With zlib, a chunk's stored bytes are exactly one zlib
stream, with nothing after it.

### Names

- A block state is its canonical name: `namespace:path`, then, when the block has properties,
  `[key=value,...]` with every property present and keys in ascending byte order. For example
  `minecraft:oak_stairs[facing=east,half=bottom,shape=straight,waterlogged=false]`. A namespace
  other than `minecraft` is a custom block. A reader that doesn't know it decides what to do with
  it.
- A biome is its registry name, such as `minecraft:plains`.
- Names belong to `data_version`. A reader at another version MAY upgrade them or MAY refuse the
  file. It MUST NOT silently use a name it doesn't know as some other state.

### User data

```text
user data:
  count            u16
  count × entry:   key string · length u32 · bytes
```

Keys are `namespace:path` from `[a-z0-9_.-]`, unique and in ascending byte order. Bytes are
opaque. A reader MUST skip keys it doesn't know. Registered keys are listed below.

## Chunk

Once inflated, a chunk is exactly `raw_length` bytes:

```text
section_count      u16
sections           section_count × section, ascending y, no duplicates
block_entity_count u16
block_entities     block_entity_count × block entity
heightmap_count    u8
heightmaps         heightmap_count × heightmap, names in ascending byte order, no duplicates
user_data          user data
```

A section that isn't listed is all `minecraft:air` over `minecraft:plains`, with no light
stored. Writers SHOULD leave such sections out.

### Section

```text
y                  i8        section y, min_section ≤ y ≤ max_section
blocks             container of 4096 entries, values index block_states
biomes             container of 64 entries, values index biomes
block_light        light
sky_light          light
```

```text
container:
  palette_length   u16        n, 1 ≤ n ≤ entries
  palette          n × u32    table indexes, distinct
  when n > 1:
    bits           u8         blocks: max(4, ceil(log2 n)); biomes: max(1, ceil(log2 n))
    data           ceil(entries / floor(64 / bits)) × u64
```

`data` packs one palette index per entry, `floor(64 / bits)` to a long, starting at the low bits.
No entry spans two longs: vanilla's `SimpleBitStorage`. A writer MUST set unused high bits to
zero. A reader MUST refuse any other `bits` and any index ≥ n. With n = 1 every entry is
`palette[0]`.

Up to 256 block states (8 bits) and 8 biomes (3 bits), these are the widths vanilla's
`PalettedContainer` uses for an indirect palette, so its data can be used as is. Wider sections
stay indirect here (up to 12 bits). A reader re-packs them into whatever its server uses.

```text
light:
  kind             u8   0 = not stored, 1 = all 0, 2 = all 15, 3 = array follows
  array            2048 bytes when kind = 3: one nibble per block in block index order,
                   the even index in the low nibble (vanilla's DataLayer)
```

A reader that needs light it wasn't given computes it.

### Block entity

```text
xz                 u8      x << 4 | z within the chunk
y                  i32     absolute block y, min_section × 16 ≤ y ≤ max_section × 16 + 15
id                 string  block entity type, like minecraft:chest; empty = the block's own type
nbt_length         u32
nbt                        network-form NBT: tag type 10, then a compound payload with no name.
                           No id, x, y or z keys.
```

There MUST be a block at that position whose block has a block entity type. A reader MAY refuse
a block entity on a block with none.

### Heightmap

```text
name               string  vanilla's Heightmap.Types name, such as MOTION_BLOCKING
bits               u8      ceil(log2((max_section - min_section + 1) × 16 + 1))
data               ceil(256 / floor(64 / bits)) × u64, packed as a container's data
```

Values are vanilla's: one above the highest matching block, counted from `min_section × 16`,
index `z << 4 | x`.

## Reading untrusted files

A file may come from anyone. A reader MUST check the header CRC, each chunk's CRC, every length
against the bytes left, every table index, every section y and block entity y, the canonical
widths, and that each block entity's NBT is one well-formed compound. It MUST fail with an error
rather than crash. A writer MUST NOT write a file a reader would refuse. Readers SHOULD also enforce these limits, and MAY enforce lower ones:

| What | Limit |
| --- | --- |
| Table entries | 1,048,576 |
| Chunks | 1,048,576 |
| A chunk inflated | 16 MiB |
| One block entity's NBT | 2 MiB encoded, nested 512 deep |

## Registered user data keys

| Key | Where | Bytes |
| --- | --- | --- |
| `ember:metadata` | file | Ember map metadata as named-root NBT: `Markers`, `Spawn`, `SpawnYaw`, `Bounds` |

Register a key by adding its row here.

## Versions

`version` changes only for a change an older reader can't read. A new kind of data goes into a
user data key first.

## Not in version 1

- **Entities.** Store them under a user data key until the format has them.
- **Block and fluid ticks.**
- **Anything outside the chunk index,** such as structures or POIs.
