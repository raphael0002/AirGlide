//! The pairing QR code: `airmouse://pair?v=1&host=…&port=…&key=…&token=…&name=…[&remote=…]`.
//!
//! The companion shows it; the phone scans it, so the payload is untrusted input on the phone.
//! Parsing is strict: exact scheme and version, every field exactly once, nothing else, hex of
//! exact length, a local-network IP literal, and a name reduced to safe characters.

use std::fmt::Write as _;
use std::net::IpAddr;

use crate::error::Error;
use crate::lan::is_lan;

/// Longest URI accepted.
pub const MAX_URI_LEN: usize = 320;
const PREFIX: &str = "airmouse://pair?";
const MAX_NAME: usize = 32;

/// What a phone needs to pair with a companion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pairing {
    /// Companion address on the local network.
    pub host: IpAddr,
    /// Companion UDP port.
    pub port: u16,
    /// Companion static public key.
    pub key: [u8; 32],
    /// One-time secret proving the phone saw this code (physical presence).
    pub token: [u8; 16],
    /// Computer name to show on the phone.
    pub name: String,
    /// The companion's address on a private VPN (for example Tailscale), for use away from home.
    pub remote: Option<IpAddr>,
}

impl Pairing {
    /// Encodes the QR payload. The name is reduced to safe characters first.
    #[must_use]
    pub fn to_uri(&self) -> String {
        let name: String = safe_name(&self.name).replace(' ', "%20");
        let mut uri = format!(
            "{PREFIX}v=1&host={}&port={}&key={}&token={}&name={name}",
            self.host,
            self.port,
            hex(&self.key),
            hex(&self.token)
        );
        if let Some(remote) = self.remote {
            let _ = write!(uri, "&remote={remote}");
        }
        uri
    }

    /// Parses a scanned payload.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for anything that is not exactly a pairing URI this version wrote.
    pub fn parse(uri: &str) -> Result<Self, Error> {
        if uri.len() > MAX_URI_LEN {
            return Err(Error::Malformed);
        }
        let query = uri.strip_prefix(PREFIX).ok_or(Error::Malformed)?;
        let mut fields: [Option<&str>; 7] = [None; 7];
        for pair in query.split('&') {
            let (k, v) = pair.split_once('=').ok_or(Error::Malformed)?;
            let slot = ["v", "host", "port", "key", "token", "name", "remote"]
                .iter()
                .position(|name| *name == k)
                .and_then(|i| fields.get_mut(i))
                .ok_or(Error::Malformed)?;
            if slot.replace(v).is_some() {
                return Err(Error::Malformed);
            }
        }
        let [
            Some("1"),
            Some(host),
            Some(port),
            Some(key),
            Some(token),
            Some(name),
            remote,
        ] = fields
        else {
            return Err(Error::Malformed);
        };
        let host: IpAddr = host.parse().map_err(|_| Error::Malformed)?;
        let port: u16 = port.parse().map_err(|_| Error::Malformed)?;
        if !is_lan(host) || port == 0 {
            return Err(Error::Malformed);
        }
        let remote = match remote {
            None => None,
            Some(text) => {
                let ip: IpAddr = text.parse().map_err(|_| Error::Malformed)?;
                if !is_lan(ip) {
                    return Err(Error::Malformed);
                }
                Some(ip)
            }
        };
        Ok(Self {
            host,
            port,
            key: unhex(key)?,
            token: unhex(token)?,
            name: safe_name(&percent_decode(name)?),
            remote,
        })
    }

    /// Short identifier advertised over mDNS so a phone recognises a paired companion.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.key)
    }
}

/// First 8 bytes of a companion key, in hex.
#[must_use]
pub fn fingerprint(key: &[u8; 32]) -> String {
    hex(key.get(..8).unwrap_or_default())
}

/// Lowercase hex.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Parses exactly `2 * N` hex digits.
///
/// # Errors
///
/// [`Error::Malformed`] on a wrong length or a non-hex character.
pub fn unhex<const N: usize>(text: &str) -> Result<[u8; N], Error> {
    let digits = text.as_bytes();
    if digits.len() != 2 * N {
        return Err(Error::Malformed);
    }
    let mut out = [0u8; N];
    for (byte, pair) in out.iter_mut().zip(digits.as_chunks::<2>().0) {
        let s = std::str::from_utf8(pair).map_err(|_| Error::Malformed)?;
        *byte = u8::from_str_radix(s, 16).map_err(|_| Error::Malformed)?;
    }
    Ok(out)
}

/// Letters, digits, space and `-_.`, at most 32 characters, no leading or trailing spaces.
fn safe_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .map(|c| {
            if c.is_whitespace() || "<>".contains(c) {
                ' '
            } else {
                c
            }
        })
        .filter(|c| c.is_ascii_alphanumeric() || " -_.".contains(*c))
        .collect();
    let collapsed = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(MAX_NAME).collect()
}

fn percent_decode(text: &str) -> Result<String, Error> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let pair = [
                bytes.next().ok_or(Error::Malformed)?,
                bytes.next().ok_or(Error::Malformed)?,
            ];
            let s = std::str::from_utf8(&pair).map_err(|_| Error::Malformed)?;
            out.push(u8::from_str_radix(s, 16).map_err(|_| Error::Malformed)?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).map_err(|_| Error::Malformed)
}
