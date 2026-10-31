//! Inner message codec: the plaintext inside each encrypted transport frame.
//!
//! Little-endian. Every message has exactly one valid length for its kind, checked before any
//! field is read:
//!
//! | Kind | Layout | Bytes |
//! | --- | --- | --- |
//! | 1 Motion | timestamp µs u64, x i32, y i32 (cumulative Q24.8 pixels) | 17 |
//! | 2 Echo | timestamp µs u64 (copied from a Motion) | 9 |
//! | 3 Reliable | seq u32, event (below) | 8–55 |
//! | 4 Ack | seq u32 (highest in-order seq received) | 5 |
//! | 5 Wheel | x i32, y i32 (cumulative Q24.8 wheel units; 120 = one notch; +y scrolls up) | 9 |
//! | 6 Wake | companion's hardware address, 6 bytes (unicast only), for Wake-on-LAN | 7 |
//! | 7 `UnlockRequest` | phone asks for a Remote Unlock challenge (no fields) | 1 |
//! | 8 `UnlockChallenge` | nonce, 32 bytes | 33 |
//! | 9 `UnlockApproval` | nonce 32 bytes, phone's key share 32 bytes | 65 |
//! | 10 `UnlockResult` | nonce 32 bytes, outcome u8 (see [`UnlockOutcome`]) | 34 |
//! | 11 `EnrollShare` | enrollment id 16 bytes, phone's key share 32 bytes | 49 |
//! | 12 `EnrollAck` | enrollment id 16 bytes | 17 |
//!
//! Reliable events: 1 Button (button u8, pressed u8, x i32, y i32), 2 Key (USB HID keyboard usage
//! u8, pressed u8), 3 Consumer (USB HID consumer usage u16, pressed u8), 4 Text (length u8 1–48,
//! UTF-8 bytes), 5 Recenter (no fields), 6 Spotlight (on u8), 7 Power (action u8: 1 lock,
//! 2 sleep). USB HID usages let Wi-Fi and Bluetooth HID carry identical events.
//!
//! The motion packet's sequence number is the transport nonce.

use std::fmt;

use crate::error::Error;

/// Longest encoded message (an `UnlockApproval`; a Reliable Text event is 7 + 48).
pub const MAX_MESSAGE_LEN: usize = 1 + 2 * 32;
/// Most UTF-8 bytes in one Text event; longer text is split with [`TextChunk::split`].
pub const TEXT_MAX: usize = 48;

const MOTION: u8 = 1;
const ECHO: u8 = 2;
const RELIABLE: u8 = 3;
const ACK: u8 = 4;
const WHEEL: u8 = 5;
const WAKE: u8 = 6;
const UNLOCK_REQUEST: u8 = 7;
const UNLOCK_CHALLENGE: u8 = 8;
const UNLOCK_APPROVAL: u8 = 9;
const UNLOCK_RESULT: u8 = 10;
const ENROLL_SHARE: u8 = 11;
const ENROLL_ACK: u8 = 12;
const EVENT_BUTTON: u8 = 1;
const EVENT_KEY: u8 = 2;
const EVENT_CONSUMER: u8 = 3;
const EVENT_TEXT: u8 = 4;
const EVENT_RECENTER: u8 = 5;
const EVENT_SPOTLIGHT: u8 = 6;
const EVENT_POWER: u8 = 7;

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Primary button.
    Left = 1,
    /// Secondary button.
    Right = 2,
    /// Middle button.
    Middle = 3,
}

/// What the computer should do (Pro power controls).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    /// Lock the session (the computer's own lock screen).
    Lock = 1,
    /// Put the computer to sleep.
    Sleep = 2,
}

impl PowerAction {
    fn from_wire(b: u8) -> Result<Self, Error> {
        match b {
            1 => Ok(Self::Lock),
            2 => Ok(Self::Sleep),
            _ => Err(Error::Malformed),
        }
    }
}

/// Up to [`TEXT_MAX`] bytes of typed text. `Debug` never shows the content: typed text must
/// not reach logs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct TextChunk {
    len: u8,
    bytes: [u8; TEXT_MAX],
}

