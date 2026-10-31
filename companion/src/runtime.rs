//! The companion's main loop, shared by the console and the tray app: receives datagrams, drives
//! the [`Server`], runs the front end's [`Command`]s and reports [`Notice`]s back. Front ends never
//! touch the socket or the server directly, so both behave the same.

use std::io::{self, ErrorKind};
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use airmouse_core::packet::UnlockOutcome;
use airmouse_core::pairing::Pairing;
use airmouse_core::session::MAX_DATAGRAM_LEN;
use airmouse_core::unlock::Share;

use crate::jitter::JitterReport;
use crate::server::{Desktop, Event, PairedPhone, Server};

/// How long one receive waits, which bounds how late a command or a tick runs.
const POLL: Duration = Duration::from_millis(20);
/// At most one rate-limit notice per this long, so a flood cannot flood the UI too.
const RATE_NOTICE_EVERY: Duration = Duration::from_secs(10);
/// Datagrams waiting between the receive threads and the loop; beyond this they are dropped
/// (only a flood fills it, and the rate limiter drops floods anyway).
const QUEUE: usize = 512;

/// One received datagram, copied out of its socket's buffer (no heap allocation per packet).
struct Datagram {
    socket: usize,
    from: SocketAddr,
    len: usize,
    bytes: [u8; MAX_DATAGRAM_LEN],
}

/// Blocks on one socket and forwards what it receives until `stop` is set.
fn receive(
    index: usize,
    socket: &UdpSocket,
    out: &SyncSender<Result<Datagram, String>>,
    stop: &AtomicBool,
) {
    // Same priority as the loop: under load a datagram must not wait for this thread's turn.
    crate::platform::raise_thread_priority();
    let mut bytes = [0u8; MAX_DATAGRAM_LEN];
    while !stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut bytes) {
            Ok((len, from)) => {
                // Full queue: drop, like a lost UDP packet.
                let _ = out.try_send(Ok(Datagram {
                    socket: index,
                    from,
                    len,
                    bytes,
                }));
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            // Windows reports ICMP "port unreachable" for an earlier send as a receive error
            // (WSAECONNRESET) on UDP sockets; it is not fatal.
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
            Err(e) => {
                let _ = out.send(Err(format!("receive failed: {e}")));
                return;
            }
        }
    }
}

/// Stops the receive threads when the loop ends, however it ends.
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What a front end asks the companion to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Show a fresh pairing QR code (valid for [`crate::server::PAIRING_WINDOW`]).
    OpenPairing,
    /// The user closed the pairing code; it stops working.
    ClosePairing,
    /// The user allowed this phone.
    Approve([u8; 32]),
    /// The user refused this phone.
    Deny([u8; 32]),
    /// Remove a paired phone; it must scan a new code to connect again.
    Forget([u8; 32]),
    /// Remote Unlock enrollment: hand this share to the connected phone until it stores it.
    OfferEnrollment([u8; 16], Share),
    /// Stop offering an enrollment share.
    CancelEnrollment,
    /// Leave the loop.
    Stop,
}

/// What the front end should show. None carries input content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// A pairing code to show as a QR code (an `airmouse://pair` URI).
    PairingCode {
        /// The URI to encode.
        uri: String,
    },
    /// A phone scanned the code; ask the user, then send [`Command::Approve`] or [`Command::Deny`].
    ApprovalNeeded {
        /// The phone's public key.
        phone: [u8; 32],
        /// Where it connected from.
        from: SocketAddr,
    },
    /// A paired phone connected.
    Connected {
        /// The phone's public key.
        phone: [u8; 32],
        /// Where it connected from.
        from: SocketAddr,
    },
    /// The connected phone went quiet.
    PhoneGone,
    /// The paired phones, sent at start and whenever the list changes.
    Paired(Vec<[u8; 32]>),
    /// Someone keeps sending handshakes; they are being dropped.
    RateLimited {
        /// The offending address.
        from: SocketAddr,
    },
    /// A replayed handshake was ignored.
    ReplayRejected,
    /// The phone went quiet while holding buttons or keys; they were released.
    ReleasedHeldButtons,
    /// The OS refused injected input (on Windows: an elevated window has focus).
    InjectionBlocked,
    /// Saving the paired phones to secure storage failed.
    SaveFailed(String),
    /// No pairing code could be made: the system's random source failed.
    PairingFailed,
    /// How evenly the connected phone's packets arrive (every few seconds while it moves).
    LinkQuality(JitterReport),
    /// Presentation mode: show (true) or hide the spotlight around the cursor.
    Spotlight(bool),
    /// A phone answered a Remote Unlock challenge.
    Unlock {
        /// The phone's public key.
        phone: [u8; 32],
        /// What happened.
        outcome: UnlockOutcome,
    },
    /// The phone stored its Remote Unlock share for this enrollment.
    Enrolled([u8; 16]),
}

