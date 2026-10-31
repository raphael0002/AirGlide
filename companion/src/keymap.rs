//! Key tables for the macOS and Linux injectors: USB HID usages (what the phone sends) to each
//! platform's key codes. Plain data, so they are tested on every platform.
//!
//! Sources: HID Usage Tables 1.5 (Keyboard/Keypad page 0x07, Consumer page 0x0C); macOS
//! `HIToolbox/Events.h` (`kVK_*`) and `IOKit/hidsystem/ev_keymap.h` (`NX_KEYTYPE_*`); Linux
//! `include/uapi/linux/input-event-codes.h` (`KEY_*`).

/// Key codes for usages 0x04-0x1D (a-z), in order.
const MAC_LETTERS: [u16; 26] = [
    0x00, 0x0B, 0x08, 0x02, 0x0E, 0x03, 0x05, 0x04, 0x22, 0x26, 0x28, 0x25, 0x2E, 0x2D, 0x1F, 0x23,
    0x0C, 0x0F, 0x01, 0x11, 0x20, 0x09, 0x0D, 0x07, 0x10, 0x06,
];
/// Usages 0x1E-0x27 (1-9, 0).
const MAC_DIGITS: [u16; 10] = [0x12, 0x13, 0x14, 0x15, 0x17, 0x16, 0x1A, 0x1C, 0x19, 0x1D];
/// Usages 0x3A-0x45 (F1-F12).
const MAC_F_KEYS: [u16; 12] = [
    0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F,
];

/// Usages 0x59-0x61 (keypad 1-9).
const MAC_KEYPAD_DIGITS: [u16; 9] = [0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5B, 0x5C];

/// macOS virtual key code (`kVK_*`) for a HID keyboard usage, if Mac keyboards have that key.
#[must_use]
pub fn mac_key(usage: u8) -> Option<u16> {
    let index = |first: u8| usize::from(usage - first);
    match usage {
        0x04..=0x1D => MAC_LETTERS.get(index(0x04)).copied(),
        0x1E..=0x27 => MAC_DIGITS.get(index(0x1E)).copied(),
        0x3A..=0x45 => MAC_F_KEYS.get(index(0x3A)).copied(),
        0x28 => Some(0x24), // Return
        0x29 => Some(0x35), // Escape
        0x2A => Some(0x33), // Delete (backspace)
        0x2B => Some(0x30), // Tab
        0x2C => Some(0x31), // Space
        0x2D => Some(0x1B), // Minus
        0x2E => Some(0x18), // Equal
        0x2F => Some(0x21), // LeftBracket
        0x30 => Some(0x1E), // RightBracket
        0x31 => Some(0x2A), // Backslash
        0x33 => Some(0x29), // Semicolon
        0x34 => Some(0x27), // Quote
        0x35 => Some(0x32), // Grave
        0x36 => Some(0x2B), // Comma
        0x37 => Some(0x2F), // Period
        0x38 => Some(0x2C), // Slash
        0x39 => Some(0x39), // CapsLock
        // Print Screen, Scroll Lock and Pause sit where Apple keyboards put F13-F15.
        0x46 => Some(0x69),
        0x47 => Some(0x6B),
        0x48 => Some(0x71),
        0x49 => Some(0x72), // Help, in Insert's place
        0x4A => Some(0x73), // Home
        0x4B => Some(0x74), // PageUp
        0x4C => Some(0x75), // ForwardDelete
        0x4D => Some(0x77), // End
        0x4E => Some(0x79), // PageDown
        0x4F => Some(0x7C), // RightArrow
        0x50 => Some(0x7B), // LeftArrow
        0x51 => Some(0x7D), // DownArrow
        0x52 => Some(0x7E), // UpArrow
        0x53 => Some(0x47), // KeypadClear, where Num Lock sits on Apple keyboards
        0x54 => Some(0x4B), // KeypadDivide
        0x55 => Some(0x43), // KeypadMultiply
        0x56 => Some(0x4E), // KeypadMinus
        0x57 => Some(0x45), // KeypadPlus
        0x58 => Some(0x4C), // KeypadEnter
        0x59..=0x61 => MAC_KEYPAD_DIGITS.get(index(0x59)).copied(), // Keypad1-9
        0x62 => Some(0x52), // Keypad0
        0x63 => Some(0x41), // KeypadDecimal
        0xE0 => Some(0x3B), // Control
        0xE1 => Some(0x38), // Shift
        0xE2 => Some(0x3A), // Option
        0xE3 => Some(0x37), // Command
        0xE4 => Some(0x3E), // RightControl
        0xE5 => Some(0x3C), // RightShift
        0xE6 => Some(0x3D), // RightOption
        0xE7 => Some(0x36), // RightCommand
        _ => None,
    }
}

/// macOS media key (`NX_KEYTYPE_*`) for a HID consumer usage.
#[must_use]
pub fn mac_media_key(usage: u16) -> Option<u32> {
    match usage {
        0xE9 => Some(0),  // SOUND_UP
        0xEA => Some(1),  // SOUND_DOWN
        0xE2 => Some(7),  // MUTE
        0xCD => Some(16), // PLAY
        0xB5 => Some(17), // NEXT
        0xB6 => Some(18), // PREVIOUS
        _ => None,
    }
}

/// Usages 0x04-0x1D (a-z).
const LINUX_LETTERS: [u16; 26] = [
    30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45,
    21, 44,
];

/// Usages 0x59-0x61 (`KEY_KP1` ... `KEY_KP9`).
const LINUX_KEYPAD_DIGITS: [u16; 9] = [79, 80, 81, 75, 76, 77, 71, 72, 73];