impl TextChunk {
    /// A chunk holding `text`, or `None` if it is empty, longer than [`TEXT_MAX`] bytes, or
    /// contains control characters other than newline and tab.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let valid = !text.is_empty()
            && text.len() <= TEXT_MAX
            && text
                .chars()
                .all(|c| !c.is_control() || c == '\n' || c == '\t');
        if !valid {
            return None;
        }
        let mut bytes = [0u8; TEXT_MAX];
        bytes
            .get_mut(..text.len())?
            .copy_from_slice(text.as_bytes());
        Some(Self {
            len: u8::try_from(text.len()).ok()?,
            bytes,
        })
    }

    /// Splits `text` into chunks on character boundaries, dropping disallowed characters.
    pub fn split(text: &str) -> impl Iterator<Item = Self> + '_ {
        let mut rest = text;
        std::iter::from_fn(move || {
            loop {
                if rest.is_empty() {
                    return None;
                }
                let mut end = rest.len().min(TEXT_MAX);
                while !rest.is_char_boundary(end) {
                    end -= 1;
                }
                let (head, tail) = rest.split_at(end);
                rest = tail;
                let clean: String = head
                    .chars()
                    .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
                    .collect();
                if let Some(chunk) = Self::new(&clean) {
                    return Some(chunk);
                }
            }
        })
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.bytes
            .get(..usize::from(self.len))
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or_default()
    }
}

impl fmt::Debug for TextChunk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TextChunk(<{} bytes redacted>)", self.len)
    }
}

/// An event that must arrive exactly once, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Press or release, at the cumulative position (Q24.8 counters) where it should land.
    Button {
        /// Which button.
        button: Button,
        /// True for press, false for release.
        pressed: bool,
        /// Cumulative x counter.
        x: i32,
        /// Cumulative y counter.
        y: i32,
    },
    /// A keyboard key, as a USB HID keyboard page usage (0x04–0xE7; modifiers are 0xE0–0xE7).
    Key {
        /// The usage.
        usage: u8,
        /// True for press, false for release.
        pressed: bool,
    },
    /// A media or system key, as a USB HID consumer page usage (for example 0xE9 volume up).
    Consumer {
        /// The usage (1–0x3FF).
        usage: u16,
        /// True for press, false for release.
        pressed: bool,
    },
    /// Typed text (keyboard, voice dictation).
    Text(TextChunk),
    /// Laser pointing: put the cursor in the middle of the screen it is on.
    Recenter,
    /// Presentation: show or hide the spotlight the companion draws around the cursor.
    Spotlight {
        /// True to show it.
        on: bool,
    },
    /// Lock or sleep the computer.
    Power(PowerAction),
}

/// A Remote Unlock key share on the wire. `Debug` never shows it; holders turn it into a
/// zeroizing [`crate::unlock::Share`] at once (this type is `Copy`, so it cannot wipe itself).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Secret(pub [u8; 32]);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// How the computer answered a Remote Unlock approval or request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockOutcome {
    /// The password went to the sign-in screen.
    Unlocked = 0,
    /// Too many failures: off until the user signs in on the computer.
    Disabled = 1,
    /// The challenge was unknown, used or expired: ask for a new one.
    Stale = 2,
    /// The share did not open the stored password (counts toward the failure limit).
    WrongShare = 3,
    /// Remote Unlock is not set up (or paused, or blocked by policy) on this computer.
    Unavailable = 4,
    /// Windows refused the stored password (changed?): set Remote Unlock up again.
    PasswordRejected = 5,
}

impl UnlockOutcome {
    fn from_wire(b: u8) -> Result<Self, Error> {
        Ok(match b {
            0 => Self::Unlocked,
            1 => Self::Disabled,
            2 => Self::Stale,
            3 => Self::WrongShare,
            4 => Self::Unavailable,
            5 => Self::PasswordRejected,
            _ => return Err(Error::Malformed),
        })
    }
}

/// A decoded plaintext message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message {
    /// Pointer state, sent once per sensor sample. Lost packets cost nothing.
    Motion {
        /// Sender clock (µs), echoed back for round-trip measurement.
        timestamp_us: u64,
        /// Cumulative x counter.
        x: i32,
        /// Cumulative y counter.
        y: i32,
    },
    /// Companion → phone: echo of a Motion timestamp.
    Echo {
        /// The echoed timestamp.
        timestamp_us: u64,
    },
    /// A reliable event with its channel sequence number.
    Reliable {
        /// Sequence number in the reliable channel.
        seq: u32,
        /// The event.
        event: Event,
    },
    /// Cumulative acknowledgement for the reliable channel.
    Ack {
        /// Highest sequence number received in order.
        seq: u32,
    },
    /// Scroll state: cumulative wheel counters, like Motion. Lost packets cost nothing.
    Wheel {
        /// Cumulative horizontal wheel (+ scrolls right).
        x: i32,
        /// Cumulative vertical wheel (+ scrolls up).
        y: i32,
    },
    /// Companion → phone: the network card to wake when the computer sleeps.
    Wake {
        /// Its hardware (MAC) address.
        mac: [u8; 6],
    },
    /// Phone → companion: the user wants to unlock; send a challenge.
    UnlockRequest,
    /// Companion → phone: a fresh single-use challenge.
    UnlockChallenge {
        /// The challenge nonce.
        nonce: [u8; 32],
    },
    /// Phone → companion: the user approved with a biometric; here is the phone's share.
    UnlockApproval {
        /// The challenge being answered.
        nonce: [u8; 32],
        /// The phone's key share.
        share: Secret,
    },
    /// Companion → phone: what happened to a request or approval.
    UnlockResult {
        /// The challenge it answers (zero when answering a request).
        nonce: [u8; 32],
        /// The outcome.
        outcome: UnlockOutcome,
    },
    /// Companion → phone: enrollment hands the phone its share, once.
    EnrollShare {
        /// Which enrollment it belongs to.
        enrollment: [u8; 16],
        /// The phone's key share, to keep behind a biometric.
        share: Secret,
    },
    /// Phone → companion: the share is stored; the enrollment may go live.
    EnrollAck {
        /// The enrollment stored.
        enrollment: [u8; 16],
    },
}