/// One listening companion: its local-network socket, plus any private-VPN ones.
pub struct Companion {
    sockets: Vec<Arc<UdpSocket>>,
    server: Server,
    name: String,
    addr: SocketAddr,
    remote: Option<SocketAddr>,
}

impl Companion {
    /// Wraps a socket already bound to a local-network address.
    ///
    /// # Errors
    ///
    /// The socket's error if its address or timeout cannot be read or set.
    pub fn new(socket: UdpSocket, mut server: Server, name: String) -> io::Result<Self> {
        socket.set_read_timeout(Some(POLL))?;
        let addr = socket.local_addr()?;
        server.set_wake_mac(crate::net::wake_mac(addr.ip()));
        Ok(Self {
            sockets: vec![Arc::new(socket)],
            server,
            name,
            addr,
            remote: None,
        })
    }

    /// Also listens on a socket bound to a private-VPN address (for example Tailscale), so paired
    /// phones on the same VPN reach this computer from anywhere. The first one is advertised in
    /// pairing codes.
    ///
    /// # Errors
    ///
    /// The socket's error if its address or timeout cannot be read or set.
    pub fn add_remote(&mut self, socket: UdpSocket) -> io::Result<()> {
        socket.set_read_timeout(Some(POLL))?;
        let addr = socket.local_addr()?;
        self.remote.get_or_insert(addr);
        self.sockets.push(Arc::new(socket));
        Ok(())
    }

    /// The private-VPN address advertised in pairing codes, if any.
    #[must_use]
    pub fn remote_addr(&self) -> Option<SocketAddr> {
        self.remote
    }

    /// Where it listens.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The companion's public key (what phones pin when pairing).
    #[must_use]
    pub fn public_key(&self) -> &[u8; 32] {
        self.server.public_key()
    }

