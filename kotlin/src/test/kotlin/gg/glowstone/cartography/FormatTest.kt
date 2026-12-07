package gg.glowstone.cartography

import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith

class FormatTest {
    @Test
    fun widthsFollowTheSpec() {
        assertEquals(0, Kind.BLOCKS.bits(1))
        assertEquals(4, Kind.BLOCKS.bits(2))
        assertEquals(4, Kind.BLOCKS.bits(16))
        assertEquals(5, Kind.BLOCKS.bits(17))
        assertEquals(8, Kind.BLOCKS.bits(256))
        assertEquals(9, Kind.BLOCKS.bits(257))
        assertEquals(12, Kind.BLOCKS.bits(4096))
        assertEquals(0, Kind.BIOMES.bits(1))
        assertEquals(1, Kind.BIOMES.bits(2))
        assertEquals(3, Kind.BIOMES.bits(8))
        assertEquals(4, Kind.BIOMES.bits(9))
        assertEquals(6, Kind.BIOMES.bits(64))
        assertEquals(9, heightmapBits(-4, 19))
    }

    @Test
    fun packingRoundTripsThroughEveryWidth() {
        for (n in listOf(1, 2, 16, 17, 256, 257, 4096)) {
            val values = IntArray(4096) { it % n * 3 }
            val container = Container.fromValues(Kind.BLOCKS, values)

            assertEquals(Kind.BLOCKS.bits(n), container.bits, "$n")
            assertContentEquals(values, container.values(Kind.BLOCKS), "$n")
            container.check(Kind.BLOCKS, 3 * n)
        }
    }

    @Test
    fun biomePackingRoundTrips() {
        for (n in listOf(1, 2, 3, 8, 9, 64)) {
            val values = IntArray(64) { it % n }
            assertContentEquals(values, Container.fromValues(Kind.BIOMES, values).values(Kind.BIOMES), "$n")
        }
    }

    @Test
    fun fromValuesRefusesTheWrongCount() {
        assertFailsWith<CartographyException> { Container.fromValues(Kind.BIOMES, IntArray(63)) }
    }

    @Test
    fun containersCompareByContent() {
        val values = IntArray(4096) { it % 5 }
        assertEquals(Container.fromValues(Kind.BLOCKS, values), Container.fromValues(Kind.BLOCKS, values.copyOf()))
    }

    @Test
    fun compoundsPassAndGarbageFails() {
        val good = byteArrayOf(10, 1, 0, 1, 'a'.code.toByte(), 1, 0)
        checkCompound(good)

        val bad =
            listOf(
                good.copyOf(6),
                byteArrayOf(10, 0, 0),
                byteArrayOf(8, 0, 0),
                byteArrayOf(10, 13, 0),
                byteArrayOf(10, 9, 0, 0, 0, 0, 0, 0, 1, 0),
                byteArrayOf(10, 7, 0, 0, -1, -1, -1, -1, 0),
                ByteArray(1 + 3 * 600) { if (it == 0 || it % 3 == 1) 10 else 0 },
            )
        for (bytes in bad) assertFailsWith<CartographyException> { checkCompound(bytes) }
    }

    private fun map(chunks: List<Chunk>) =
        CartographyMap(
            dataVersion = 5023,
            minSection = -4,
            maxSection = 19,
            blockStates = listOf("minecraft:air", "minecraft:chest[facing=north,type=single,waterlogged=false]"),
            biomes = listOf("minecraft:plains"),
            chunks = chunks,
        )

    private fun section(y: Int) = Section(y, Container.single(1), Container.single(0))

    private val chest = byteArrayOf(10, 0)

    @Test
    fun writtenMapsReadBack() {
        val chunk =
            Chunk(
                x = 2,
                z = -7,
                sections = listOf(section(-4), section(19)),
                blockEntities = listOf(BlockEntity(3, -64, 15, "", chest)),
                heightmaps = mapOf("WORLD_SURFACE" to Heightmap(9, LongArray(longsFor(256, 9))), "MOTION_BLOCKING" to Heightmap(9, LongArray(37))),
                userData = UserData(mapOf("ex:b" to byteArrayOf(1), "ex:a" to byteArrayOf())),
            )
        val original = map(listOf(chunk))

        for (compression in Compression.entries) {
            assertEquals(original, read(write(original, compression)), "$compression")
        }
    }

    @Test
    fun writerRefusesWhatAReaderWould() {
        val refused =
            listOf(
                map(listOf(Chunk(0, 0, listOf(section(20))))),
                map(listOf(Chunk(0, 0, listOf(section(1), section(1))))),
                map(listOf(Chunk(1, 0, emptyList()), Chunk(0, 0, emptyList()))),
                map(listOf(Chunk(0, 0, emptyList(), listOf(BlockEntity(0, 320, 0, "", chest))))),
                map(listOf(Chunk(0, 0, emptyList(), listOf(BlockEntity(16, 0, 0, "", chest))))),
                map(listOf(Chunk(0, 0, emptyList(), listOf(BlockEntity(0, 0, 0, "", byteArrayOf(8, 0)))))),
                map(listOf(Chunk(0, 0, emptyList(), heightmaps = mapOf("H" to Heightmap(8, LongArray(32)))))),
                map(listOf(Chunk(0, 0, listOf(Section(0, Container.single(2), Container.single(0)))))),
                map(listOf(Chunk(0, 0, listOf(Section(0, Container.single(0), Container.single(0), Light.Array(ByteArray(10))))))),
                map(emptyList()).copy(userData = UserData(mapOf("NoNamespace" to byteArrayOf()))),
                map(emptyList()).copy(blockStates = listOf("minecraft:air", "minecraft:air")),
                map(emptyList()).copy(minSection = 5, maxSection = 4),
                map(emptyList()).copy(biomes = listOf("bad\uD800")),
            )
        for ((i, map) in refused.withIndex()) {
            assertFailsWith<CartographyException>("case $i") { write(map, Compression.NONE) }
        }
    }
}
