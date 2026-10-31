package app.airmouse

import java.util.Locale

/** Presentation timer (timer with silent haptic alerts). Times come from the caller. */
class TalkTimer(val durationMs: Long) {
    /** A moment the presenter is told about by vibration. */
    enum class Alert { TWO_MINUTES_LEFT, TIME_UP }

    private var elapsedBeforeMs = 0L
    private var startedAtMs: Long? = null
    private var warned = false
    private var ended = false

    val running: Boolean get() = startedAtMs != null

    fun start(nowMs: Long) {
        if (startedAtMs == null) startedAtMs = nowMs
    }

    fun pause(nowMs: Long) {
        val started = startedAtMs ?: return
        elapsedBeforeMs += nowMs - started
        startedAtMs = null
    }

    fun reset() {
        elapsedBeforeMs = 0
        startedAtMs = null
        warned = false
        ended = false
    }

    fun remainingMs(nowMs: Long): Long {
        val running = startedAtMs?.let { nowMs - it } ?: 0
        return (durationMs - elapsedBeforeMs - running).coerceAtLeast(0)
    }

    /** The alert due now, each at most once per run. */
    fun poll(nowMs: Long): Alert? {
        val left = remainingMs(nowMs)
        return when {
            left == 0L && !ended -> {
                ended = true
                warned = true
                Alert.TIME_UP
            }

            left <= WARNING_MS && !warned && durationMs > WARNING_MS -> {
                warned = true
                Alert.TWO_MINUTES_LEFT
            }

            else -> null
        }
    }

    private companion object {
        const val WARNING_MS = 2 * 60_000L
    }
}

/** "m:ss", rounding seconds down. */
fun formatClock(ms: Long): String {
    val seconds = ms / 1000
    return "%d:%02d".format(Locale.ROOT, seconds / 60, seconds % 60)
}