/// Exact encoded length, or `None` for unknown kinds. Reliable lengths depend on the event.
fn expected_len(bytes: &[u8]) -> Option<usize> {
    match *bytes.first()? {
        MOTION | ENROLL_ACK => Some(17),
        ECHO | WHEEL => Some(9),
        WAKE => Some(7),
        ACK => Some(5),
        UNLOCK_REQUEST => Some(1),
        UNLOCK_CHALLENGE => Some(33),
        UNLOCK_APPROVAL => Some(65),
        UNLOCK_RESULT => Some(34),
        ENROLL_SHARE => Some(49),
        RELIABLE => match *bytes.get(5)? {
            EVENT_BUTTON => Some(16),
            EVENT_KEY => Some(8),
            EVENT_CONSUMER => Some(9),
            EVENT_RECENTER => Some(6),
            EVENT_SPOTLIGHT | EVENT_POWER => Some(7),
            EVENT_TEXT => {
                let len = usize::from(*bytes.get(6)?);
                (1..=TEXT_MAX).contains(&len).then_some(7 + len)
            }
            _ => None,
        },
        _ => None,
    }
}

/// Bounds-checked little-endian reader.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or(Error::Malformed)?;
        self.0 = rest;
        Ok(*head)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }
    fn bool(&mut self) -> Result<bool, Error> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Malformed),
        }
    }
    fn u16(&mut self) -> Result<u16, Error> {
        self.array().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        self.array().map(u32::from_le_bytes)
    }
    fn i32(&mut self) -> Result<i32, Error> {
        self.array().map(i32::from_le_bytes)
    }
    fn u64(&mut self) -> Result<u64, Error> {
        self.array().map(u64::from_le_bytes)
    }
}

impl Button {
    fn from_wire(b: u8) -> Result<Self, Error> {
        match b {
            1 => Ok(Self::Left),
            2 => Ok(Self::Right),
            3 => Ok(Self::Middle),
            _ => Err(Error::Malformed),
        }
    }
}

impl Event {
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        Ok(match r.u8()? {
            EVENT_BUTTON => Self::Button {
                button: Button::from_wire(r.u8()?)?,
                pressed: r.bool()?,
                x: r.i32()?,
                y: r.i32()?,
            },
            EVENT_KEY => {
                let usage = r.u8()?;
                if !(0x04..=0xE7).contains(&usage) {
                    return Err(Error::Malformed);
                }
                Self::Key {
                    usage,
                    pressed: r.bool()?,
                }
            }
            EVENT_CONSUMER => {
                let usage = r.u16()?;
                if !(1..=0x3FF).contains(&usage) {
                    return Err(Error::Malformed);
                }
                Self::Consumer {
                    usage,
                    pressed: r.bool()?,
                }
            }
            EVENT_TEXT => {
                let len = usize::from(r.u8()?);
                let text = std::str::from_utf8(r.0.get(..len).ok_or(Error::Malformed)?)
                    .map_err(|_| Error::Malformed)?;
                Self::Text(TextChunk::new(text).ok_or(Error::Malformed)?)
            }
            EVENT_RECENTER => Self::Recenter,
            EVENT_SPOTLIGHT => Self::Spotlight { on: r.bool()? },
            EVENT_POWER => Self::Power(PowerAction::from_wire(r.u8()?)?),
            _ => return Err(Error::Malformed),
        })
    }

    fn encode(&self, put: &mut impl FnMut(&[u8])) {
        match *self {
            Self::Button {
                button,
                pressed,
                x,
                y,
            } => {
                put(&[EVENT_BUTTON, button as u8, u8::from(pressed)]);
                put(&x.to_le_bytes());
                put(&y.to_le_bytes());
            }
            Self::Key { usage, pressed } => put(&[EVENT_KEY, usage, u8::from(pressed)]),
            Self::Consumer { usage, pressed } => {
                put(&[EVENT_CONSUMER]);
                put(&usage.to_le_bytes());
                put(&[u8::from(pressed)]);
            }
            Self::Text(chunk) => {
                put(&[EVENT_TEXT, chunk.len]);
                put(chunk.as_str().as_bytes());
            }
            Self::Recenter => put(&[EVENT_RECENTER]),
            Self::Spotlight { on } => put(&[EVENT_SPOTLIGHT, u8::from(on)]),
            Self::Power(action) => put(&[EVENT_POWER, action as u8]),
        }
    }
}

