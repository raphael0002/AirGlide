//! Platform-independent companion logic: handshakes, phone approval, motion, clicks and echoes.
//!
//! The socket loop feeds every datagram to [`Server::handle`] and calls [`Server::tick`]
//! regularly; injection goes through [`Desktop`], so this module has no OS dependencies.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use airmouse_core::lan::is_lan;
use airmouse_core::motion::MotionReceiver;
use airmouse_core::packet::{
    Button, Event as InputEvent, MAX_MESSAGE_LEN, Message, PowerAction, Secret, UnlockOutcome,
};
use airmouse_core::reliable::ReliableReceiver;
use airmouse_core::session::{
    MAX_DATAGRAM_LEN, PendingSession, Session, StaticKeypair, receiver_id,
};
use airmouse_core::unlock::Share;

use crate::cursor::{Cursor, Rect};
use crate::jitter::{ArrivalJitter, JitterReport};
use crate::ratelimit::RateLimiter;
use zeroize::Zeroizing;

/// Echo at most this often: enough for latency statistics without doubling traffic.
const ECHO_INTERVAL: Duration = Duration::from_millis(20);
/// Repeat the Wake-on-LAN address with every this many echoes (about every 5 s): it rides
/// unreliable UDP, so the first copy may be lost.
const WAKE_EVERY_ECHOES: u32 = 256;
/// Release held buttons after this much silence so a vanished phone cannot leave one stuck.
const SILENCE_RELEASE: Duration = Duration::from_secs(1);
/// After this much silence the phone counts as gone (app closed, screen off, out of Wi-Fi), so
/// the computer stops saying "connected". Its next packet brings it back.
const GONE_AFTER: Duration = Duration::from_secs(3);
/// How often a connected phone's arrival jitter is reported.
pub const QUALITY_EVERY: Duration = Duration::from_secs(5);
/// How long a pairing QR code stays valid.
pub const PAIRING_WINDOW: Duration = Duration::from_secs(300);
/// Approval prompts one pairing code can trigger, so a leaked code cannot spam the user.
const MAX_PROMPTS_PER_CODE: u32 = 3;
/// Handshakes run X25519 twice: at most 10 at once and 5 per second per source.
const HANDSHAKE_BURST: u32 = 10;
const HANDSHAKE_RATE: u32 = 5;
/// Transport datagrams: a phone sends about 460 per second; allow headroom, cap floods.
const PACKET_BURST: u32 = 2_000;
const PACKET_RATE: u32 = 1_500;
/// Handshakes from all sources together.
const ALL_HANDSHAKE_BURST: u32 = 40;
const ALL_HANDSHAKE_RATE: u32 = 20;
// the global handshake cap is one bucket in the per-source limiter, under this key.
const ANY_SOURCE: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED);

