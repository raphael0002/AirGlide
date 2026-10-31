package app.airmouse

/**
 * Converts a touch event time (`uptimeMillis` base, as in `PointerInputChange.uptimeMillis`) to
 * the sensor clock (`elapsedRealtimeNanos` base, as in `SensorEvent.timestamp`), using a pair of
 * readings of both clocks taken now. The two clocks differ by the time the device spent asleep.
 */
fun touchToSensorNanos(eventUptimeMs: Long, nowElapsedNs: Long, nowUptimeMs: Long): Long =
    eventUptimeMs * NANOS_PER_MILLI + (nowElapsedNs - nowUptimeMs * NANOS_PER_MILLI)

private const val NANOS_PER_MILLI = 1_000_000L
