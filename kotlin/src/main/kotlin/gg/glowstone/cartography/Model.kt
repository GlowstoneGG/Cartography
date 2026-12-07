package gg.glowstone.cartography

import java.util.Collections
import java.util.TreeMap

const val VERSION = 1
const val EXTENSION = "carto"

const val MAX_TABLE = 1 shl 20
const val MAX_CHUNKS = 1 shl 20
const val MAX_CHUNK_BYTES = 16 shl 20
const val MAX_NBT_BYTES = 2 shl 20

internal val MAGIC = "CARTOMAP".encodeToByteArray()

class CartographyException(message: String, cause: Throwable? = null) : Exception(message, cause)

internal fun fail(message: String): Nothing = throw CartographyException(message)

internal inline fun <T> context(what: String, block: () -> T): T =
    try {
        block()
    } catch (e: CartographyException) {
        throw CartographyException("$what: ${e.message}", e)
    }

enum class Compression(val id: Int) {
    NONE(0),
    ZLIB(1),
    ;

    companion object {
        fun of(id: Int): Compression = entries.firstOrNull { it.id == id } ?: fail("unknown compression $id")
    }
}

/** Names compared as their UTF-8 bytes, the order the format sorts heightmaps and user data keys by. */
val utf8Order: Comparator<String> =
    Comparator { a, b -> java.util.Arrays.compareUnsigned(a.encodeToByteArray(), b.encodeToByteArray()) }

/** Namespaced opaque bytes, by key, in key order. */
class UserData(entries: Map<String, ByteArray> = emptyMap()) {
    val entries: Map<String, ByteArray> = Collections.unmodifiableSortedMap(TreeMap<String, ByteArray>(utf8Order).apply { putAll(entries) })

    operator fun get(key: String): ByteArray? = entries[key]

    override fun equals(other: Any?): Boolean =
        other is UserData &&
            entries.keys == other.entries.keys &&
            entries.all { (key, bytes) -> bytes.contentEquals(other.entries.getValue(key)) }

    override fun hashCode(): Int = entries.entries.sumOf { (key, bytes) -> key.hashCode() xor bytes.contentHashCode() }

    override fun toString(): String = entries.mapValues { it.value.size }.toString()
}

data class CartographyMap(
    val dataVersion: Int,
    val minSection: Int,
    val maxSection: Int,
    val blockStates: List<String>,
    val biomes: List<String>,
    val userData: UserData = UserData(),
    /** Sorted by (x, z). */
    val chunks: List<Chunk>,
)

data class Chunk(
    val x: Int,
    val z: Int,
    /** Ascending y. A missing section is air over plains. */
    val sections: List<Section>,
    val blockEntities: List<BlockEntity> = emptyList(),
    val heightmaps: Map<String, Heightmap> = emptyMap(),
    val userData: UserData = UserData(),
)

data class Section(
    val y: Int,
    /** Values index [CartographyMap.blockStates]. */
    val blocks: Container,
    /** Values index [CartographyMap.biomes]. */
    val biomes: Container,
    val blockLight: Light = Light.NotStored,
    val skyLight: Light = Light.NotStored,
)

sealed interface Light {
    data object NotStored : Light

    data object Zero : Light

    data object Full : Light

    /** One nibble per block, the even index in the low nibble (vanilla's `DataLayer`). */
    class Array(val nibbles: ByteArray) : Light {
        override fun equals(other: Any?): Boolean = other is Array && nibbles.contentEquals(other.nibbles)

        override fun hashCode(): Int = nibbles.contentHashCode()

        override fun toString(): String = "Light.Array(${nibbles.size} bytes)"
    }
}

class BlockEntity(
    /** Within the chunk, 0 to 15. */
    val x: Int,
    val y: Int,
    val z: Int,
    /** Empty when it is the block's own type. */
    val id: String,
    /** Network-form NBT: tag type 10 and an unnamed compound payload. */
    val nbt: ByteArray,
) {
    override fun equals(other: Any?): Boolean =
        other is BlockEntity && x == other.x && y == other.y && z == other.z && id == other.id && nbt.contentEquals(other.nbt)

    override fun hashCode(): Int = listOf(x, y, z, id, nbt.contentHashCode()).hashCode()

    override fun toString(): String = "BlockEntity(x=$x, y=$y, z=$z, id=$id, nbt=${nbt.size} bytes)"
}

class Heightmap(val bits: Int, val data: LongArray) {
    override fun equals(other: Any?): Boolean = other is Heightmap && bits == other.bits && data.contentEquals(other.data)

    override fun hashCode(): Int = 31 * bits + data.contentHashCode()

    override fun toString(): String = "Heightmap(bits=$bits, ${data.size} longs)"
}

/** What a container holds: its entry count and the narrowest width it may use. */
enum class Kind(val entryCount: Int, private val minBits: Int) {
    BLOCKS(4096, 4),
    BIOMES(64, 1),
    ;

    /** The width the spec requires for a palette of [n] entries; 0 when there is one. */
    fun bits(n: Int): Int = if (n <= 1) 0 else maxOf(ceilLog2(n), minBits)
}

internal fun ceilLog2(n: Int): Int = 32 - Integer.numberOfLeadingZeros(n - 1)

internal fun longsFor(entries: Int, bits: Int): Int = if (bits == 0) 0 else (entries + 64 / bits - 1) / (64 / bits)

/** The heightmap width for a map of these sections: `ceil(log2(height + 1))`. */
fun heightmapBits(minSection: Int, maxSection: Int): Int = ceilLog2((maxSection - minSection + 1) * 16 + 1)

/** One chunk's place in the file. */
data class IndexEntry(
    val x: Int,
    val z: Int,
    val offset: Int,
    val storedLength: Int,
    val rawLength: Int,
    /** CRC-32 of the stored bytes, as an unsigned value. */
    val crc: Long,
)
