//! The local-network boundary.

use std::net::IpAddr;

/// True for unicast addresses that can only be on a private network: private and link-local
/// IPv4, shared address space 100.64.0.0/10 (RFC 6598: carrier-grade NAT and private VPN
/// overlays such as Tailscale), unique-local and link-local IPv6 (Tailscale's IPv6 range is
/// unique-local), and loopback (also as IPv4-mapped IPv6). None of these is reachable from the
/// public internet.
#[must_use]
pub fn is_lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            let shared = a == 100 && (b & 0xC0) == 64;
            v4.is_private() || v4.is_link_local() || v4.is_loopback() || shared
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_lan(IpAddr::V4(v4)),
            None => v6.is_unique_local() || v6.is_unicast_link_local() || v6.is_loopback(),
        },
    }
}
