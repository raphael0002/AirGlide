//! Choosing the listening address (local network only) and advertising it over mDNS.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

use airmouse_core::lan::is_lan;
use airmouse_core::pairing::fingerprint;
use airmouse_core::session::DEFAULT_PORT;
use mdns_sd::{IfKind, ServiceDaemon, ServiceInfo};

/// The mDNS service phones browse for.
pub const SERVICE_TYPE: &str = "_airmouse._udp.local.";

/// The address of the interface the OS would use to reach other hosts. Connecting a UDP socket
/// sends nothing; TEST-NET-1 (192.0.2.0/24) is never routed to a real host.
#[must_use]
pub fn primary_lan_ip() -> Option<IpAddr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    probe.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    Some(probe.local_addr().ok()?.ip())
}

/// The private-VPN addresses among `addrs`: Tailscale's IPv4 range (100.64.0.0/10) and its
/// IPv6 prefix (`fd7a:115c:a1e0::/48`). The companion also listens there, so a paired phone on the
/// same VPN can connect from anywhere without exposing anything to the internet.
#[must_use]
pub fn vpn_addresses(addrs: &[IpAddr]) -> Vec<IpAddr> {
    addrs
        .iter()
        .copied()
        .filter(|ip| match ip {
            IpAddr::V4(v4) => {
                let [a, b, ..] = v4.octets();
                a == 100 && (b & 0xC0) == 64
            }
            IpAddr::V6(v6) => v6.segments().get(..3) == Some(&[0xfd7a, 0x115c, 0xa1e0][..]),
        })
        .collect()
}

/// This computer's private-VPN addresses (see [`vpn_addresses`]); none if interfaces cannot be read.
#[must_use]
pub fn local_vpn_addresses() -> Vec<IpAddr> {
    let addrs: Vec<IpAddr> = if_addrs::get_if_addrs()
        .map(|list| list.iter().map(if_addrs::Interface::ip).collect())
        .unwrap_or_default();
    vpn_addresses(&addrs)
}

/// Binds a socket on each private-VPN address of this computer (same port as the LAN socket)
/// and hands it to `add`. Addresses that cannot be bound are skipped.
pub fn listen_on_vpn(port: u16, mut add: impl FnMut(UdpSocket)) {
    for ip in local_vpn_addresses() {
        if let Ok(socket) = UdpSocket::bind(SocketAddr::new(ip, port)) {
            add(socket);
        }
    }
}

/// The address to listen on: `requested` (`IP` or `IP:PORT`) or the primary interface, on
/// [`DEFAULT_PORT`] unless a port is given.
///
/// # Errors
///
/// A user-facing reason if the address does not parse, is a wildcard, or is not on the local
/// network: the companion never listens on public or wildcard addresses.
pub fn listen_address(requested: Option<&str>) -> Result<SocketAddr, String> {
    let addr = match requested {
        None => SocketAddr::new(
            primary_lan_ip().ok_or("no network; pass --bind IP[:PORT]")?,
            DEFAULT_PORT,
        ),
        Some(value) => value
            .parse::<SocketAddr>()
            .or_else(|_| {
                value
                    .parse::<IpAddr>()
                    .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
            })
            .map_err(|_| format!("not an IP address: {value}"))?,
    };
    if addr.ip().is_unspecified() || !is_lan(addr.ip()) {
        return Err(format!(
            "{} is not a local-network address; the companion never listens on public or \
             wildcard addresses",
            addr.ip()
        ));
    }
    Ok(addr)
}

/// Advertises the companion on the bound interface only, so phones find it automatically. The
/// TXT record carries a key fingerprint for recognising paired computers; the key itself is still
/// verified by the Noise handshake.
///
/// # Errors
///
/// The mDNS daemon's error, as text.
pub fn advertise(addr: SocketAddr, name: &str, key: &[u8; 32]) -> Result<ServiceDaemon, String> {
    let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS: {e}"))?;
    daemon
        .disable_interface(IfKind::All)
        .and_then(|()| daemon.enable_interface(IfKind::Addr(addr.ip())))
        .map_err(|e| format!("mDNS: {e}"))?;
    let fp = fingerprint(key);
    let txt = [("v", "1"), ("fp", fp.as_str())];
    let info = ServiceInfo::new(
        SERVICE_TYPE,
        name,
        &format!("{name}.local."),
        addr.ip(),
        addr.port(),
        &txt[..],
    )
    .map_err(|e| format!("mDNS: {e}"))?;
    daemon.register(info).map_err(|e| format!("mDNS: {e}"))?;
    Ok(daemon)
}

/// The network card behind `ip` (the address phones connect to), for Wake-on-LAN; `None` for
/// loopback, VPN and virtual interfaces without a hardware address.
#[must_use]
pub fn wake_mac(ip: IpAddr) -> Option<[u8; 6]> {
    let iface = if_addrs::get_if_addrs()
        .ok()?
        .into_iter()
        .find(|i| i.ip() == ip && !i.is_loopback())?;
    crate::platform::mac_address(&iface.name, iface.index)
}