/// Linux key code (`KEY_*`) for a HID keyboard usage, as the kernel's own HID driver maps it.
#[must_use]
pub fn linux_key(usage: u8) -> Option<u16> {
    match usage {
        0x04..=0x1D => LINUX_LETTERS.get(usize::from(usage - 0x04)).copied(),
        0x1E..=0x27 => Some(2 + u16::from(usage - 0x1E)), // KEY_1..KEY_9, KEY_0
        0x28 => Some(28),                                 // ENTER
        0x29 => Some(1),                                  // ESC
        0x2A => Some(14),                                 // BACKSPACE
        0x2B => Some(15),                                 // TAB
        0x2C => Some(57),                                 // SPACE
        0x2D => Some(12),                                 // MINUS
        0x2E => Some(13),                                 // EQUAL
        0x2F => Some(26),                                 // LEFTBRACE
        0x30 => Some(27),                                 // RIGHTBRACE
        0x31 => Some(43),                                 // BACKSLASH
        0x33 => Some(39),                                 // SEMICOLON
        0x34 => Some(40),                                 // APOSTROPHE
        0x35 => Some(41),                                 // GRAVE
        0x36 => Some(51),                                 // COMMA
        0x37 => Some(52),                                 // DOT
        0x38 => Some(53),                                 // SLASH
        0x39 => Some(58),                                 // CAPSLOCK
        0x3A..=0x43 => Some(59 + u16::from(usage - 0x3A)), // F1..F10
        0x44 => Some(87),                                 // F11
        0x45 => Some(88),                                 // F12
        0x46 => Some(99),                                 // SYSRQ (Print Screen)
        0x47 => Some(70),                                 // SCROLLLOCK
        0x48 => Some(119),                                // PAUSE
        0x49 => Some(110),                                // INSERT
        0x4A => Some(102),                                // HOME
        0x4B => Some(104),                                // PAGEUP
        0x4C => Some(111),                                // DELETE
        0x4D => Some(107),                                // END
        0x4E => Some(109),                                // PAGEDOWN
        0x4F => Some(106),                                // RIGHT
        0x50 => Some(105),                                // LEFT
        0x51 => Some(108),                                // DOWN
        0x52 => Some(103),                                // UP
        0x53 => Some(69),                                 // NUMLOCK
        0x54 => Some(98),                                 // KPSLASH
        0x55 => Some(55),                                 // KPASTERISK
        0x56 => Some(74),                                 // KPMINUS
        0x57 => Some(78),                                 // KPPLUS
        0x58 => Some(96),                                 // KPENTER
        0x59..=0x61 => LINUX_KEYPAD_DIGITS.get(usize::from(usage - 0x59)).copied(),
        0x62 => Some(82),  // KP0
        0x63 => Some(83),  // KPDOT
        0x65 => Some(127), // COMPOSE (Menu)
        0xE0 => Some(29),  // LEFTCTRL
        0xE1 => Some(42),  // LEFTSHIFT
        0xE2 => Some(56),  // LEFTALT
        0xE3 => Some(125), // LEFTMETA
        0xE4 => Some(97),  // RIGHTCTRL
        0xE5 => Some(54),  // RIGHTSHIFT
        0xE6 => Some(100), // RIGHTALT
        0xE7 => Some(126), // RIGHTMETA
        _ => None,
    }
}

/// Linux key code for a HID consumer usage.
#[must_use]
pub fn linux_media_key(usage: u16) -> Option<u16> {
    match usage {
        0xE2 => Some(113), // MUTE
        0xEA => Some(114), // VOLUMEDOWN
        0xE9 => Some(115), // VOLUMEUP
        0xB5 => Some(163), // NEXTSONG
        0xCD => Some(164), // PLAYPAUSE
        0xB6 => Some(165), // PREVIOUSSONG
        0xB7 => Some(166), // STOPCD
        _ => None,
    }
}

const SHIFTED_DIGITS: &str = "!@#$%^&*()";
const PUNCTUATION: &str = "-=[]\\;'`,./";
const SHIFTED_PUNCTUATION: &str = "_+{}|:\"~<>?";
const PUNCTUATION_USAGES: [u8; 11] = [
    0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38,
];

/// The US-layout key (HID usage, and whether Shift is held) that types `c`, if there is one.
/// Linux uinput can only press keys, so text is typed this way there (as in Bluetooth mode).
#[must_use]
pub fn us_key(c: char) -> Option<(u8, bool)> {
    let offset = |first: char| u8::try_from(u32::from(c) - u32::from(first)).ok();
    let position = |set: &str| set.chars().position(|s| s == c);
    let punctuation = |i: usize| PUNCTUATION_USAGES.get(i).copied();
    match c {
        'a'..='z' => Some((0x04 + offset('a')?, false)),
        'A'..='Z' => Some((0x04 + offset('A')?, true)),
        '1'..='9' => Some((0x1E + offset('1')?, false)),
        '0' => Some((0x27, false)),
        ' ' => Some((0x2C, false)),
        '\n' => Some((0x28, false)),
        '\t' => Some((0x2B, false)),
        _ => {
            if let Some(i) = position(SHIFTED_DIGITS) {
                // "!" is Shift+1 ... "(" is Shift+9, ")" is Shift+0.
                let usage = if i == 9 {
                    0x27
                } else {
                    0x1E + u8::try_from(i).ok()?
                };
                Some((usage, true))
            } else if let Some(i) = position(PUNCTUATION) {
                Some((punctuation(i)?, false))
            } else {
                Some((punctuation(position(SHIFTED_PUNCTUATION)?)?, true))
            }
        }
    }
}
