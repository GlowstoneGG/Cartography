package gg.glowstone.cartography

/** A paletted container in vanilla's packing (`SimpleBitStorage`). */
class Container(val palette: IntArray, val bits: Int, val data: LongArray) {
    /** Calls [action] with each entry's palette index, in index order. */
    inline fun forEachIndex(entries: Int, action: (Int) -> Unit) {
        if (bits == 0) {
            repeat(entries) { action(0) }
            return
        }

        val perLong = 64 / bits
        val mask = (1L shl bits) - 1
        var left = entries
        for (packed in data) {
            var word = packed
            repeat(minOf(perLong, left)) {
                action((word and mask).toInt())
                word = word ushr bits
            }
            left = maxOf(0, left - perLong)
        }
    }

    /** Each entry's value (a table index), in index order. */
    fun values(kind: Kind): IntArray {
        val out = IntArray(kind.entryCount)
        var at = 0
        forEachIndex(kind.entryCount) { out[at++] = palette[it] }
        return out
    }

    internal fun check(kind: Kind, table: Int) {
        val n = palette.size
        if (n == 0 || n > kind.entryCount) fail("palette of $n entries")
        if (palette.any { it < 0 || it >= table }) fail("palette entry outside its table")
        if (palette.distinct().size != n) fail("palette entries repeat")
        if (bits != kind.bits(n)) fail("$bits bits for a palette of $n")
        if (data.size != longsFor(kind.entryCount, bits)) fail("wrong data length")

        if (bits > 0 && n < 1 shl bits) {
            var inside = true
            forEachIndex(kind.entryCount) { inside = inside && it < n }
            if (!inside) fail("data index outside the palette")
        }
    }

    override fun equals(other: Any?): Boolean =
        other is Container && bits == other.bits && palette.contentEquals(other.palette) && data.contentEquals(other.data)

    override fun hashCode(): Int = (palette.contentHashCode() * 31 + bits) * 31 + data.contentHashCode()

    override fun toString(): String = "Container(palette=${palette.size} entries, bits=$bits)"

    companion object {
        fun single(value: Int): Container = Container(intArrayOf(value), 0, LongArray(0))

        /** Packs [values] (one per entry, in index order) with the palette in first-seen order. */
        fun fromValues(kind: Kind, values: IntArray): Container {
            if (values.size != kind.entryCount) fail("expected ${kind.entryCount} values, got ${values.size}")

            val slots = HashMap<Int, Int>()
            val palette = ArrayList<Int>()
            val indexes = IntArray(values.size) { i ->
                slots.getOrPut(values[i]) {
                    palette.add(values[i])
                    palette.size - 1
                }
            }

            val bits = kind.bits(palette.size)
            return Container(palette.toIntArray(), bits, pack(indexes, bits))
        }
    }
}

internal fun pack(indexes: IntArray, bits: Int): LongArray {
    val data = LongArray(longsFor(indexes.size, bits))
    if (bits == 0) return data

    val perLong = 64 / bits
    indexes.forEachIndexed { i, index ->
        data[i / perLong] = data[i / perLong] or (index.toLong() shl (i % perLong * bits))
    }
    return data
}
