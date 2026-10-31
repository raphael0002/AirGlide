package app.airmouse

/**
 * The Bluetooth HID composite device (one report descriptor with mouse, keyboard and
 * consumer control). Encoders write into caller-owned arrays so the sensor path allocates nothing.
 */
object HidReports {
    const val MOUSE_ID = 1
    const val KEYBOARD_ID = 2
    const val CONSUMER_ID = 3
    const val MOUSE_SIZE = 7
    const val KEYBOARD_SIZE = 8
    const val CONSUMER_SIZE = 2

    /** USB HID report descriptor (HID 1.11 items), report IDs 1-3. */
    val DESCRIPTOR: ByteArray =
        bytes(
            // Mouse: 3 buttons, 16-bit relative X/Y, 8-bit wheel and horizontal pan.
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, MOUSE_ID,
            0x09, 0x01, 0xA1, 0x00,
            0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02,
            0x95, 0x01, 0x75, 0x05, 0x81, 0x01,
            0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x16, 0x01, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x02, 0x81, 0x06,
            0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06,
            0x05, 0x0C, 0x0A, 0x38, 0x02, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06,
            0xC0, 0xC0,
            // Keyboard: modifier bits, reserved byte, 6-key array.
            0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, KEYBOARD_ID,
            0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02,
            0x95, 0x01, 0x75, 0x08, 0x81, 0x01,
            0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0xE7, 0x05, 0x07, 0x19, 0x00, 0x29, 0xE7, 0x81, 0x00,
            0xC0,
            // Consumer control: one 16-bit usage (volume, play/pause, ...).
            0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, CONSUMER_ID,
            0x15, 0x00, 0x26, 0xFF, 0x03, 0x19, 0x00, 0x2A, 0xFF, 0x03, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00,
            0xC0
        )

    /** Mouse report: button bits, then X, Y (little-endian 16-bit), wheel, pan, all clamped. */
    fun mouse(out: ByteArray, buttons: Int, dx: Int, dy: Int, wheel: Int, pan: Int) {
        val x = dx.coerceIn(-32767, 32767)
        val y = dy.coerceIn(-32767, 32767)
        out[0] = (buttons and 0x07).toByte()
        out[1] = x.toByte()
        out[2] = (x shr 8).toByte()
        out[3] = y.toByte()
        out[4] = (y shr 8).toByte()
        out[5] = wheel.coerceIn(-127, 127).toByte()
        out[6] = pan.coerceIn(-127, 127).toByte()
    }

    /** Keyboard report: modifier bits (Ctrl, Shift, Alt, GUI; left then right), up to 6 keys. */
    fun keyboard(out: ByteArray, modifiers: Int, keys: IntArray) {
        out.fill(0)
        out[0] = modifiers.toByte()
        keys.take(6).forEachIndexed { i, k -> out[2 + i] = k.toByte() }
    }

    /** Consumer report: one usage, or 0 for released. */
    fun consumer(out: ByteArray, usage: Int) {
        out[0] = usage.toByte()
        out[1] = (usage shr 8).toByte()
    }

    private fun bytes(vararg values: Int) = ByteArray(values.size) { values[it].toByte() }
}

/**
 * Turns the core's cumulative Q24.8 pointer counters into whole-pixel relative deltas, keeping the
 * fractional remainder (the same carry the companion does), for relative reports.
 */
class RelativeMotion {
    private var last: Long? = null
    private var carryX = 0L
    private var carryY = 0L

    /** Delta since the previous call for packed counters `x << 32 | y`; (0, 0) on the first. */
    fun delta(packed: Long): Pair<Int, Int> {
        val x = (packed shr 32).toInt()
        val y = packed.toInt()
        val prev = last
        last = packed
        if (prev == null) return 0 to 0
        val tx = carryX + (x - (prev shr 32).toInt())
        val ty = carryY + (y - prev.toInt())
        carryX = tx and 0xFF
        carryY = ty and 0xFF
        return (tx shr 8).toInt() to (ty shr 8).toInt()
    }

    fun reset() {
        last = null
        carryX = 0
        carryY = 0
    }
}
