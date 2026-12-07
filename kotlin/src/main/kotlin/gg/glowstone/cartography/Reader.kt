package gg.glowstone.cartography

import java.util.TreeMap
import java.util.zip.DataFormatException
import java.util.zip.Inflater

/** A file whose header is read and checked. Chunks are read on demand. */
class Reader(private val bytes: ByteArray) {
    val dataVersion: Int
    val compression: Compression
    val minSection: Int
    val maxSection: Int
    val blockStates: List<String>
    val biomes: List<String>
    val userData: UserData
    val index: List<IndexEntry>

    init {
        val input = ByteReader(bytes)
        if (!input.take(8).contentEquals(MAGIC)) fail("not a Cartography map")
        val version = input.u16()
        if (version != VERSION) fail("unsupported Cartography version $version")

        dataVersion = input.i32()
        compression = Compression.of(input.u8())
        minSection = input.i8()
        maxSection = input.i8()
        if (minSection > maxSection) fail("min_section is above max_section")

        blockStates = context("block states") { input.table() }
        biomes = context("biomes") { input.table() }
        userData = input.userData()

        val rawIndex = readRawIndex(input)
        val headerEnd = input.position
        if (crc32(bytes, 0, headerEnd) != input.u32()) fail("header checksum mismatch")

        index = layOut(rawIndex, headerEnd + 4)
    }

    /** The chunk at ([x], [z]), or null if the map has none there. */
    fun chunk(x: Int, z: Int): Chunk? {
        val at = index.binarySearch { compareXz(it.x, it.z, x, z) }
        return if (at < 0) null else readChunk(index[at])
    }

    fun readChunk(entry: IndexEntry): Chunk =
        context("chunk ${entry.x},${entry.z}") { parseChunk(entry.x, entry.z, inflate(entry)) }

    private class RawEntry(val x: Int, val z: Int, val storedLength: Long, val rawLength: Long, val crc: Long)

    private fun readRawIndex(input: ByteReader): List<RawEntry> {
        val count = input.u32()
        if (count > MAX_CHUNKS || count > input.remaining / 20) fail("$count chunks")
        return List(count.toInt()) { RawEntry(input.i32(), input.i32(), input.u32(), input.u32(), input.u32()) }
    }

    private fun layOut(rawIndex: List<RawEntry>, chunksStart: Int): List<IndexEntry> {
        var offset = chunksStart.toLong()
        val laid = ArrayList<IndexEntry>(rawIndex.size)
        for (raw in rawIndex) {
            val previous = laid.lastOrNull()
            if (previous != null && compareXz(previous.x, previous.z, raw.x, raw.z) >= 0) fail("chunk index is not sorted")
            if (raw.rawLength > MAX_CHUNK_BYTES) fail("chunk ${raw.x},${raw.z} inflates to ${raw.rawLength} bytes")
            if (compression == Compression.NONE && raw.rawLength != raw.storedLength) {
                fail("chunk ${raw.x},${raw.z}: stored and raw lengths differ")
            }
            if (offset + raw.storedLength > bytes.size) fail("chunk lengths don't match the file size")

            laid += IndexEntry(raw.x, raw.z, offset.toInt(), raw.storedLength.toInt(), raw.rawLength.toInt(), raw.crc)
            offset += raw.storedLength
        }

        if (offset != bytes.size.toLong()) fail("chunk lengths don't match the file size")
        return laid
    }

    private fun inflate(entry: IndexEntry): ByteReader {
        if (entry.offset < 0 || entry.storedLength < 0 || entry.offset.toLong() + entry.storedLength > bytes.size) {
            fail("index entry outside the file")
        }
        if (crc32(bytes, entry.offset, entry.storedLength) != entry.crc) fail("checksum mismatch")

        return when (compression) {
            Compression.NONE -> ByteReader(bytes, entry.offset, entry.offset + entry.storedLength)
            Compression.ZLIB -> ByteReader(inflateZlib(entry))
        }
    }

