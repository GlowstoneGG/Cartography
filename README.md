# Cartography

Cartography is a file format for Minecraft maps that are built once and loaded over and over:
lobbies, arenas, race tracks, minigame maps. A map is a single `.carto` file. This repository holds
the [spec](SPEC.md), a Rust crate, a Kotlin library for the JVM, and the
[conformance files](testdata/README.md) both libraries are tested against.

## Why another format

Anvil, vanilla's format, stores every chunk as NBT, and every section repeats its block names as
strings. That's fine for a survival world the server saves as it goes. For a map that ships with
a game, it means parsing far more than the blocks need. One 1 MB map we converted inflates to
11 MB of NBT, with the string `minecraft:` in it 40,813 times.

[Polar](https://github.com/hollow-cube/polar) fixed much of this for Minestom. Cartography makes
some different choices:

- Each chunk is compressed on its own and listed in an index, so a server can read one chunk
  without inflating the rest of the map. Polar compresses the whole world as one stream.
- Block and biome names are stored once per map. Sections refer to them by number.
- Sections use vanilla's bit packing (`SimpleBitStorage`). Up to 256 states per section, a
  JVM server can copy the longs straight into its own palette.
- Compression is zlib or none. Every language can read it without a native library; zstd would
  have needed one.
- The header records the Minecraft data version the names belong to, so an old map can be
  upgraded rather than misread.
- Light and heightmaps are optional. Namespaced user data carries anything else, like spawn points
  or markers for a game.

Moving 22 game maps from Ember's map format to Cartography cut their total size from 2.83 MB to
2.34 MB and their load time in Cinder, our Rust server, from 395 ms to 244 ms.

## The file at a glance

```text
header   magic, version, data version, compression, section range
         block state names, biome names, user data
         chunk index: x, z, lengths and a CRC for every chunk
         header CRC
chunks   one compressed chunk after another, in index order
```

A chunk holds its sections, block entities, heightmaps and user data. [SPEC.md](SPEC.md) has every
field.

## Rust

```toml
[dependencies]
cartography = { git = "https://github.com/GlowstoneGG/Cartography" }
```

```rust
let bytes = std::fs::read("lobby.carto")?;

// The whole map, checked.
let map = cartography::read(&bytes)?;

// Or one chunk: the header is checked up front, chunks inflate when asked for.
let reader = cartography::Reader::new(&bytes)?;
if let Some(chunk) = reader.chunk(0, 3) {
    let section = &chunk?.sections[0];
    let names: Vec<&str> = section
        .blocks
        .values(cartography::Kind::Blocks)
        .into_iter()
        .map(|i| reader.block_states[i as usize].as_str())
        .collect();
}

let again = cartography::write(&map, cartography::Compression::Zlib)?;
```

The crate depends on `flate2` and `crc32fast` and nothing else.

## Kotlin

```kotlin
import gg.glowstone.cartography.*

val map = read(File("lobby.carto").readBytes())

val reader = Reader(File("lobby.carto").readBytes())
val chunk = reader.chunk(0, 3) ?: error("no chunk there")

val bytes = write(map, Compression.ZLIB)
```

From Java, call `Cartography.read` and `Cartography.write`. The library needs only the Kotlin
standard library. See [kotlin/README.md](kotlin/README.md).

## Untrusted files

Players upload maps, so both libraries treat every file as hostile. They check both checksums,
every length and index, the bit widths and the NBT in block entities, and they fail with an
error (`cartography::Error`, `CartographyException`) instead of crashing. The conformance files
include eleven broken maps that every implementation has to refuse.

## Status

Version 1 of the format. Both libraries pass the conformance files. Nothing is published to
crates.io or Maven yet, and there are no loaders for Minestom or Paper, or converters from Anvil
or Polar, yet.

```sh
(cd rust && cargo test)
(cd kotlin && ./gradlew test)
```

## License

MIT. See [LICENSE](LICENSE).
