package gg.glowstone.cartography

import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.util.zip.CRC32

/** A forward-only big-endian reader over `bytes[position until end]`. */
internal class ByteReader(private val bytes: ByteArray, var position: Int = 0, private val end: Int = bytes.size) {
    val remaining: Int get() = end - position

    val isEmpty: Boolean get() = position == end

    /** Steps over [n] bytes and returns where they start. */
    fun skip(n: Long): Int {
        if (n < 0 || n > remaining) fail("truncated")
        val start = position
        position += n.toInt()
        return start
    }

    fun take(n: Long): ByteArray {
        val start = skip(n)
        return bytes.copyOfRange(start, position)
    }

    fun u8(): Int = bytes[skip(1)].toInt() and 0xFF

    fun i8(): Int = bytes[skip(1)].toInt()

    fun u16(): Int {
        val at = skip(2)
        return (byteAt(at) shl 8) or byteAt(at + 1)
    }

    fun i32(): Int {
        val at = skip(4)
        return (byteAt(at) shl 24) or (byteAt(at + 1) shl 16) or (byteAt(at + 2) shl 8) or byteAt(at + 3)
    }

    fun u32(): Long = i32().toLong() and 0xFFFF_FFFFL

    fun u64(): Long = (i32().toLong() shl 32) or u32()

    fun longs(count: Int): LongArray = LongArray(count) { u64() }

    fun string(): String = decodeUtf8(take(u16().toLong()))

    fun table(): List<String> {
        val n = u32()
        if (n > MAX_TABLE || n > remaining / 2) fail("table of $n names")

        val names = List(n.toInt()) { string() }
        if (names.toSet().size != names.size) fail("table names repeat")
        return names
    }

    fun userData(): UserData {
        val n = u16()
        val entries = LinkedHashMap<String, ByteArray>()
        var last: String? = null
        repeat(n) {
            val key = string()
            if (!isValidKey(key) || (last != null && last >= key)) fail("user data key \"$key\" is invalid or out of order")
            last = key
            entries[key] = take(u32())
        }
        return UserData(entries)
    }

    private fun byteAt(at: Int): Int = bytes[at].toInt() and 0xFF
}

internal class ByteWriter : ByteArrayOutputStream() {
    fun u8(value: Int) = write(value)

    fun u16(value: Int) {
        write(value ushr 8)
        write(value)
    }

    fun i32(value: Int) {
        u16(value ushr 16)
        u16(value)
    }

    fun u32(value: Long) = i32(value.toInt())

    fun u64(value: Long) {
        i32((value ushr 32).toInt())
        i32(value.toInt())
    }

    fun bytes(value: ByteArray) = write(value, 0, value.size)

    fun string(value: String) {
        val utf8 = encodeUtf8(value)
        if (utf8.size > 0xFFFF) fail("string longer than 65535 bytes")
        u16(utf8.size)
        bytes(utf8)
    }

    fun userData(data: UserData) {
        if (data.entries.size > 0xFFFF) fail("too many user data keys")
        u16(data.entries.size)
        for ((key, value) in data.entries) {
            if (!isValidKey(key)) fail("user data key \"$key\" is invalid")
            string(key)
            u32(value.size.toLong())
            bytes(value)
        }
    }
}

internal fun isValidKey(key: String): Boolean {
    val colon = key.indexOf(':')
    return colon >= 0 && isKeyPart(key.substring(0, colon)) && isKeyPart(key.substring(colon + 1))
}

private fun isKeyPart(part: String): Boolean =
    part.isNotEmpty() && part.all { it in 'a'..'z' || it in '0'..'9' || it == '_' || it == '.' || it == '-' }

internal fun decodeUtf8(bytes: ByteArray): String =
    try {
        Charsets.UTF_8
            .newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
            .decode(ByteBuffer.wrap(bytes))
            .toString()
    } catch (_: CharacterCodingException) {
        fail("string is not UTF-8")
    }

internal fun encodeUtf8(value: String): ByteArray =
    try {
        value.encodeToByteArray(0, value.length, throwOnInvalidSequence = true)
    } catch (_: CharacterCodingException) {
        fail("string has an unpaired surrogate")
    }

internal fun crc32(bytes: ByteArray, offset: Int = 0, length: Int = bytes.size): Long =
    CRC32().apply { update(bytes, offset, length) }.value