/// Compares pairing tokens in constant time.
fn same_token(a: &[u8; 16], b: &[u8; 16]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A phone the user approved, as kept in secure storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairedPhone {
    /// The phone's static public key.
    pub key: [u8; 32],
    /// Highest handshake clock accepted from it, so replays fail even after a restart.
    pub last_clock: u64,
}

struct PairingCode {
    token: [u8; 16],
    opened: Instant,
    prompts: u32,
}

/// Where input is injected.
pub trait Desktop {
    /// Current OS cursor position in physical pixels.
    fn cursor(&mut self) -> (i32, i32);
    /// The virtual desktop bounds in physical pixels.
    fn bounds(&mut self) -> Rect;
    /// Moves the cursor to an absolute position.
    fn move_to(&mut self, x: i32, y: i32);
    /// Presses or releases a button at the current position.
    fn button(&mut self, button: Button, pressed: bool);
    /// Scrolls by whole wheel units (120 = one notch; +y up, +x right).
    fn wheel(&mut self, dx: i32, dy: i32);
    /// Presses or releases a key given as a USB HID keyboard usage.
    fn key(&mut self, usage: u8, pressed: bool);
    /// Presses or releases a media key given as a USB HID consumer usage.
    fn consumer(&mut self, usage: u16, pressed: bool);
    /// Types text as Unicode characters, independent of the keyboard layout.
    fn text(&mut self, text: &str);
    /// How many injections the OS has refused so far (0 where it never refuses).
    fn blocked(&self) -> u64 {
        0
    }
    /// Locks the session or sleeps the computer (Pro power controls).
    fn power(&mut self, _action: PowerAction) {}
    /// The screen containing `(x, y)`; the whole desktop where screens are unknown.
    fn screen_at(&mut self, _x: i32, _y: i32) -> Rect {
        self.bounds()
    }
    /// Remote Unlock: a fresh challenge from the unlock service. Off wherever the platform has
    /// no unlock service.
    ///
    /// # Errors
    ///
    /// Why there is no challenge ([`UnlockOutcome::Unavailable`] by default).
    fn unlock_challenge(&mut self) -> Result<[u8; 32], UnlockOutcome> {
        Err(UnlockOutcome::Unavailable)
    }
    /// Remote Unlock: hands the phone's approval to the unlock service, which checks the
    /// challenge and the share. `share` is wiped when dropped.
    fn unlock_approve(&mut self, _nonce: &[u8; 32], _share: Share) -> UnlockOutcome {
        UnlockOutcome::Unavailable
    }
    /// Remote Unlock: the phone stored its share for `enrollment`, which may now go live.
    fn enroll_ack(&mut self, _enrollment: [u8; 16]) {}
}

/// Things the UI should know about. None carries input content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A phone that is not approved completed a handshake; ask the user.
    ApprovalNeeded {
        /// The phone's static public key.
        phone: [u8; 32],
        /// Where it connected from.
        from: SocketAddr,
    },
    /// An approved phone connected.
    Connected {
        /// The phone's public key.
        phone: [u8; 32],
        /// Where it connected from.
        from: SocketAddr,
    },
    /// A handshake reused an old clock value: a replay. Ignored.
    ReplayRejected,
    /// The paired-phone list changed; persist [`Server::paired`].
    PairedChanged,
    /// A source exceeded its rate limit; its datagrams are dropped for now.
    RateLimited {
        /// The offending address.
        from: SocketAddr,
    },
    /// Held buttons and keys were released because the phone went silent.
    ReleasedHeldButtons,
    /// How evenly the connected phone's motion packets arrived over the last window.
    LinkQuality(JitterReport),
    /// Presentation mode: show (true) or hide the spotlight around the cursor.
    Spotlight(bool),
    /// A phone answered a Remote Unlock challenge (shown on the computer, logged).
    Unlock {
        /// The phone's public key.
        phone: [u8; 32],
        /// What happened.
        outcome: UnlockOutcome,
    },
    /// The connected phone went quiet: it is no longer in control (until it sends again).
    PhoneGone,
    /// The phone stored its Remote Unlock share.
    Enrolled([u8; 16]),
}

struct Active {
    phone: [u8; 32],
    session: Session,
    from: SocketAddr,
    motion: MotionReceiver,
    wheel: MotionReceiver,
    reliable: ReliableReceiver,
    last_packet: Instant,
    last_echo: Option<Instant>,
    echoes: u32,
    /// Start of the session, the zero of arrival times.
    since: Instant,
    jitter: ArrivalJitter,
    next_quality: Instant,
    /// The last Remote Unlock approval answered: repeated copies get the same answer.
    answered: Option<([u8; 32], UnlockOutcome)>,
    /// [`Event::PhoneGone`] was reported for the current silence.
    gone: bool,
}

/// The companion's state for one listening socket.
pub struct Server {
    identity: StaticKeypair,
    /// Approved phones and the last handshake clock accepted from each.
    paired: HashMap<[u8; 32], u64>,
    denied: HashSet<[u8; 32]>,
    asked: HashSet<[u8; 32]>,
    pairing: Option<PairingCode>,
    handshakes: RateLimiter,
    all_handshakes: RateLimiter,
    packets: RateLimiter,
    active: Option<Active>,
    cursor: Cursor,
    held: Vec<Button>,
    held_keys: Vec<u8>,
    wake: Option<[u8; 6]>,
    /// A Remote Unlock enrollment waiting for the phone to store its share.
    enrollment: Option<([u8; 16], Share)>,
}