impl Message {
    /// Decodes one message. Anything but an exact, valid encoding is [`Error::Malformed`].
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for a wrong length, unknown kind or invalid field.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if expected_len(bytes) != Some(bytes.len()) {
            return Err(Error::Malformed);
        }
        let (&kind, rest) = bytes.split_first().ok_or(Error::Malformed)?;
        let mut r = Reader(rest);
        Ok(match kind {
            MOTION => Self::Motion {
                timestamp_us: r.u64()?,
                x: r.i32()?,
                y: r.i32()?,
            },
            ECHO => Self::Echo {
                timestamp_us: r.u64()?,
            },
            RELIABLE => Self::Reliable {
                seq: r.u32()?,
                event: Event::decode(&mut r)?,
            },
            WHEEL => Self::Wheel {
                x: r.i32()?,
                y: r.i32()?,
            },
            WAKE => {
                let mac = r.array()?;
                if !crate::wake::is_unicast_mac(&mac) {
                    return Err(Error::Malformed);
                }
                Self::Wake { mac }
            }
            UNLOCK_REQUEST => Self::UnlockRequest,
            UNLOCK_CHALLENGE => Self::UnlockChallenge { nonce: r.array()? },
            UNLOCK_APPROVAL => Self::UnlockApproval {
                nonce: r.array()?,
                share: Secret(r.array()?),
            },
            UNLOCK_RESULT => Self::UnlockResult {
                nonce: r.array()?,
                outcome: UnlockOutcome::from_wire(r.u8()?)?,
            },
            ENROLL_SHARE => Self::EnrollShare {
                enrollment: r.array()?,
                share: Secret(r.array()?),
            },
            ENROLL_ACK => Self::EnrollAck {
                enrollment: r.array()?,
            },
            _ => Self::Ack { seq: r.u32()? },
        })
    }

    /// Encodes into `out`, returning the number of bytes written.
    ///
    /// # Errors
    ///
    /// [`Error::BufferTooSmall`] if `out` cannot hold the message.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, Error> {
        // May hold a Remote Unlock share: wiped when dropped.
        let mut buf = zeroize::Zeroizing::new([0u8; MAX_MESSAGE_LEN]);
        let mut len = 0;
        let mut put = |bytes: &[u8]| {
            if let Some(dst) = buf.get_mut(len..len + bytes.len()) {
                dst.copy_from_slice(bytes);
            }
            len += bytes.len();
        };
        match *self {
            Self::Motion { timestamp_us, x, y } => {
                put(&[MOTION]);
                put(&timestamp_us.to_le_bytes());
                put(&x.to_le_bytes());
                put(&y.to_le_bytes());
            }
            Self::Echo { timestamp_us } => {
                put(&[ECHO]);
                put(&timestamp_us.to_le_bytes());
            }
            Self::Reliable { seq, event } => {
                put(&[RELIABLE]);
                put(&seq.to_le_bytes());
                event.encode(&mut put);
            }
            Self::Ack { seq } => {
                put(&[ACK]);
                put(&seq.to_le_bytes());
            }
            Self::Wheel { x, y } => {
                put(&[WHEEL]);
                put(&x.to_le_bytes());
                put(&y.to_le_bytes());
            }
            Self::Wake { mac } => {
                put(&[WAKE]);
                put(&mac);
            }
            Self::UnlockRequest => put(&[UNLOCK_REQUEST]),
            Self::UnlockChallenge { nonce } => {
                put(&[UNLOCK_CHALLENGE]);
                put(&nonce);
            }
            Self::UnlockApproval { nonce, share } => {
                put(&[UNLOCK_APPROVAL]);
                put(&nonce);
                put(&share.0);
            }
            Self::UnlockResult { nonce, outcome } => {
                put(&[UNLOCK_RESULT]);
                put(&nonce);
                put(&[outcome as u8]);
            }
            Self::EnrollShare { enrollment, share } => {
                put(&[ENROLL_SHARE]);
                put(&enrollment);
                put(&share.0);
            }
            Self::EnrollAck { enrollment } => {
                put(&[ENROLL_ACK]);
                put(&enrollment);
            }
        }
        let dst = out.get_mut(..len).ok_or(Error::BufferTooSmall)?;
        dst.copy_from_slice(buf.get(..len).ok_or(Error::BufferTooSmall)?);
        Ok(len)
    }
}
