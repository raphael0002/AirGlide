package app.airmouse

/**
 * What the user typed when the pairing QR code cannot be scanned. All of it is public or one-time:
 * the token stops working when the computer's pairing window closes. [host] may carry its own
 * port ("192.168.1.24:50800"); otherwise [port] is used.
 */
data class ConnectionDetails(val host: String, val port: String, val key: String, val token: String = "") {
    /** True when every field has the right shape; the Rust core does the authoritative check. */
    val isComplete: Boolean
        get() = address() != null && key.trim().isHexOf(KEY_HEX_LENGTH) &&
            (token.isBlank() || token.trim().isHexOf(TOKEN_HEX_LENGTH))

    /** Host and port to connect to, or null when either is malformed. */
    fun address(): Pair<String, Int>? {
        // A blank port means the default; a typed one must be valid.
        val fallback = if (port.isBlank()) DEFAULT_PORT else parsePort(port)?.toInt() ?: return null
        return parseAddress(host, fallback)
    }
}

/** Parses a UDP port in 1..65535, or returns null. */
fun parsePort(text: String): UShort? = text.trim().toIntOrNull()?.takeIf { it in 1..65_535 }?.toUShort()

/**
 * Splits "192.168.1.24", "192.168.1.24:50800", "fe80::1" or "[fe80::1]:50800" into host and port
 * ([defaultPort] when none is given). Null for anything else. Whether the host is a LAN address is
 * checked later by the core, which never resolves names.
 */
fun parseAddress(text: String, defaultPort: Int): Pair<String, Int>? {
    val t = text.trim()
    if (t.isEmpty() || t.any { it.isWhitespace() }) return null
    val (host, portText) =
        when {
            t.startsWith("[") -> {
                val end = t.indexOf(']').takeIf { it > 1 } ?: return null
                val rest = t.substring(end + 1)
                if (rest.isNotEmpty() && !rest.startsWith(":")) return null
                t.substring(1, end) to rest.removePrefix(":").ifEmpty { null }
            }

            t.count { it == ':' } == 1 -> t.substringBefore(':') to t.substringAfter(':')

            else -> t to null
        }
    if (host.isEmpty()) return null
    val port = if (portText == null) defaultPort else parsePort(portText)?.toInt() ?: return null
    return host to port
}

/** Keeps only hex digits, lowercased, at most [max]: what a typed or pasted code should be. */
fun hexOnly(text: String, max: Int): String = text.lowercase().filter { it in '0'..'9' || it in 'a'..'f' }.take(max)

/** "abcdef0123" as "abcd ef01 23", the way the computer shows codes, so they are easy to compare. */
fun groupsOfFour(hex: String): String = hex.chunked(4).joinToString(" ")

private fun String.isHexOf(length: Int) =
    this.length == length && all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }

const val KEY_HEX_LENGTH = 64
const val TOKEN_HEX_LENGTH = 32
private const val DEFAULT_PORT = 50707
