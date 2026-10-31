//! Remote Unlock, Phase 1: the split-key protection of the stored
//! password and the rules every unlock must pass. Hardware keys (TPM, Android Keystore), the
//! credential provider and the transport live outside the core; this module is pure.
//!
//! - The password is sealed under a random 256-bit key `K` (ChaCha20-Poly1305). `K` is split into
//!   two shares by XOR: the computer keeps one (wrapped by its TPM), the phone keeps the other
//!   (behind a per-use biometric). Either share alone reveals nothing about `K`.
//! - The computer issues one live challenge at a time: a random nonce valid for 30 seconds and
//!   for one approval only. Stale nonces (unknown, used or expired) are refused without counting
//!   as failures; a wrong share on a live nonce is a failure, and 5 in an hour turn Remote Unlock
//!   off until the user signs in locally.

use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use zeroize::Zeroizing;

use crate::error::Error;

/// Bytes in a key or a share.
pub const SHARE_LEN: usize = 32;
/// Bytes in a challenge nonce.
pub const NONCE_LEN: usize = 32;
/// How long a challenge stays valid.
pub const CHALLENGE_TTL: Duration = Duration::from_secs(30);
/// A request repeated within this long of the challenge being issued gets the same challenge, so
/// a phone that repeats its request over lossy Wi-Fi answers the one the computer holds.
pub const REISSUE: Duration = Duration::from_secs(5);
/// Failed approvals within [`FAILURE_WINDOW`] that turn Remote Unlock off.
pub const MAX_FAILURES: usize = 5;
/// The window [`MAX_FAILURES`] is counted over.
pub const FAILURE_WINDOW: Duration = Duration::from_secs(3600);
/// Longest password accepted for sealing, in UTF-8 bytes (Windows allows 256 UTF-16 units).
pub const MAX_PASSWORD_LEN: usize = 1024;
const AEAD_NONCE_LEN: usize = 12;

/// One half of the password key. Wiped when dropped and never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Share(Zeroizing<[u8; SHARE_LEN]>);

impl Share {
    /// Wraps raw share bytes (from storage or the wire).
    #[must_use]
    pub fn from_bytes(bytes: [u8; SHARE_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The raw bytes, for sealing in hardware or sending over an encrypted session.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; SHARE_LEN] {
        &self.0
    }
}

impl fmt::Debug for Share {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Share(<redacted>)")
    }
}

/// A fresh random key `K`, split into the computer's share and the phone's share.
///
/// # Errors
///
/// [`Error::Random`] if the OS random source fails.
pub fn new_split_key() -> Result<(Zeroizing<[u8; SHARE_LEN]>, Share, Share), Error> {
    let mut key = Zeroizing::new([0u8; SHARE_LEN]);
    let mut computer = Zeroizing::new([0u8; SHARE_LEN]);
    getrandom::fill(&mut *key).map_err(|_| Error::Random)?;
    getrandom::fill(&mut *computer).map_err(|_| Error::Random)?;
    let phone = xor(&key, &computer);
    Ok((key, Share(computer), Share(phone)))
}

/// Rebuilds `K` from both shares.
#[must_use]
pub fn combine(computer: &Share, phone: &Share) -> Zeroizing<[u8; SHARE_LEN]> {
    xor(&computer.0, &phone.0)
}

fn xor(a: &[u8; SHARE_LEN], b: &[u8; SHARE_LEN]) -> Zeroizing<[u8; SHARE_LEN]> {
    let mut out = Zeroizing::new([0u8; SHARE_LEN]);
    for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
        *o = x ^ y;
    }
    out
}

/// Seals `password` under `key`. `context` (the account it belongs to) is authenticated, so a
/// blob moved to another account fails to open. Output: 12-byte nonce, then ciphertext and tag.
///
/// # Errors
///
/// [`Error::Malformed`] for an empty or over-long password; [`Error::Random`] if the OS random
/// source fails.
pub fn seal_password(
    key: &[u8; SHARE_LEN],
    context: &[u8],
    password: &[u8],
) -> Result<Vec<u8>, Error> {
    if password.is_empty() || password.len() > MAX_PASSWORD_LEN {
        return Err(Error::Malformed);
    }
    let mut nonce = [0u8; AEAD_NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| Error::Random)?;
    let sealed = ChaCha20Poly1305::new(Key::from_slice(key))
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: password,
                aad: context,
            },
        )
        .map_err(|_| Error::Malformed)?;
    Ok([&nonce[..], &sealed].concat())
}