    private fun inflateZlib(entry: IndexEntry): ByteArray {
        val inflater = Inflater()
        try {
            inflater.setInput(bytes, entry.offset, entry.storedLength)
            val out = ByteArray(entry.rawLength + 1)
            var filled = 0
            while (filled < out.size && !inflater.finished()) {
                val got = inflater.inflate(out, filled, out.size - filled)
                if (got == 0 && (inflater.needsInput() || inflater.needsDictionary())) break
                filled += got
            }

            if (!inflater.finished()) fail("inflate: stream is truncated or too long")
            if (filled != entry.rawLength) fail("inflated length differs from the index")
            return out.copyOf(filled)
        } catch (e: DataFormatException) {
            throw CartographyException("inflate: ${e.message}", e)
        } finally {
            inflater.end()
        }
    }

    private fun parseChunk(x: Int, z: Int, input: ByteReader): Chunk {
        val sections = readSections(input)
        val blockEntities = readBlockEntities(input)
        val heightmaps = readHeightmaps(input)
        val userData = input.userData()
        if (!input.isEmpty) fail("trailing chunk data")

        return Chunk(x, z, sections, blockEntities, heightmaps, userData)
    }

    private fun readSections(input: ByteReader): List<Section> {
        val sections = ArrayList<Section>()
        repeat(input.u16()) {
            val y = input.i8()
            if (y < minSection || y > maxSection) fail("section $y outside $minSection..=$maxSection")
            if (sections.isNotEmpty() && sections.last().y >= y) fail("sections are not in ascending y")

            val blocks = context("section $y blocks") { input.container(Kind.BLOCKS, blockStates.size) }
            val biomes = context("section $y biomes") { input.container(Kind.BIOMES, this.biomes.size) }
            sections += Section(y, blocks, biomes, input.light(), input.light())
        }
        return sections
    }

    private fun readBlockEntities(input: ByteReader): List<BlockEntity> {
        val lowest = minSection * 16
        val highest = maxSection * 16 + 15
        return List(input.u16()) {
            val xz = input.u8()
            val y = input.i32()
            if (y !in lowest..highest) fail("block entity at y $y outside the map")

            val id = input.string()
            val length = input.u32()
            if (length > MAX_NBT_BYTES) fail("block entity NBT over 2 MiB")
            val nbt = input.take(length)
            checkCompound(nbt)

            BlockEntity(xz shr 4, y, xz and 15, id, nbt)
        }
    }

    private fun readHeightmaps(input: ByteReader): Map<String, Heightmap> {
        val bits = heightmapBits(minSection, maxSection)
        val heightmaps = TreeMap<String, Heightmap>(utf8Order)
        repeat(input.u8()) {
            val name = input.string()
            if (heightmaps.isNotEmpty() && utf8Order.compare(heightmaps.lastKey(), name) >= 0) {
                fail("heightmaps are not in ascending name order")
            }
            if (input.u8() != bits) fail("heightmap $name must be $bits bits")
            heightmaps[name] = Heightmap(bits, input.longs(longsFor(256, bits)))
        }
        return heightmaps
    }
}

private fun ByteReader.container(kind: Kind, table: Int): Container {
    val n = u16()
    val palette = IntArray(n) { i32() }
    var bits = 0
    var data = LongArray(0)
    if (n > 1) {
        bits = u8()
        if (bits != kind.bits(n)) fail("$bits bits for a palette of $n")
        data = longs(longsFor(kind.entryCount, bits))
    }
    return Container(palette, bits, data).also { it.check(kind, table) }
}

private fun ByteReader.light(): Light =
    when (val kind = u8()) {
        0 -> Light.NotStored
        1 -> Light.Zero
        2 -> Light.Full
        3 -> Light.Array(take(2048))
        else -> fail("light kind $kind")
    }

private fun compareXz(x1: Int, z1: Int, x2: Int, z2: Int): Int = if (x1 != x2) x1.compareTo(x2) else z1.compareTo(z2)
