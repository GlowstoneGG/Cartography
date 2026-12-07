package gg.glowstone.cartography

private const val MAX_DEPTH = 512

/** Checks that [bytes] are exactly one unnamed network-form compound, without building it. */
internal fun checkCompound(bytes: ByteArray) {
    val input = ByteReader(bytes)
    context("block entity NBT") {
        if (input.u8() != 10) fail("not a compound")
        payload(input, 10, 0)
        if (!input.isEmpty) fail("trailing bytes")
    }
}

private fun payload(input: ByteReader, tag: Int, depth: Int) {
    if (depth > MAX_DEPTH) fail("nested too deep")

    when (tag) {
        1 -> input.skip(1)
        2 -> input.skip(2)
        3, 5 -> input.skip(4)
        4, 6 -> input.skip(8)
        7 -> array(input, 1)
        8 -> input.skip(input.u16().toLong())
        9 -> list(input, depth)
        10 -> compound(input, depth)
        11 -> array(input, 4)
        12 -> array(input, 8)
        else -> fail("unknown tag $tag")
    }
}

private fun length(input: ByteReader): Long {
    val n = input.i32()
    if (n < 0) fail("negative length")
    return n.toLong()
}

private fun array(input: ByteReader, width: Int) {
    input.skip(length(input) * width)
}

private fun list(input: ByteReader, depth: Int) {
    val item = input.u8()
    val n = length(input)
    if (item == 0 && n > 0) fail("list of End")
    for (i in 0 until n) payload(input, item, depth + 1)
}

private fun compound(input: ByteReader, depth: Int) {
    while (true) {
        val tag = input.u8()
        if (tag == 0) return
        input.skip(input.u16().toLong())
        payload(input, tag, depth + 1)
    }
}
