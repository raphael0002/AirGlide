//! Errors returned by the protocol layer. Variants carry no data, so nothing secret or
//! attacker-controlled can leak into logs through them.

use std::fmt;

/// Protocol error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Wrong length, kind or field value. The input was rejected before use.
    Malformed,
    /// The output buffer is too small.
    BufferTooSmall,
    /// The datagram belongs to a different session.
    WrongSession,
    /// The nonce was already used or is older than the replay window.
    Replay,
    /// Authentication or key agreement failed.
    Crypto,
    /// The session has used every nonce or sequence number; start a new handshake.
    Exhausted,
    /// Too many reliable events are waiting for acknowledgement.
    QueueFull,
    /// The operating system's random number source failed.
    Random,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "malformed input",
            Self::BufferTooSmall => "output buffer too small",
            Self::WrongSession => "datagram for another session",
            Self::Replay => "replayed or stale datagram",
            Self::Crypto => "authentication failed",
            Self::Exhausted => "session exhausted",
            Self::QueueFull => "reliable queue full",
            Self::Random => "random number source failed",
        })
    }
}

impl std::error::Error for Error {}