impl Server {
    /// Creates a server that knows the phones in `paired` (loaded from secure storage).
    #[must_use]
    pub fn new(identity: StaticKeypair, paired: Vec<PairedPhone>) -> Self {
        Self {
            identity,
            paired: paired.into_iter().map(|p| (p.key, p.last_clock)).collect(),
            denied: HashSet::new(),
            asked: HashSet::new(),
            pairing: None,
            handshakes: RateLimiter::new(HANDSHAKE_BURST, HANDSHAKE_RATE),
            all_handshakes: RateLimiter::new(ALL_HANDSHAKE_BURST, ALL_HANDSHAKE_RATE),
            packets: RateLimiter::new(PACKET_BURST, PACKET_RATE),
            active: None,
            cursor: Cursor::default(),
            held: Vec::new(),
            held_keys: Vec::new(),
            wake: None,
            enrollment: None,
        }
    }

    /// Hands `share` to the connected phone for Remote Unlock `enrollment`, repeated with the
    /// echoes until the phone says it stored it. A newer offer replaces an older one.
    pub fn offer_enrollment(&mut self, enrollment: [u8; 16], share: Share) {
        self.enrollment = Some((enrollment, share));
    }

    /// Stops offering a share (enrollment cancelled on the computer).
    pub fn cancel_enrollment(&mut self) {
        self.enrollment = None;
    }

    /// The network card that can wake this computer, told to connected phones (Wake-on-LAN).
    pub fn set_wake_mac(&mut self, mac: Option<[u8; 6]>) {
        self.wake = mac;
    }

    /// Starts a pairing window at `now` and returns the one-time token for the QR code.
    /// Any previous code stops working.
    ///
    /// # Errors
    ///
    /// When the OS random source fails: no code is opened rather than a guessable one.
    pub fn open_pairing(&mut self, now: Instant) -> Result<[u8; 16], getrandom::Error> {
        let mut token = [0u8; 16];
        self.pairing = None;
        getrandom::fill(&mut token)?;
        self.pairing = Some(PairingCode {
            token,
            opened: now,
            prompts: 0,
        });
        self.asked.clear();
        Ok(token)
    }

    /// Closes the pairing window: the code stops working at once.
    pub fn close_pairing(&mut self) {
        self.pairing = None;
    }

    /// The approved phones, for secure storage.
    #[must_use]
    pub fn paired(&self) -> Vec<PairedPhone> {
        let mut list: Vec<PairedPhone> = self
            .paired
            .iter()
            .map(|(key, last_clock)| PairedPhone {
                key: *key,
                last_clock: *last_clock,
            })
            .collect();
        list.sort_by_key(|p| p.key);
        list
    }

    /// Removes a phone. It must pair again with a new code; its session ends now.
    pub fn forget(&mut self, phone: &[u8; 32], desktop: &mut impl Desktop) {
        self.paired.remove(phone);
        if self.active.as_ref().is_some_and(|a| &a.phone == phone) {
            self.release_held(desktop);
            self.active = None;
        }
    }

    /// The companion's public key, shown to the user to type into the phone.
    #[must_use]
    pub fn public_key(&self) -> &[u8; 32] {
        self.identity.public()
    }

    /// The user allowed this phone. Its next handshake is accepted. Persist [`Server::paired`].
    /// The pairing code is used up: anyone else who saw it must wait for a new one.
    pub fn approve(&mut self, phone: [u8; 32]) {
        self.denied.remove(&phone);
        self.paired.entry(phone).or_insert(0);
        self.pairing = None;
    }

    /// The user refused this phone. It is ignored until restart and never asked about again.
    pub fn deny(&mut self, phone: [u8; 32]) {
        self.paired.remove(&phone);
        self.denied.insert(phone);
    }

