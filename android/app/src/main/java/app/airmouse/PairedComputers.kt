package app.airmouse

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress

/**
 * A computer this phone paired with by QR code. Everything here is public (address, public key,
 * name), so the list lives in plain app preferences; the phone's own private key does not.
 */
data class PairedComputer(
    val fingerprint: String,
    val keyHex: String,
    val name: String,
    val host: String,
    val port: Int,
    /** The computer's private-VPN (Tailscale) address for use away from home, or "". */
    val remote: String = "",
    /** Its network card for Wake-on-LAN ("74:5d:22:60:80:5d"), as its companion said, or "". */
    val mac: String = ""
) {
    /** This computer at its VPN address, or null when it has none. */
    fun viaRemote(): PairedComputer? = if (remote.isEmpty()) null else copy(host = remote)
}

/** A companion found over mDNS. Only its fingerprint is trusted, and only to pick a paired key. */
data class DiscoveredService(val fingerprint: String, val host: String, val port: Int)

/** One line per computer: `fingerprint|key|name|host|port|remote|mac` (the last two may be empty). */
fun encodePaired(list: List<PairedComputer>): String = list.joinToString("\n") {
    "${it.fingerprint}|${it.keyHex}|${it.name}|${it.host}|${it.port}|${it.remote}|${it.mac}"
}

/** Reads [encodePaired] output; malformed lines are dropped. */
fun decodePaired(text: String): List<PairedComputer> = text.lines().mapNotNull { line ->
    val f = line.split('|')
    val port = f.getOrNull(4)?.toIntOrNull()
    // Five or six fields: written before remote or wake addresses existed.
    val remote = f.getOrNull(FIELDS).orEmpty()
    val mac = f.getOrNull(FIELDS + 1).orEmpty()
    val badRemote = remote.isNotEmpty() && !isLanLiteral(remote)
    val badMac = mac.isNotEmpty() && !isUnicastMac(mac)
    val badShape = f.size !in FIELDS..FIELDS + 2 || port == null || port !in 1..65_535
    if (badShape || badRemote || badMac || !f[0].isHex(16) || !f[1].isHex(64)) {
        null
    } else {
        PairedComputer(f[0], f[1], f[2], f[3], port!!, remote, mac)
    }
}

/**
 * The paired list after (re)connecting to [computer], which becomes the latest. Free keeps one
 * computer; Pro ([multiple]) keeps them all.
 */
fun rememberComputer(list: List<PairedComputer>, computer: PairedComputer, multiple: Boolean): List<PairedComputer> =
    if (multiple || list.all { it.fingerprint == computer.fingerprint }) upsert(list, computer) else listOf(computer)

/** Replaces the computer with the same fingerprint, or adds it. */
fun upsert(list: List<PairedComputer>, computer: PairedComputer): List<PairedComputer> =
    list.filterNot { it.fingerprint == computer.fingerprint } + computer

/**
 * The paired computer a discovered service belongs to, at its current address. The Noise
 * handshake still proves it holds the paired key; this only decides where to try.
 */
fun matchDiscovered(paired: List<PairedComputer>, found: DiscoveredService): PairedComputer? {
    if (!isLanLiteral(found.host) || found.port !in 1..65_535) return null
    return paired
        .firstOrNull { it.fingerprint == found.fingerprint }
        ?.copy(host = found.host, port = found.port)
}

/**
 * True for private, link-local, unique-local and loopback IP literals. Never resolves names:
 * anything that is not an IP literal is false.
 */
fun isLanLiteral(host: String): Boolean {
    if (host.isEmpty() || !host.all { it.isDigit() || it in 'a'..'f' || it in 'A'..'F' || it == '.' || it == ':' }) {
        return false
    }
    val address = runCatching { InetAddress.getByName(host) }.getOrNull() ?: return false
    return when (address) {
        is Inet4Address -> {
            val b = address.address
            val shared = (b[0].toInt() and 0xFF) == 100 && (b[1].toInt() and 0xC0) == 64
            address.isSiteLocalAddress || address.isLinkLocalAddress || address.isLoopbackAddress || shared
        }

        is Inet6Address ->
            (address.address[0].toInt() and 0xFE) == 0xFC || address.isLinkLocalAddress || address.isLoopbackAddress

        else -> false
    }
}

/** "74:5d:22:60:80:5d": six lowercase hex pairs, not all zero, multicast bit clear. */
private fun isUnicastMac(mac: String): Boolean {
    val bytes = mac.split(':')
    if (bytes.size != 6 || !bytes.all { it.isHex(2) }) return false
    return bytes.any { it != "00" } && bytes[0].toInt(16) and 1 == 0
}

/**
 * The directed broadcast address of the IPv4 subnet `address`/`prefix`, where a magic packet
 * still reaches a sleeping computer when routers drop the limited broadcast; null for a /31,
 * a /32 or anything but IPv4.
 */
fun subnetBroadcast(address: ByteArray, prefix: Int): String? {
    if (address.size != 4 || prefix !in 0..30) return null
    val ip = address.fold(0L) { acc, b -> (acc shl 8) or (b.toLong() and 0xFF) }
    val broadcast = ip or ((1L shl (32 - prefix)) - 1)
    return (3 downTo 0).joinToString(".") { ((broadcast shr (8 * it)) and 0xFF).toString() }
}

private fun String.isHex(length: Int) = this.length == length && all { it in '0'..'9' || it in 'a'..'f' }

private const val FIELDS = 5
