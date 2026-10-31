//! Secrets and pairings in OS secure storage (Windows Credential Manager on Windows), never in
//! files. The caller installs the platform store once with [`keyring_core::set_default_store`].

use std::fmt::Write as _;

use airmouse_core::pairing::{hex, unhex};
use airmouse_core::session::StaticKeypair;
use keyring_core::{Entry, Error};

use crate::server::PairedPhone;

const SERVICE: &str = "airmouse-companion";
const IDENTITY: &str = "identity";
const PAIRED: &str = "paired-phones";
/// Windows limits a credential to 2,560 bytes; 20 phones at 86 bytes each fit with room.
pub const MAX_PAIRED: usize = 20;

/// Loads the companion's identity, or creates and stores one on first run.
///
/// # Errors
///
/// The store's error if it is unavailable, or if a stored key is not 32 bytes.
pub fn identity() -> Result<StaticKeypair, Error> {
    let entry = Entry::new(SERVICE, IDENTITY)?;
    match entry.get_secret() {
        Ok(private) => {
            let private = zeroize::Zeroizing::new(private);
            StaticKeypair::from_private(&private)
                .map_err(|_| Error::Invalid(IDENTITY.into(), "not a 32-byte key".into()))
        }
        Err(Error::NoEntry) => {
            let fresh = StaticKeypair::generate()
                .map_err(|_| Error::Invalid(IDENTITY.into(), "random source failed".into()))?;
            entry.set_secret(fresh.private_bytes().as_slice())?;
            Ok(fresh)
        }
        Err(e) => Err(e),
    }
}

/// The approved phones. Malformed lines are skipped, never trusted.
///
/// # Errors
///
/// The store's error if it is unavailable.
pub fn paired() -> Result<Vec<PairedPhone>, Error> {
    let text = match Entry::new(SERVICE, PAIRED)?.get_secret() {
        Ok(bytes) => String::from_utf8(bytes).unwrap_or_default(),
        Err(Error::NoEntry) => String::new(),
        Err(e) => return Err(e),
    };
    Ok(text
        .lines()
        .filter_map(|line| {
            let (key, clock) = line.split_once(' ')?;
            Some(PairedPhone {
                key: unhex(key).ok()?,
                last_clock: clock.parse().ok()?,
            })
        })
        .take(MAX_PAIRED)
        .collect())
}

/// Replaces the stored approved phones (at most [`MAX_PAIRED`]).
///
/// # Errors
///
/// The store's error if it is unavailable.
pub fn save_paired(phones: &[PairedPhone]) -> Result<(), Error> {
    let text = phones
        .iter()
        .take(MAX_PAIRED)
        .fold(String::new(), |mut text, p| {
            let _ = writeln!(text, "{} {}", hex(&p.key), p.last_clock);
            text
        });
    Entry::new(SERVICE, PAIRED)?.set_secret(text.as_bytes())
}