    /// Handles one received datagram. Anything not from the LAN, not well-formed, not
    /// authenticated or not from an approved phone is dropped without a reply.
    pub fn handle(
        &mut self,
        datagram: &[u8],
        from: SocketAddr,
        now: Instant,
        desktop: &mut impl Desktop,
        send: &mut impl FnMut(&[u8], SocketAddr),
        emit: &mut impl FnMut(Event),
    ) {
        if !is_lan(from.ip()) {
            return;
        }
        if receiver_id(datagram).is_some() {
            self.transport(datagram, from, now, desktop, send, emit);
            return;
        }
        // Rate-limit before PendingSession::read, which is where the X25519 work happens: per
        // source, and overall so a flood cycling through spoofed addresses is capped too.
        if !self.handshakes.allow(from.ip(), now) || !self.all_handshakes.allow(ANY_SOURCE, now) {
            emit(Event::RateLimited { from });
            return;
        }
        if let Ok(pending) = PendingSession::read(&self.identity, datagram) {
            self.initiation(pending, from, now, desktop, send, emit);
        }
    }

    /// Periodic housekeeping: releases held buttons after the phone goes silent.
    pub fn tick(&mut self, now: Instant, desktop: &mut impl Desktop, emit: &mut impl FnMut(Event)) {
        let silent = self
            .active
            .as_ref()
            .is_some_and(|a| now.duration_since(a.last_packet) >= SILENCE_RELEASE);
        if silent && !(self.held.is_empty() && self.held_keys.is_empty()) {
            self.release_held(desktop);
            emit(Event::ReleasedHeldButtons);
        }
        if let Some(active) = self.active.as_mut()
            && !active.gone
            && now.duration_since(active.last_packet) >= GONE_AFTER
        {
            active.gone = true;
            emit(Event::PhoneGone);
        }
        if let Some(active) = self.active.as_mut()
            && now >= active.next_quality
        {
            active.next_quality = now + QUALITY_EVERY;
            if let Some(report) = active.jitter.take() {
                emit(Event::LinkQuality(report));
            }
        }
    }

    fn initiation(
        &mut self,
        pending: PendingSession,
        from: SocketAddr,
        now: Instant,
        desktop: &mut impl Desktop,
        send: &mut impl FnMut(&[u8], SocketAddr),
        emit: &mut impl FnMut(Event),
    ) {
        let phone = *pending.remote_static();
        if self.denied.contains(&phone) {
            return;
        }
        let Some(&last_clock) = self.paired.get(&phone) else {
            self.request_approval(&pending, phone, from, now, emit);
            return;
        };
        let clock = pending.timestamp_us();
        if clock <= last_clock {
            emit(Event::ReplayRejected);
            return;
        }
        let mut out = [0u8; MAX_DATAGRAM_LEN];
        let Ok((session, len)) = pending.accept(&mut out) else {
            return;
        };
        self.paired.insert(phone, clock);
        emit(Event::PairedChanged);
        if let Some(response) = out.get(..len) {
            send(response, from);
        }
        self.release_held(desktop);
        self.cursor.reset();
        self.active = Some(Active {
            phone,
            session,
            from,
            motion: MotionReceiver::default(),
            wheel: MotionReceiver::default(),
            reliable: ReliableReceiver::default(),
            last_packet: now,
            last_echo: None,
            echoes: 0,
            since: now,
            jitter: ArrivalJitter::default(),
            next_quality: now + QUALITY_EVERY,
            answered: None,
            gone: false,
        });
        emit(Event::Connected { phone, from });
    }

    /// An unknown phone may only ask for approval with the current, unexpired QR token, and
    /// each phone is asked about once. Anything else is dropped silently.
    fn request_approval(
        &mut self,
        pending: &PendingSession,
        phone: [u8; 32],
        from: SocketAddr,
        now: Instant,
        emit: &mut impl FnMut(Event),
    ) {
        let Some(code) = self.pairing.as_mut() else {
            return;
        };
        let valid = now.saturating_duration_since(code.opened) < PAIRING_WINDOW
            && pending
                .pairing_token()
                .is_some_and(|t| same_token(&t, &code.token))
            && code.prompts < MAX_PROMPTS_PER_CODE;
        if valid && self.asked.insert(phone) {
            code.prompts += 1;
            emit(Event::ApprovalNeeded { phone, from });
        }
    }

