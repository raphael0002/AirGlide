package app.airmouse

/** How to turn the previously sent text into the new text: delete [backspaces] chars, then type [insert]. */
data class TextEdit(val backspaces: Int, val insert: String)

/**
 * Minimal edit between what was already sent and what the text field now holds (the
 * field mirrors what was sent, so typos can be fixed with backspace). Only the changed tail after
 * the common prefix is retyped, which also covers autocorrect and voice dictation.
 */
fun diffText(sent: String, now: String): TextEdit {
    var prefix = sent.commonPrefixWith(now).length
    // Never split a surrogate pair.
    if (prefix > 0 && prefix < now.length && now[prefix - 1].isHighSurrogate()) prefix--
    val removed = sent.substring(prefix).codePointCount(0, sent.length - prefix)
    return TextEdit(removed, now.substring(prefix))
}

/** A USB HID keyboard usage plus whether Shift must be held (US layout). */
data class KeyStroke(val usage: Int, val shift: Boolean)

/** HID usages used by the modifier bar and special keys. */
object Usage {
    const val A = 0x04
    const val C = 0x06
    const val D = 0x07
    const val E = 0x08
    const val F = 0x09
    const val H = 0x0B
    const val I = 0x0C
    const val L = 0x0F
    const val M = 0x10
    const val N = 0x11
    const val Q = 0x14
    const val R = 0x15
    const val S = 0x16
    const val T = 0x17
    const val V = 0x19
    const val W = 0x1A
    const val X = 0x1B
    const val Y = 0x1C
    const val Z = 0x1D
    const val N4 = 0x21
    const val N0 = 0x27
    const val SPACE = 0x2C
    const val MINUS = 0x2D
    const val EQUAL = 0x2E
    const val LEFT_BRACKET = 0x2F
    const val RIGHT_BRACKET = 0x30
    const val COMMA = 0x36
    const val F2 = 0x3B
    const val F3 = 0x3C
    const val F4 = 0x3D
    const val F5 = 0x3E
    const val F11 = 0x44
    const val PRINT_SCREEN = 0x46
    const val PAGE_UP = 0x4B
    const val PAGE_DOWN = 0x4E
    const val ENTER = 0x28
    const val ESCAPE = 0x29
    const val BACKSPACE = 0x2A
    const val TAB = 0x2B
    const val RIGHT = 0x4F
    const val LEFT = 0x50
    const val DOWN = 0x51
    const val UP = 0x52
    const val LEFT_CTRL = 0xE0
    const val LEFT_SHIFT = 0xE1
    const val LEFT_ALT = 0xE2
    const val LEFT_GUI = 0xE3
}

/** Media, TV and system keys as USB HID consumer usages (HID Usage Tables, Consumer page 0x0C). */
object Consumer {
    const val POWER = 0x30
    const val MENU = 0x40
    const val CHANNEL_UP = 0x9C
    const val CHANNEL_DOWN = 0x9D
    const val AC_SEARCH = 0x221
    const val AC_HOME = 0x223
    const val AC_BACK = 0x224
    const val PLAY_PAUSE = 0xCD
    const val NEXT = 0xB5
    const val PREVIOUS = 0xB6
    const val MUTE = 0xE2
    const val VOLUME_UP = 0xE9
    const val VOLUME_DOWN = 0xEA
}

private const val SHIFTED_DIGITS = "!@#$%^&*()"
private const val PUNCTUATION = "-=[]\\;'`,./"
private const val SHIFTED_PUNCTUATION = "_+{}|:\"~<>?"
private val PUNCTUATION_USAGES = intArrayOf(0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38)

/**
 * The US-layout key for a character, or null if it has none. Used where only key presses can be
 * sent (shortcuts with held modifiers, Bluetooth HID); Wi-Fi sends text as Unicode instead.
 */
fun keyFor(c: Char): KeyStroke? = when (c) {
    in 'a'..'z' -> KeyStroke(0x04 + (c - 'a'), shift = false)

    in 'A'..'Z' -> KeyStroke(0x04 + (c - 'A'), shift = true)

    in '1'..'9' -> KeyStroke(0x1E + (c - '1'), shift = false)

    '0' -> KeyStroke(0x27, shift = false)

    ' ' -> KeyStroke(0x2C, shift = false)

    '\n' -> KeyStroke(Usage.ENTER, shift = false)

    '\t' -> KeyStroke(Usage.TAB, shift = false)

    else ->
        SHIFTED_DIGITS.indexOf(c).takeIf { it >= 0 }?.let { KeyStroke(if (it == 9) 0x27 else 0x1E + it, shift = true) }
            ?: PUNCTUATION.indexOf(c).takeIf { it >= 0 }?.let { KeyStroke(PUNCTUATION_USAGES[it], shift = false) }
            ?: SHIFTED_PUNCTUATION.indexOf(c).takeIf {
                it >= 0
            }?.let { KeyStroke(PUNCTUATION_USAGES[it], shift = true) }
}
