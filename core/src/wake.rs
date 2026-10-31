//! Wake-on-LAN: the "magic packet" a sleeping computer's network card listens for.
//!
//! Six 0xFF bytes, then the card's hardware address sixteen times, sent as a UDP broadcast.
//! The companion tells the phone its address over the encrypted session ([`crate::packet`]
//! `Wake`), so the phone only ever wakes computers it has paired with.

/// UDP port magic packets go to by convention ("discard"); cards ignore the port anyway.
pub const WAKE_PORT: u16 = 9;
/// Length of a magic packet.
pub const MAGIC_LEN: usize = 6 + 16 * 6;

/// Whether `mac` can belong to one network card: not all zero, multicast bit clear.
#[must_use]
pub fn is_unicast_mac(mac: &[u8; 6]) -> bool {
    mac.iter().any(|&b| b != 0) && mac[0] & 1 == 0
}

/// The magic packet that wakes the card with address `mac`.
#[must_use]
pub fn magic_packet(mac: &[u8; 6]) -> [u8; MAGIC_LEN] {
    let mut packet = [0xFF; MAGIC_LEN];
    for copy in packet.as_chunks_mut::<6>().0.iter_mut().skip(1) {
        *copy = *mac;
    }
    packet
}

/// Parses "00:1b:63:84:45:e6" or "00-1B-63-84-45-E6" (as stored on the phone).
#[must_use]
pub fn parse_mac(text: &str) -> Option<[u8; 6]> {
    let mut mac = [0u8; 6];
    let mut parts = text.split([':', '-']);
    for byte in &mut mac {
        let part = parts.next()?;
        // from_str_radix alone would accept "+0".
        if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        *byte = u8::from_str_radix(part, 16).ok()?;
    }
    (parts.next().is_none() && is_unicast_mac(&mac)).then_some(mac)
}

/// "00:1b:63:84:45:e6".
#[must_use]
pub fn format_mac(mac: &[u8; 6]) -> String {
    mac.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}
