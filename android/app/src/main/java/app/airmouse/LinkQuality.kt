package app.airmouse

import java.util.Locale

/** Connection quality buckets from green under 10 ms round trip, amber under 30 ms, red above. */
enum class Quality { Measuring, Good, Fair, Poor, NoReply }

/** What the status row shows about latency. */
data class LinkQuality(val quality: Quality, val label: String)

/**
 * Classifies the 95th-percentile round trip [rttUs]. No echo for [NO_REPLY_MS] means the computer
 * stopped answering (helper closed, Wi-Fi dropped) whatever the last measurement said.
 */
fun linkQuality(rttUs: Int, msSinceEcho: Int, samples: Int): LinkQuality {
    // The core's u32::MAX ("beyond the histogram") arrives here as a negative Int.
    val beyond = rttUs < 0
    val label =
        when {
            beyond -> "over 100 ms"
            rttUs < 10_000 -> String.format(Locale.ROOT, "%.1f ms", rttUs / 1000.0)
            else -> "${rttUs / 1000} ms"
        }
    val quality =
        when {
            msSinceEcho >= NO_REPLY_MS -> Quality.NoReply
            samples == 0 -> Quality.Measuring
            beyond -> Quality.Poor
            rttUs < 10_000 -> Quality.Good
            rttUs < 30_000 -> Quality.Fair
            else -> Quality.Poor
        }
    return LinkQuality(quality, label)
}

/** Whole milliseconds of a core percentile, or "over 100" for its beyond-the-histogram value. */
fun formatRttMs(us: UInt): String = if (us == UInt.MAX_VALUE) "over 100" else (us / 1000u).toString()

/** 2.4 GHz Wi-Fi: on the owner's network its ping p95 alone was 32 ms, over the 20 ms target. */
fun isSlowWifiBand(frequencyMhz: Int): Boolean = frequencyMhz in 2_400..2_500

private const val NO_REPLY_MS = 1_000