    /// Runs until [`Command::Stop`] or until every command sender is gone. `persist` stores the
    /// paired phones whenever they change.
    ///
    /// # Errors
    ///
    /// A receive error the socket cannot recover from.
    pub fn run(
        &mut self,
        desktop: &mut impl Desktop,
        commands: &Receiver<Command>,
        notify: &mut impl FnMut(Notice),
        persist: &mut impl FnMut(&[PairedPhone]) -> Result<(), String>,
    ) -> Result<(), String> {
        notify(Notice::Paired(self.paired_keys()));
        let mut blocked = desktop.blocked();
        let mut last_rate_notice: Option<Instant> = None;
        let stop = Arc::new(AtomicBool::new(false));
        let _stop = StopOnDrop(Arc::clone(&stop));
        let (tx, rx) = sync_channel(QUEUE);
        for (index, socket) in self.sockets.iter().enumerate() {
            let (socket, tx, stop) = (Arc::clone(socket), tx.clone(), Arc::clone(&stop));
            thread::Builder::new()
                .name(format!("airmouse-rx-{index}"))
                .spawn(move || receive(index, &socket, &tx, &stop))
                .map_err(|e| format!("cannot start the receiver: {e}"))?;
        }
        drop(tx);
        loop {
            let received = match rx.recv_timeout(POLL) {
                Ok(Ok(datagram)) => Some(datagram),
                Ok(Err(e)) => return Err(e),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Err("all receivers stopped".into()),
            };
            let now = Instant::now();
            let mut changed = false;
            // Replies leave through the socket the datagram arrived on.
            let socket = self.sockets.get(received.as_ref().map_or(0, |d| d.socket));
            let mut send = |data: &[u8], to: SocketAddr| {
                if let Some(socket) = socket {
                    let _ = socket.send_to(data, to);
                }
            };
            let mut emit = |event: Event| match event {
                Event::PairedChanged => changed = true,
                Event::RateLimited { from } => {
                    if last_rate_notice.is_none_or(|t| now.duration_since(t) > RATE_NOTICE_EVERY) {
                        last_rate_notice = Some(now);
                        notify(Notice::RateLimited { from });
                    }
                }
                Event::ApprovalNeeded { phone, from } => {
                    notify(Notice::ApprovalNeeded { phone, from });
                }
                Event::Connected { phone, from } => notify(Notice::Connected { phone, from }),
                Event::PhoneGone => notify(Notice::PhoneGone),
                Event::ReplayRejected => notify(Notice::ReplayRejected),
                Event::ReleasedHeldButtons => notify(Notice::ReleasedHeldButtons),
                Event::LinkQuality(report) => notify(Notice::LinkQuality(report)),
                Event::Spotlight(on) => notify(Notice::Spotlight(on)),
                Event::Unlock { phone, outcome } => notify(Notice::Unlock { phone, outcome }),
                Event::Enrolled(enrollment) => notify(Notice::Enrolled(enrollment)),
            };
            if let Some(d) = &received
                && let Some(datagram) = d.bytes.get(..d.len)
            {
                self.server
                    .handle(datagram, d.from, now, desktop, &mut send, &mut emit);
            }
            self.server.tick(now, desktop, &mut emit);
            if changed {
                self.save(notify, persist, false);
            }
            loop {
                match commands.try_recv() {
                    Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return Ok(()),
                    Ok(command) => self.command(command, now, desktop, notify, persist),
                    Err(TryRecvError::Empty) => break,
                }
            }
            if desktop.blocked() > blocked {
                blocked = desktop.blocked();
                notify(Notice::InjectionBlocked);
            }
        }
    }

    fn command(
        &mut self,
        command: Command,
        now: Instant,
        desktop: &mut impl Desktop,
        notify: &mut impl FnMut(Notice),
        persist: &mut impl FnMut(&[PairedPhone]) -> Result<(), String>,
    ) {
        match command {
            Command::OpenPairing => {
                let Ok(token) = self.server.open_pairing(now) else {
                    notify(Notice::PairingFailed);
                    return;
                };
                let uri = Pairing {
                    host: self.addr.ip(),
                    port: self.addr.port(),
                    key: *self.server.public_key(),
                    token,
                    name: self.name.clone(),
                    remote: self.remote.map(|a| a.ip()),
                }
                .to_uri();
                notify(Notice::PairingCode { uri });
            }
            Command::ClosePairing => self.server.close_pairing(),
            Command::Approve(phone) => {
                self.server.approve(phone);
                self.save(notify, persist, true);
            }
            Command::Deny(phone) => self.server.deny(phone),
            Command::Forget(phone) => {
                self.server.forget(&phone, desktop);
                self.save(notify, persist, true);
            }
            Command::OfferEnrollment(enrollment, share) => {
                self.server.offer_enrollment(enrollment, share);
            }
            Command::CancelEnrollment => self.server.cancel_enrollment(),
            Command::Stop => {}
        }
    }

    /// Persists the paired phones; `list_changed` also tells the front end the new list (a
    /// reconnect only moves a phone's clock forward).
    fn save(
        &self,
        notify: &mut impl FnMut(Notice),
        persist: &mut impl FnMut(&[PairedPhone]) -> Result<(), String>,
        list_changed: bool,
    ) {
        if let Err(e) = persist(&self.server.paired()) {
            notify(Notice::SaveFailed(e));
        }
        if list_changed {
            notify(Notice::Paired(self.paired_keys()));
        }
    }

    fn paired_keys(&self) -> Vec<[u8; 32]> {
        self.server.paired().iter().map(|p| p.key).collect()
    }
}