/// Opens a [`seal_password`] blob. The result is wiped when dropped.
///
/// # Errors
///
/// [`Error::Malformed`] for a wrong key (a wrong phone share), a wrong `context` or a tampered
/// blob.
pub fn open_password(
    key: &[u8; SHARE_LEN],
    context: &[u8],
    blob: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let (nonce, sealed) = blob
        .split_at_checked(AEAD_NONCE_LEN)
        .ok_or(Error::Malformed)?;
    ChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: sealed,
                aad: context,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::Malformed)
}

/// Why the computer will not issue a challenge or take an approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Too many failed approvals: off until the user signs in locally.
    Disabled,
    /// The nonce is unknown, already used or expired (or no nonce could be drawn). Not counted
    /// as a failure.
    Stale,
}

/// The computer's side of the challenge rules: one live single-use challenge, expiry, and the
/// failure limit.
#[derive(Debug, Default)]
pub struct Gate {
    /// The live challenge, when it was issued and when it expires.
    live: Option<([u8; NONCE_LEN], Instant, Instant)>,
    failures: VecDeque<Instant>,
    disabled: bool,
}

impl Gate {
    /// Issues a challenge nonce valid until `CHALLENGE_TTL` after it is first issued. Within
    /// [`REISSUE`] of that, the same unused challenge is returned; after that a new one replaces
    /// it and the old one stops working.
    ///
    /// # Errors
    ///
    /// [`Refusal::Disabled`] after too many failures; [`Refusal::Stale`] if the OS random
    /// source fails.
    pub fn issue(&mut self, now: Instant) -> Result<[u8; NONCE_LEN], Refusal> {
        if self.disabled {
            return Err(Refusal::Disabled);
        }
        if let Some((nonce, issued, _)) = self.live
            && now.saturating_duration_since(issued) <= REISSUE
        {
            return Ok(nonce);
        }
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| Refusal::Stale)?;
        self.live = Some((nonce, now, now + CHALLENGE_TTL));
        Ok(nonce)
    }

    /// Consumes the live challenge if `nonce` is it and has not expired. When `nonce` matches,
    /// the live challenge is gone afterwards whatever the outcome, so it never works twice.
    ///
    /// # Errors
    ///
    /// [`Refusal::Disabled`] after too many failures, [`Refusal::Stale`] otherwise.
    pub fn take(&mut self, nonce: &[u8; NONCE_LEN], now: Instant) -> Result<(), Refusal> {
        if self.disabled {
            return Err(Refusal::Disabled);
        }
        match self.live {
            Some((live, _, expires)) if constant_time_eq(&live, nonce) => {
                self.live = None;
                if now < expires {
                    Ok(())
                } else {
                    Err(Refusal::Stale)
                }
            }
            _ => Err(Refusal::Stale),
        }
    }

    /// Records a failed approval (a live nonce with a wrong share). Returns true when this one
    /// turned Remote Unlock off.
    pub fn fail(&mut self, now: Instant) -> bool {
        while self
            .failures
            .front()
            .is_some_and(|t| now.duration_since(*t) >= FAILURE_WINDOW)
        {
            self.failures.pop_front();
        }
        self.failures.push_back(now);
        if self.failures.len() >= MAX_FAILURES && !self.disabled {
            self.disabled = true;
            self.live = None;
            return true;
        }
        false
    }

    /// Whether failures have turned Remote Unlock off.
    #[must_use]
    pub fn disabled(&self) -> bool {
        self.disabled
    }

    /// The user signed in locally: failures are forgotten and Remote Unlock works again.
    pub fn local_sign_in(&mut self) {
        self.disabled = false;
        self.failures.clear();
    }
}

fn constant_time_eq(a: &[u8; NONCE_LEN], b: &[u8; NONCE_LEN]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