    fn transport(
        &mut self,
        datagram: &[u8],
        from: SocketAddr,
        now: Instant,
        desktop: &mut impl Desktop,
        send: &mut impl FnMut(&[u8], SocketAddr),
        emit: &mut impl FnMut(Event),
    ) {
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if !self.paired.contains_key(&active.phone) {
            return;
        }
        // Decrypted packets may hold typed text: wiped when dropped.
        let mut plain = Zeroizing::new([0u8; MAX_DATAGRAM_LEN]);
        // Rate-limited only once authentic, so spoofed junk cannot spend the phone's allowance.
        let opened = active.session.open(datagram, &mut *plain).ok();
        let allowed = opened.filter(|_| self.packets.allow(from.ip(), now));
        let Some((nonce, Ok(msg))) = allowed.map(|(n, p)| (n, Message::decode(p))) else {
            return;
        };
        // Authenticated: follow the phone if its address changed (Wi-Fi roaming).
        active.from = from;
        active.last_packet = now;
        if active.gone {
            active.gone = false;
            emit(Event::Connected {
                phone: active.phone,
                from,
            });
        }
        match msg {
            Message::Motion { timestamp_us, x, y } => {
                if let Some(delta) = active.motion.apply(nonce, x, y) {
                    let arrived = now.duration_since(active.since).as_micros();
                    active
                        .jitter
                        .record(timestamp_us, u64::try_from(arrived).unwrap_or(u64::MAX));
                    move_by(&mut self.cursor, desktop, delta);
                }
                let offer =
                    self.enrollment
                        .as_ref()
                        .map(|(enrollment, share)| Message::EnrollShare {
                            enrollment: *enrollment,
                            share: Secret(*share.as_bytes()),
                        });
                echo(active, self.wake, offer, timestamp_us, now, send);
            }
            Message::Reliable { seq, event } => {
                let (deliver, ack) = active.reliable.on_reliable(seq, event);
                match deliver {
                    Some(InputEvent::Button {
                        button,
                        pressed,
                        x,
                        y,
                    }) => {
                        if let Some(delta) = active.motion.apply(nonce, x, y) {
                            move_by(&mut self.cursor, desktop, delta);
                        }
                        desktop.button(button, pressed);
                        self.held.retain(|b| *b != button);
                        if pressed {
                            self.held.push(button);
                        }
                    }
                    Some(InputEvent::Key { usage, pressed }) => {
                        desktop.key(usage, pressed);
                        self.held_keys.retain(|k| *k != usage);
                        if pressed {
                            self.held_keys.push(usage);
                        }
                    }
                    Some(InputEvent::Consumer { usage, pressed }) => {
                        desktop.consumer(usage, pressed);
                    }
                    Some(InputEvent::Text(chunk)) => desktop.text(chunk.as_str()),
                    Some(InputEvent::Recenter) => recenter(&mut self.cursor, desktop),
                    Some(InputEvent::Spotlight { on }) => emit(Event::Spotlight(on)),
                    Some(InputEvent::Power(action)) => {
                        // Nothing stays held while the session locks or sleeps.
                        release(&mut self.held, &mut self.held_keys, desktop);
                        desktop.power(action);
                    }
                    None => {}
                }
                if let Some(seq) = ack {
                    reply(active, Message::Ack { seq }, send);
                }
            }
            Message::Wheel { x, y } => {
                if let Some((dx, dy)) = active.wheel.apply(nonce, x, y)
                    && (dx, dy) != (0, 0)
                {
                    desktop.wheel(dx, dy);
                }
            }
            m @ (Message::UnlockRequest
            | Message::UnlockApproval { .. }
            | Message::EnrollAck { .. }) => {
                remote_unlock(m, active, &mut self.enrollment, desktop, send, emit);
            }
            Message::Echo { .. }
            | Message::Ack { .. }
            | Message::Wake { .. }
            | Message::UnlockChallenge { .. }
            | Message::UnlockResult { .. }
            | Message::EnrollShare { .. } => {}
        }
    }

    fn release_held(&mut self, desktop: &mut impl Desktop) {
        release(&mut self.held, &mut self.held_keys, desktop);
    }
}

