package gg.glowstone.cartography

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.io.File
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.test.fail

private val testdata = File(System.getProperty("cartography.testdata") ?: "../testdata")

private fun valid(name: String): ByteArray = File(testdata, "valid/$name.carto").readBytes()

private fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it) }

private fun json(values: IntArray) = JsonArray(values.map(::JsonPrimitive))

private fun light(light: Light): JsonElement =
    JsonPrimitive(
        when (light) {
            Light.NotStored -> "none"
            Light.Zero -> "zero"
            Light.Full -> "full"
            is Light.Array -> hex(light.nibbles)
        },
    )

private fun userData(data: UserData) = JsonObject(data.entries.mapValues { JsonPrimitive(hex(it.value)) })

private fun heightmapValues(heightmap: Heightmap): IntArray {
    val container = Container(IntArray(1 shl heightmap.bits) { it }, heightmap.bits, heightmap.data)
    val values = ArrayList<Int>()
    container.forEachIndex(256) { values += it }
    return values.toIntArray()
}

private fun describe(section: Section) =
    JsonObject(
        mapOf(
            "y" to JsonPrimitive(section.y),
            "blocks" to json(section.blocks.values(Kind.BLOCKS)),
            "biomes" to json(section.biomes.values(Kind.BIOMES)),
            "block_light" to light(section.blockLight),
            "sky_light" to light(section.skyLight),
        ),
    )

private fun describe(entity: BlockEntity) =
    JsonObject(
        mapOf(
            "x" to JsonPrimitive(entity.x),
            "y" to JsonPrimitive(entity.y),
            "z" to JsonPrimitive(entity.z),
            "id" to JsonPrimitive(entity.id),
            "nbt" to JsonPrimitive(hex(entity.nbt)),
        ),
    )

private fun describe(chunk: Chunk) =
    JsonObject(
        mapOf(
            "x" to JsonPrimitive(chunk.x),
            "z" to JsonPrimitive(chunk.z),
            "sections" to JsonArray(chunk.sections.map { describe(it) }),
            "block_entities" to JsonArray(chunk.blockEntities.map { describe(it) }),
            "heightmaps" to JsonObject(chunk.heightmaps.mapValues { json(heightmapValues(it.value)) }),
            "user_data" to userData(chunk.userData),
        ),
    )

/** The JSON form `describe()` in `rust/tests/vectors.rs` builds. */
private fun describe(map: CartographyMap) =
    JsonObject(
        mapOf(
            "data_version" to JsonPrimitive(map.dataVersion),
            "min_section" to JsonPrimitive(map.minSection),
            "max_section" to JsonPrimitive(map.maxSection),
            "block_states" to JsonArray(map.blockStates.map(::JsonPrimitive)),
            "biomes" to JsonArray(map.biomes.map(::JsonPrimitive)),
            "user_data" to userData(map.userData),
            "chunks" to JsonArray(map.chunks.map { describe(it) }),
        ),
    )

class VectorsTest {
    @Test
    fun validFilesDecodeToTheirJson() {
        val names = File(testdata, "valid").listFiles { f -> f.extension == EXTENSION }!!.map { it.nameWithoutExtension }
        assertEquals(setOf("minimal", "mixed", "mixed-uncompressed"), names.toSet())

        for (name in names) {
            val expected = Json.parseToJsonElement(File(testdata, "valid/$name.json").readText())
            assertEquals(expected, describe(read(valid(name))), name)
        }
    }

    @Test
    fun uncompressedFilesWriteBackByteForByte() {
        for (name in listOf("minimal", "mixed-uncompressed")) {
            val bytes = valid(name)
            assertContentEquals(bytes, write(read(bytes), Compression.NONE), name)
        }
    }

    @Test
    fun zlibFileRoundTripsThroughZlib() {
        val map = read(valid("mixed"))
        val again = write(map, Compression.ZLIB)

        assertEquals(Compression.ZLIB, Reader(again).compression)
        assertEquals(map, read(again))
        assertEquals(read(valid("mixed-uncompressed")), map)
    }

