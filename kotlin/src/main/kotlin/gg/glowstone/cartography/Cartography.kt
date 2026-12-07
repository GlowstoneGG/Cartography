@file:JvmName("Cartography")

package gg.glowstone.cartography

import java.io.ByteArrayOutputStream
import java.util.zip.Deflater

/** Reads and checks a whole map. */
fun read(bytes: ByteArray): CartographyMap {
    val reader = Reader(bytes)
    return CartographyMap(
        dataVersion = reader.dataVersion,
        minSection = reader.minSection,
        maxSection = reader.maxSection,
        blockStates = reader.blockStates,
        biomes = reader.biomes,
        userData = reader.userData,
        chunks = reader.index.map(reader::readChunk),
    )
}

/** Writes a map. Fails, writing nothing, on anything a reader would refuse. */
fun write(map: CartographyMap, compression: Compression): ByteArray {
    val header = ByteWriter()
    writeHeader(header, map, compression)

    if (map.chunks.size > MAX_CHUNKS) fail("${map.chunks.size} chunks")
    header.u32(map.chunks.size.toLong())
    val stored = map.chunks.mapIndexed { i, chunk ->
        if (i > 0 && compareValuesBy(map.chunks[i - 1], chunk, { it.x }, { it.z }) >= 0) {
            fail("chunks are not sorted by (x, z) or repeat")
        }
        val raw = context("chunk ${chunk.x},${chunk.z}") { encodeChunk(map, chunk) }
        val bytes = if (compression == Compression.ZLIB) deflate(raw) else raw

        header.i32(chunk.x)
        header.i32(chunk.z)
        header.u32(bytes.size.toLong())
        header.u32(raw.size.toLong())
        header.u32(crc32(bytes))
        bytes
    }

    header.u32(crc32(header.toByteArray()))
    stored.forEach(header::bytes)
    return header.toByteArray()
}

private fun writeHeader(out: ByteWriter, map: CartographyMap, compression: Compression) {
    if (map.minSection !in Byte.MIN_VALUE..Byte.MAX_VALUE || map.maxSection !in Byte.MIN_VALUE..Byte.MAX_VALUE) {
        fail("sections must fit in a byte")
    }
    if (map.minSection > map.maxSection) fail("min_section is above max_section")

    out.bytes(MAGIC)
    out.u16(VERSION)
    out.i32(map.dataVersion)
    out.u8(compression.id)
    out.u8(map.minSection)
    out.u8(map.maxSection)

    for (table in listOf(map.blockStates, map.biomes)) {
        if (table.size > MAX_TABLE) fail("table of ${table.size} names")
        if (table.toSet().size != table.size) fail("table names repeat")
        out.u32(table.size.toLong())
        table.forEach(out::string)
    }
    out.userData(map.userData)
}

private fun encodeChunk(map: CartographyMap, chunk: Chunk): ByteArray {
    val out = ByteWriter()
    writeSections(out, map, chunk.sections)
    writeBlockEntities(out, map, chunk.blockEntities)
    writeHeightmaps(out, map, chunk.heightmaps)
    out.userData(chunk.userData)

    if (out.size() > MAX_CHUNK_BYTES) fail("chunk ${chunk.x},${chunk.z} is over 16 MiB")
    return out.toByteArray()
}

private fun writeSections(out: ByteWriter, map: CartographyMap, sections: List<Section>) {
    if (sections.size > 0xFFFF) fail("too many sections")
    out.u16(sections.size)
    sections.forEachIndexed { i, section ->
        val y = section.y
        if (y < map.minSection || y > map.maxSection || (i > 0 && sections[i - 1].y >= y)) {
            fail("section $y is out of range or order")
        }
        context("section $y blocks") { section.blocks.check(Kind.BLOCKS, map.blockStates.size) }
        context("section $y biomes") { section.biomes.check(Kind.BIOMES, map.biomes.size) }

        out.u8(y)
        writeContainer(out, section.blocks)
        writeContainer(out, section.biomes)
        writeLight(out, section.blockLight)
        writeLight(out, section.skyLight)
    }
}

private fun writeContainer(out: ByteWriter, container: Container) {
    out.u16(container.palette.size)
    container.palette.forEach(out::i32)
    if (container.palette.size > 1) {
        out.u8(container.bits)
        container.data.forEach(out::u64)
    }
}

private fun writeLight(out: ByteWriter, light: Light) {
    when (light) {
        Light.NotStored -> out.u8(0)
        Light.Zero -> out.u8(1)
        Light.Full -> out.u8(2)
        is Light.Array -> {
            if (light.nibbles.size != 2048) fail("light array of ${light.nibbles.size} bytes")
            out.u8(3)
            out.bytes(light.nibbles)
        }
    }
}

private fun writeBlockEntities(out: ByteWriter, map: CartographyMap, blockEntities: List<BlockEntity>) {
    if (blockEntities.size > 0xFFFF) fail("too many block entities")
    out.u16(blockEntities.size)
    val heights = map.minSection * 16..map.maxSection * 16 + 15
    for (entity in blockEntities) {
        if (entity.x !in 0..15 || entity.z !in 0..15) fail("block entity outside its chunk")
        if (entity.y !in heights) fail("block entity at y ${entity.y} outside the map")
        if (entity.nbt.size > MAX_NBT_BYTES) fail("block entity NBT over 2 MiB")
        checkCompound(entity.nbt)

        out.u8(entity.x shl 4 or entity.z)
        out.i32(entity.y)
        out.string(entity.id)
        out.u32(entity.nbt.size.toLong())
        out.bytes(entity.nbt)
    }
}

private fun writeHeightmaps(out: ByteWriter, map: CartographyMap, heightmaps: Map<String, Heightmap>) {
    if (heightmaps.size > 0xFF) fail("too many heightmaps")
    val bits = heightmapBits(map.minSection, map.maxSection)
    out.u8(heightmaps.size)
    for (name in heightmaps.keys.sortedWith(utf8Order)) {
        val heightmap = heightmaps.getValue(name)
        if (heightmap.bits != bits || heightmap.data.size != longsFor(256, bits)) fail("heightmap $name must be $bits bits")

        out.string(name)
        out.u8(heightmap.bits)
        heightmap.data.forEach(out::u64)
    }
}

private fun deflate(raw: ByteArray): ByteArray {
    val deflater = Deflater(Deflater.BEST_COMPRESSION)
    try {
        deflater.setInput(raw)
        deflater.finish()
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(8192)
        while (!deflater.finished()) out.write(buffer, 0, deflater.deflate(buffer))
        return out.toByteArray()
    } finally {
        deflater.end()
    }
}