fn move_by(cursor: &mut Cursor, desktop: &mut impl Desktop, delta: (i32, i32)) {
    if delta == (0, 0) {
        return;
    }
    let (x, y) = cursor.step(desktop.cursor(), desktop.bounds(), delta);
    desktop.move_to(x, y);
}

/// Puts the cursor in the middle of the screen it is on.
fn recenter(cursor: &mut Cursor, desktop: &mut impl Desktop) {
    let (x, y) = desktop.cursor();
    let screen = desktop.screen_at(x, y);
    desktop.move_to(
        screen.left + screen.width / 2,
        screen.top + screen.height / 2,
    );
    cursor.reset();
}

fn release(held: &mut Vec<Button>, held_keys: &mut Vec<u8>, desktop: &mut impl Desktop) {
    for button in held.drain(..) {
        desktop.button(button, false);
    }
    for usage in held_keys.drain(..) {
        desktop.key(usage, false);
    }
}

/// Remote Unlock messages from the phone: the desktop's unlock service decides; the server only
/// relays and reports.
fn remote_unlock(
    msg: Message,
    active: &mut Active,
    enrollment: &mut Option<([u8; 16], Share)>,
    desktop: &mut impl Desktop,
    send: &mut impl FnMut(&[u8], SocketAddr),
    emit: &mut impl FnMut(Event),
) {
    match msg {
        Message::UnlockRequest => {
            let answer = match desktop.unlock_challenge() {
                Ok(nonce) => Message::UnlockChallenge { nonce },
                Err(outcome) => Message::UnlockResult {
                    nonce: [0; 32],
                    outcome,
                },
            };
            reply(active, answer, send);
        }
        Message::UnlockApproval { nonce, share } => {
            // The phone sends each approval three times. Copies of one already answered get the
            // same answer and never reach the service again.
            if let Some((answered, outcome)) = active.answered
                && answered == nonce
            {
                reply(active, Message::UnlockResult { nonce, outcome }, send);
                return;
            }
            let outcome = desktop.unlock_approve(&nonce, Share::from_bytes(share.0));
            active.answered = Some((nonce, outcome));
            reply(active, Message::UnlockResult { nonce, outcome }, send);
            emit(Event::Unlock {
                phone: active.phone,
                outcome,
            });
        }
        Message::EnrollAck { enrollment: id }
            if enrollment.as_ref().is_some_and(|(e, _)| *e == id) =>
        {
            *enrollment = None;
            desktop.enroll_ack(id);
            emit(Event::Enrolled(id));
        }
        _ => {}
    }
}

/// Echoes a motion timestamp (rate-limited) and, now and then, the Wake-on-LAN address. A
/// Remote Unlock share on `offer` rides along with every echo until the phone stores it.
fn echo(
    active: &mut Active,
    wake: Option<[u8; 6]>,
    offer: Option<Message>,
    timestamp_us: u64,
    now: Instant,
    send: &mut impl FnMut(&[u8], SocketAddr),
) {
    if active
        .last_echo
        .is_some_and(|t| now.duration_since(t) < ECHO_INTERVAL)
    {
        return;
    }
    if let Some(offer) = offer {
        reply(active, offer, send);
    }
    active.last_echo = Some(now);
    reply(active, Message::Echo { timestamp_us }, send);
    if let Some(mac) = wake
        && active.echoes.is_multiple_of(WAKE_EVERY_ECHOES)
    {
        reply(active, Message::Wake { mac }, send);
    }
    active.echoes = active.echoes.wrapping_add(1);
}

fn reply(active: &mut Active, msg: Message, send: &mut impl FnMut(&[u8], SocketAddr)) {
    // May hold a Remote Unlock share: wiped when dropped.
    let mut plain = Zeroizing::new([0u8; MAX_MESSAGE_LEN]);
    let mut frame = [0u8; MAX_DATAGRAM_LEN];
    if let Some(datagram) = msg
        .encode(&mut *plain)
        .ok()
        .and_then(|n| plain.get(..n))
        .and_then(|p| active.session.seal(p, &mut frame).ok())
        .and_then(|(_, len)| frame.get(..len))
    {
        send(datagram, active.from);
    }
}