    @Test
    fun invalidFilesAreRefused() {
        val files = File(testdata, "invalid").listFiles { f -> f.extension == EXTENSION }!!
        assertEquals(11, files.size)

        for (file in files) {
            assertFailsWith<CartographyException>(file.name) { read(file.readBytes()) }
        }
    }

    @Test
    fun oneChunkReadsWithoutTheOthers() {
        val bytes = valid("mixed")
        val expected = read(bytes).chunks[1]

        val withFirstWiped = bytes.copyOf()
        val first = Reader(bytes).index[0]
        withFirstWiped.fill(0, first.offset, first.offset + first.storedLength)
        val reader = Reader(withFirstWiped)
        assertEquals(expected, reader.chunk(0, 3))
        assertNull(reader.chunk(5, 5))

        val damaged = bytes.copyOf()
        damaged[first.offset + 5] = (damaged[first.offset + 5].toInt() xor 0xff).toByte()
        val damagedReader = Reader(damaged)
        assertFailsWith<CartographyException> { damagedReader.chunk(-1, 0) }
        assertEquals(expected, damagedReader.chunk(0, 3))
    }

    @Test
    fun truncationAndCorruptionOnlyRaiseCartographyException() {
        for (name in listOf("minimal", "mixed", "mixed-uncompressed")) {
            val bytes = valid(name)
            for (length in bytes.indices) refusesOrReads(bytes.copyOf(length), "$name cut to $length")
            for (at in bytes.indices) refusesOrReads(flipped(bytes, at), "$name flipped at $at")
        }
    }

    @Test
    fun corruptedChunkPayloadsWithFixedChecksumsOnlyRaiseCartographyException() {
        val bytes = valid("mixed-uncompressed")
        val index = Reader(bytes).index
        for ((i, entry) in index.withIndex()) {
            for (at in entry.offset until entry.offset + entry.storedLength) {
                for (mask in listOf(0x01, 0x80, 0xff)) {
                    val patched = withChecksumsFixed(flipped(bytes, at, mask), index, i)
                    refusesOrReads(patched, "chunk $i byte $at mask $mask")
                }
            }
        }
    }

    private fun flipped(bytes: ByteArray, at: Int, mask: Int = 0xff): ByteArray =
        bytes.copyOf().also { it[at] = (it[at].toInt() xor mask).toByte() }

    private fun withChecksumsFixed(bytes: ByteArray, index: List<IndexEntry>, changed: Int): ByteArray {
        val headerEnd = index[0].offset - 4
        val entryAt = headerEnd - 20 * (index.size - changed)
        val entry = index[changed]
        putU32(bytes, entryAt + 16, crc32(bytes, entry.offset, entry.storedLength))
        putU32(bytes, headerEnd, crc32(bytes, 0, headerEnd))
        return bytes
    }

    private fun putU32(bytes: ByteArray, at: Int, value: Long) {
        for (i in 0 until 4) bytes[at + i] = (value ushr (24 - 8 * i)).toByte()
    }

    private fun refusesOrReads(bytes: ByteArray, what: String) {
        try {
            val map = read(bytes)
            assertNotNull(write(map, Compression.NONE))
        } catch (_: CartographyException) {
        } catch (e: Exception) {
            fail("$what threw ${e::class.simpleName}: ${e.message}", e)
        }
    }

    @Test
    fun readerKeepsTheHeader() {
        val reader = Reader(valid("mixed"))
        assertEquals(5023, reader.dataVersion)
        assertEquals(-4, reader.minSection)
        assertEquals(19, reader.maxSection)
        assertEquals(listOf(-1 to 0, 0 to 3), reader.index.map { it.x to it.z })
        assertTrue(reader.userData.entries.keys.containsAll(listOf("example.vectors:about", "example:empty")))
    }
}
