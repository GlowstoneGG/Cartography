# cartography (Kotlin)

Reads and writes Cartography (`.carto`) maps on the JVM. [`../SPEC.md`](../SPEC.md) defines the
format. The API matches the Rust crate in `../rust`, and the only dependency is the Kotlin
standard library.

```kotlin
import gg.glowstone.cartography.*

val map = read(File("lobby.carto").readBytes())
val bytes = write(map, Compression.ZLIB)

// One chunk at a time: the header is checked up front, chunks inflate on demand.
val reader = Reader(File("lobby.carto").readBytes())
val chunk = reader.chunk(0, 3) ?: error("no chunk there")
val blocks = chunk.sections.first().blocks.values(Kind.BLOCKS).map { reader.blockStates[it] }
```

Bad input throws `CartographyException`. `write` refuses anything a reader would refuse.

From Java the top-level functions are `Cartography.read` and `Cartography.write`.

## Build

```sh
./gradlew test
```

The tests run the conformance files in `../testdata`.

## Not built yet

Loaders for Minestom and Paper that turn a map into the server's own chunks.
