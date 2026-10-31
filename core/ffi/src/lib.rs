//! `UniFFI` surface for the phone apps: the air pointer plus its encrypted UDP link.
//!
//! The platform calls [`AirLink`] from its sensor thread with primitive arguments only, so no
//! buffers cross the FFI boundary per sample; packets are built in stack buffers and sent from
//! Rust. A background thread receives acknowledgements for the reliable click channel.
//!
//! `UniFFI`'s generated glue contains `unsafe` FFI code expanded from the `uniffi` macros; this
//! crate's own code contains none (the workspace `forbid(unsafe_code)` applies to it).

uniffi::setup_scaffolding!();

use std::fmt::{self, Write as _};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use airmouse_core::lan::is_lan;
use airmouse_core::laser::{LaserPointer, Quat};
use airmouse_core::latency::LatencyStats;
use airmouse_core::packet::{
    Button, Event, MAX_MESSAGE_LEN, Message, Secret, TextChunk, UnlockOutcome,
};
use airmouse_core::pairing::{Pairing, fingerprint, hex, unhex};
use airmouse_core::pointer::{AirPointer, PointerConfig, to_fixed};
use airmouse_core::reliable::ReliableSender;
use airmouse_core::session::{DEFAULT_PORT, Initiator, MAX_DATAGRAM_LEN, Session, StaticKeypair};
use airmouse_core::vec3::Vec3;
use airmouse_core::wake::{format_mac, magic_packet, parse_mac};
use socket2::{Domain, Protocol, Socket, Type};
use zeroize::Zeroizing;

const HANDSHAKE_ATTEMPTS: u32 = 4;
const HANDSHAKE_WAIT: Duration = Duration::from_millis(400);
/// The receive thread wakes at least this often, to send heartbeats and retransmits.
const RECEIVE_POLL: Duration = Duration::from_millis(20);
/// While nothing moves, the pointer counters go out this often (20 Hz) instead of with every
/// gyro sample (~400 Hz): the computer still sees the phone, the round trip stays measured, and
/// Wi-Fi idles between packets. Any change goes out at once.
const HEARTBEAT_US: u64 = 50_000;
/// Unacknowledged clicks and keys go again every 5 ms:
/// Wi-Fi loses packets in bursts, so both first copies often vanish together. The receiver
/// applies each sequence number once, so early repeats cost a few bytes, never a double click.
const RETRANSMIT_US: u64 = 5_000;
/// DSCP Expedited Forwarding (46) in the upper six bits of the TOS / traffic-class byte.
const DSCP_EF: u32 = 46 << 2;
/// Recording cap: about 8 minutes at 400 Hz, ~13 MB.
const MAX_RECORDING: u32 = 200_000;
const MAX_DEVICE_NAME: usize = 64;

/// Why a link operation failed. Carries no data, so nothing sensitive reaches logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Error)]
pub enum LinkError {
    /// The host is not an IP address literal, or the port is 0.
    InvalidAddress,
    /// The companion key is not 64 hexadecimal characters.
    InvalidKey,
    /// The scanned code is not an AirGlide pairing code.
    InvalidPairingCode,
    /// The network refused the connection (no companion at that address, or no route).
    Unreachable,
    /// The companion did not answer the handshake.
    Timeout,
    /// The OS random source or the cryptography failed.
    Internal,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidAddress => "invalid address",
            Self::InvalidKey => "invalid companion key",
            Self::InvalidPairingCode => "not an AirGlide pairing code",
            Self::Unreachable => "companion unreachable",
            Self::Timeout => "companion did not answer",
            Self::Internal => "internal error",
        })
    }
}

impl std::error::Error for LinkError {}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MouseButton {
    /// Primary button.
    Left,
    /// Secondary button.
    Right,
    /// Middle button.
    Middle,
}

/// Power controls for the computer (Pro).
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PowerAction {
    /// Lock the computer's session.
    Lock,
    /// Put the computer to sleep.
    Sleep,
}

impl From<PowerAction> for airmouse_core::packet::PowerAction {
    fn from(a: PowerAction) -> Self {
        match a {
            PowerAction::Lock => Self::Lock,
            PowerAction::Sleep => Self::Sleep,
        }
    }
}

impl From<MouseButton> for Button {
    fn from(b: MouseButton) -> Self {
        match b {
            MouseButton::Left => Self::Left,
            MouseButton::Right => Self::Right,
            MouseButton::Middle => Self::Middle,
        }
    }
}

/// The computer's answer to a Remote Unlock request or approval.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum UnlockStatus {
    /// The computer unlocked.
    Unlocked,
    /// Too many failures: off until the user signs in on the computer.
    Disabled,
    /// The challenge expired or was used: ask again.
    Stale,
    /// The phone's share did not match (counts toward the failure limit).
    WrongShare,
    /// Remote Unlock is not set up, paused or blocked by policy on the computer.
    Unavailable,
    /// Windows refused the stored password: set Remote Unlock up again on the computer.
    PasswordRejected,
}

impl From<UnlockOutcome> for UnlockStatus {
    fn from(o: UnlockOutcome) -> Self {
        match o {
            UnlockOutcome::Unlocked => Self::Unlocked,
            UnlockOutcome::Disabled => Self::Disabled,
            UnlockOutcome::Stale => Self::Stale,
            UnlockOutcome::WrongShare => Self::WrongShare,
            UnlockOutcome::Unavailable => Self::Unavailable,
            UnlockOutcome::PasswordRejected => Self::PasswordRejected,
        }
    }
}

/// A Remote Unlock share offered at enrollment.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct EnrollmentOffer {
    /// Enrollment id (16 bytes), echoed back by [`AirLink::ack_enrollment`].
    pub enrollment: Vec<u8>,
    /// The phone's key share (32 bytes). Secret: seal it and wipe this copy.
    pub share: Vec<u8>,
}

impl fmt::Debug for EnrollmentOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EnrollmentOffer")
            .field("enrollment", &self.enrollment)
            .field("share", &"<redacted>")
            .finish()
    }
}

/// Snapshot of the link for the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LinkStats {
    /// A session with a companion is established.
    pub connected: bool,
    /// Datagrams sent in this session.
    pub packets_sent: u64,
    /// Datagrams the OS refused to send in this session.
    pub send_errors: u64,
    /// Clicks waiting for the companion's acknowledgement.
    pub unacked_events: u32,
    /// Samples in the trace being recorded.
    pub recorded_samples: u32,
    /// Round trips measured in this session (the companion echoes about every 20 ms).
    pub rtt_samples: u32,
    /// Latest round trip (µs), 0 before the first echo.
    pub rtt_last_us: u32,
    /// Median round trip (µs, 0.1 ms resolution), 0 before the first echo.
    pub rtt_p50_us: u32,
    /// 95th-percentile round trip (µs).
    pub rtt_p95_us: u32,
    /// 99th-percentile round trip (µs).
    pub rtt_p99_us: u32,
    /// Milliseconds since the last echo (or since connecting), for "no reply" warnings.
    pub ms_since_echo: u32,
}

#[derive(Clone, Copy)]
struct TraceRow {
    t_us: u64,
    gyro: Vec3,
    gravity: Vec3,
    clutch: bool,
}

struct Connection {
    socket: Arc<UdpSocket>,
    session: Session,
    reliable: ReliableSender,
    packets_sent: u64,
    send_errors: u64,
    rtt: LatencyStats,
    /// Link-clock µs of the last echo, or of connecting.
    last_echo_us: u64,
    /// The companion's network card for Wake-on-LAN, once it says.
    wake: Option<[u8; 6]>,
    /// Remote Unlock: the challenge to approve, the first answer, and the share on offer.
    unlock_challenge: Option<[u8; 32]>,
    unlock_result: Option<UnlockStatus>,
    enroll_offer: Option<([u8; 16], Zeroizing<[u8; 32]>)>,
    /// The enrollment already stored: repeated offers of it are ignored.
    enroll_acked: Option<[u8; 16]>,
    /// Link-clock µs and counters of the last motion packet sent.
    last_motion_us: u64,
    last_counters: Option<(i32, i32)>,
}

impl Connection {
    /// Encrypts and sends one message. Stack buffers only.
    fn send(&mut self, msg: Message) {
        // May hold a Remote Unlock share: wiped when dropped.
        let mut plain = Zeroizing::new([0u8; MAX_MESSAGE_LEN]);
        let mut frame = [0u8; MAX_DATAGRAM_LEN];
        let sent = msg
            .encode(&mut *plain)
            .ok()
            .and_then(|n| plain.get(..n))
            .and_then(|p| self.session.seal(p, &mut frame).ok())
            .and_then(|(_, len)| frame.get(..len))
            .is_some_and(|d| self.socket.send(d).is_ok());
        if sent {
            self.packets_sent += 1;
        } else {
            self.send_errors += 1;
        }
    }

    /// Sends the pointer counters when they changed, or as a heartbeat when [`HEARTBEAT_US`] passed.
    fn motion(&mut self, now_us: u64, x: i32, y: i32) {
        let due = now_us.saturating_sub(self.last_motion_us) >= HEARTBEAT_US;
        if self.last_counters == Some((x, y)) && !due {
            return;
        }
        self.send(Message::Motion {
            timestamp_us: now_us,
            x,
            y,
        });
        self.last_motion_us = now_us;
        self.last_counters = Some((x, y));
    }

    /// Sends reliable events that are new or due for retransmission.
    fn flush_reliable(&mut self, now_us: u64) {
        while let Some(msg) = self.reliable.poll(now_us) {
            self.send(msg);
        }
    }
}

struct State {
    pointer: AirPointer,
    /// Absolute pointing (Pro): orientation sets the cursor instead of the gyro rate.
    laser: Option<Laser>,
    /// Sensor clock minus this link's clock (µs), from the latest gyro sample or click. The
    /// pointer runs on the sensor clock; touch and laser moves are stamped with it too.
    sensor_offset_us: Option<i64>,
    /// Cumulative wheel counters (wheel units; 120 = one notch).
    wheel: (f64, f64),
    gravity: Vec3,
    connection: Option<Connection>,
    recording: Option<(Vec<TraceRow>, usize)>,
    /// False while the app is hidden: no heartbeat, so the computer sees the phone go quiet.
    present: bool,
}

/// Laser mode: the pointer follows the orientation; deltas between targets go through
/// [`AirPointer::add_offset`], so counters stay continuous and click rewind still works.
struct Laser {
    pointer: LaserPointer,
    /// The previous target, in pixels from the screen centre.
    last: Option<(f64, f64)>,
}

struct ReceiverThread {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

/// The phone side: turns sensor samples into pointer motion and streams it to a companion.
#[derive(uniffi::Object)]
pub struct AirLink {
    /// Per-process identity. Phase 4 replaces it with a key held in platform secure storage.
    identity: StaticKeypair,
    epoch: Instant,
    state: Arc<Mutex<State>>,
    receiver: Mutex<Option<ReceiverThread>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sensor clock minus link clock, both in µs.
fn clock_offset(sensor_us: u64, link_us: u64) -> Option<i64> {
    i64::try_from(i128::from(sensor_us) - i128::from(link_us)).ok()
}

/// The sensor-clock time matching `link_us`, or `link_us` before any sensor sample or click
/// (then no click freeze is pending, so the clock does not matter).
fn sensor_time(s: &State, link_us: u64) -> u64 {
    s.sensor_offset_us
        .map_or(link_us, |offset| link_us.saturating_add_signed(offset))
}

fn sensor_us(timestamp_ns: i64) -> Option<u64> {
    u64::try_from(timestamp_ns).ok().map(|ns| ns / 1_000)
}

#[uniffi::export]
impl AirLink {
    /// Creates an unconnected link with a fresh identity key that lasts for this process.
    ///
    /// # Errors
    ///
    /// [`LinkError::Internal`] if the OS random source fails.
    #[uniffi::constructor]
    pub fn create() -> Result<Arc<Self>, LinkError> {
        Ok(Self::with_identity(
            StaticKeypair::generate().map_err(|_| LinkError::Internal)?,
        ))
    }

    /// Creates an unconnected link with a stored identity: a private key from
    /// [`generate_identity`], kept in the platform's secure storage.
    ///
    /// # Errors
    ///
    /// [`LinkError::Internal`] unless `private_key` is 32 bytes.
    #[uniffi::constructor]
    #[allow(clippy::needless_pass_by_value)] // UniFFI lifts byte arrays as owned values.
    pub fn create_with_identity(private_key: Vec<u8>) -> Result<Arc<Self>, LinkError> {
        let private_key = Zeroizing::new(private_key);
        let identity =
            StaticKeypair::from_private(&private_key).map_err(|_| LinkError::Internal)?;
        Ok(Self::with_identity(identity))
    }

    /// This phone's public key, in hex.
    #[must_use]
    pub fn public_key_hex(&self) -> String {
        hex(self.identity.public())
    }

    /// Connects to the companion at `host:port` whose static public key is `companion_key_hex`.
    /// Blocks for up to about 1.6 s; call it off the UI and sensor threads. Replaces any
    /// existing connection.
    ///
    /// # Errors
    ///
    /// [`LinkError::InvalidAddress`] unless `host` is a local-network IP literal and `port` is
    /// non-zero; [`LinkError::InvalidKey`] unless the key is 64 hex characters (and the token,
    /// if any, 32); [`LinkError::Unreachable`] or [`LinkError::Timeout`] if no companion
    /// answers with that key. An unpaired phone also times out until the user approves it on
    /// the computer.
    #[allow(clippy::needless_pass_by_value)] // UniFFI lifts strings as owned values.
    pub fn connect(
        &self,
        host: String,
        port: u16,
        companion_key_hex: String,
        pairing_token_hex: Option<String>,
    ) -> Result<(), LinkError> {
        let ip: IpAddr = host.trim().parse().map_err(|_| LinkError::InvalidAddress)?;
        if port == 0 || !is_lan(ip) {
            return Err(LinkError::InvalidAddress);
        }
        let key: [u8; 32] = unhex(companion_key_hex.trim()).map_err(|_| LinkError::InvalidKey)?;
        let token: Option<[u8; 16]> = pairing_token_hex
            .map(|t| unhex(t.trim()))
            .transpose()
            .map_err(|_| LinkError::InvalidKey)?;
        self.disconnect();

        let socket = open_socket(SocketAddr::new(ip, port))?;
        let session = handshake(&self.identity, &key, token.as_ref(), &socket)?;
        socket
            .set_read_timeout(Some(RECEIVE_POLL))
            .map_err(|_| LinkError::Internal)?;
        let socket = Arc::new(socket);
        let mut state = lock(&self.state);
        let wheel_baseline = Message::Wheel {
            x: to_fixed(state.wheel.0),
            y: to_fixed(state.wheel.1),
        };
        state.connection = Some(Connection {
            socket: Arc::clone(&socket),
            session,
            reliable: ReliableSender::new(RETRANSMIT_US),
            packets_sent: 0,
            send_errors: 0,
            rtt: LatencyStats::default(),
            last_echo_us: self.now_us(),
            wake: None,
            unlock_challenge: None,
            unlock_result: None,
            enroll_offer: None,
            enroll_acked: None,
            last_motion_us: 0,
            last_counters: None,
        });
        // The companion measures scrolling from the first wheel counters it sees.
        if let Some(c) = state.connection.as_mut() {
            c.send(wheel_baseline);
        }
        drop(state);
        let stop = Arc::new(AtomicBool::new(false));
        let epoch = self.epoch;
        let handle = spawn_receiver(socket, Arc::clone(&self.state), Arc::clone(&stop), epoch);
        *lock(&self.receiver) = Some(ReceiverThread { stop, handle });
        Ok(())
    }

    /// Ends the session. Pending clicks are dropped.
    pub fn disconnect(&self) {
        if let Some(r) = lock(&self.receiver).take() {
            r.stop.store(true, Ordering::Relaxed);
            let _ = r.handle.join();
        }
        lock(&self.state).connection = None;
    }

    /// Latest gravity reading (m/s², device frame, pointing away from the earth).
    pub fn on_gravity(&self, x: f32, y: f32, z: f32) {
        let gravity = Vec3::new(f64::from(x), f64::from(y), f64::from(z));
        let mut state = lock(&self.state);
        state.gravity = gravity;
        state.pointer.on_gravity(gravity);
    }

    /// One gyro sample (rad/s) with its sensor timestamp (ns, `elapsedRealtimeNanos` base).
    /// The cursor moves only while `clutch` is held. Sends one motion packet when connected,
    /// stamped with this link's send clock so the companion's echo yields the round trip.
    pub fn on_gyro(&self, timestamp_ns: i64, x: f32, y: f32, z: f32, clutch: bool) {
        let Some(t_us) = sensor_us(timestamp_ns) else {
            return;
        };
        let gyro = Vec3::new(f64::from(x), f64::from(y), f64::from(z));
        let now_us = self.now_us();
        let mut guard = lock(&self.state);
        let s = &mut *guard;
        s.sensor_offset_us = clock_offset(t_us, now_us);
        if let Some((rows, cap)) = s.recording.as_mut()
            && rows.len() < *cap
        {
            rows.push(TraceRow {
                t_us,
                gyro,
                gravity: s.gravity,
                clutch,
            });
        }
        match s.laser.as_mut() {
            Some(laser) => {
                laser.pointer.on_gyro(t_us, gyro);
                s.pointer.on_gyro(t_us, gyro, false);
            }
            None => {
                s.pointer.on_gyro(t_us, gyro, clutch);
            }
        }
        let (x, y) = s.pointer.counters();
        if let Some(c) = s.connection.as_mut() {
            c.motion(now_us, x, y);
            c.flush_reliable(now_us);
        }
    }

    /// The finger touched a click zone at `timestamp_ns` (sensor clock). The click lands where
    /// the pointer was just before the touch jolted the phone, and the pointer freezes briefly.
    pub fn press(&self, button: MouseButton, timestamp_ns: i64) {
        let Some(t_us) = sensor_us(timestamp_ns) else {
            return;
        };
        let now_us = self.now_us();
        let mut s = lock(&self.state);
        s.sensor_offset_us = clock_offset(t_us, now_us);
        s.pointer.click(t_us);
        let (x, y) = s.pointer.counters();
        self.queue(&mut s, button, true, x, y);
    }

    /// The finger left the click zone.
    pub fn release(&self, button: MouseButton) {
        let mut s = lock(&self.state);
        let (x, y) = s.pointer.counters();
        self.queue(&mut s, button, false, x, y);
    }

    /// Touchpad movement in pixels. Sent at once, like a gyro sample.
    pub fn touch_move(&self, dx: f32, dy: f32) {
        let t_us = self.now_us();
        let mut s = lock(&self.state);
        let sensor_t = sensor_time(&s, t_us);
        s.pointer.add_offset(sensor_t, f64::from(dx), f64::from(dy));
        let (x, y) = s.pointer.counters();
        if let Some(c) = s.connection.as_mut() {
            c.motion(t_us, x, y);
        }
    }

    /// Switches absolute laser pointing on or off. Turning it on makes the current direction the
    /// screen centre.
    pub fn set_laser_mode(&self, enabled: bool) {
        lock(&self.state).laser = enabled.then(|| Laser {
            pointer: LaserPointer::default(),
            last: None,
        });
    }

    /// How far the phone turns from the centre to the screen edge in laser mode (5-60 degrees).
    pub fn set_laser_reach(&self, degrees: f64) {
        if let Some(laser) = lock(&self.state).laser.as_mut() {
            laser.pointer.set_reach_deg(degrees);
        }
    }

    /// One game rotation vector sample (Android `values[0..4]`: x, y, z, w) with its sensor
    /// timestamp (ns). In laser mode the pointer follows it while `clutch` is held; motion is sent
    /// with the next gyro sample.
    #[allow(clippy::many_single_char_names)] // x, y, z, w are the quaternion's own names.
    pub fn on_rotation_vector(
        &self,
        timestamp_ns: i64,
        x: f32,
        y: f32,
        z: f32,
        w: f32,
        clutch: bool,
    ) {
        let Some(t_us) = sensor_us(timestamp_ns) else {
            return;
        };
        let mut guard = lock(&self.state);
        let s = &mut *guard;
        let Some(laser) = s.laser.as_mut() else {
            return;
        };
        let q = Quat::new(f64::from(w), f64::from(x), f64::from(y), f64::from(z));
        let Some(target) = laser.pointer.on_rotation(t_us, q) else {
            return;
        };
        if clutch && let Some(last) = laser.last {
            s.pointer
                .add_offset(t_us, target.0 - last.0, target.1 - last.1);
        }
        laser.last = Some(target);
    }

    /// Laser mode: the companion puts the cursor mid-screen and the current direction becomes
    /// the centre.
    pub fn recenter(&self) {
        {
            let mut s = lock(&self.state);
            if let Some(laser) = s.laser.as_mut() {
                laser.pointer.recenter();
                laser.last = None;
            }
        }
        self.queue_event(Event::Recenter);
    }

    /// Presentation mode: shows or hides the spotlight the companion draws around the cursor.
    pub fn spotlight(&self, on: bool) {
        self.queue_event(Event::Spotlight { on });
    }

    /// Locks the computer or puts it to sleep.
    pub fn power(&self, action: PowerAction) {
        self.queue_event(Event::Power(action.into()));
    }

    /// Scrolls by wheel units (120 = one notch; +dy up, +dx right). Cumulative, so a lost
    /// packet only delays, never drops, the scroll.
    pub fn scroll(&self, dx: f32, dy: f32) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        let mut s = lock(&self.state);
        s.wheel.0 += f64::from(dx);
        s.wheel.1 += f64::from(dy);
        let (x, y) = (to_fixed(s.wheel.0), to_fixed(s.wheel.1));
        if let Some(c) = s.connection.as_mut() {
            c.send(Message::Wheel { x, y });
        }
    }

    /// Presses or releases a key (USB HID keyboard usage 0x04–0xE7).
    pub fn key(&self, usage: u8, pressed: bool) {
        if (0x04..=0xE7).contains(&usage) {
            self.queue_event(Event::Key { usage, pressed });
        }
    }

    /// Presses or releases a media key (USB HID consumer usage).
    pub fn consumer(&self, usage: u16, pressed: bool) {
        if (1..=0x3FF).contains(&usage) {
            self.queue_event(Event::Consumer { usage, pressed });
        }
    }

    /// Types text (keyboard or voice dictation). Never logged or stored.
    #[allow(clippy::needless_pass_by_value)] // UniFFI lifts strings as owned values.
    pub fn type_text(&self, text: String) {
        for chunk in TextChunk::split(&text) {
            self.queue_event(Event::Text(chunk));
        }
    }

    /// The app went to the background (false) or came back (true). While away the phone sends
    /// no heartbeat: the radio rests, and the computer sees it gone and releases anything held.
    pub fn set_present(&self, present: bool) {
        lock(&self.state).present = present;
    }

    /// Pointer feel from 0 (steadiest) to 1 (snappiest).
    pub fn set_snappiness(&self, snappiness: f64) {
        lock(&self.state).pointer.set_snappiness(snappiness);
    }

    /// Soft-deadzone floor in °/s, from calibration.
    pub fn set_noise_floor_dps(&self, floor: f64) {
        lock(&self.state).pointer.set_noise_floor_dps(floor);
    }

    /// Gyro noise measured while the phone lay still (°/s), or a negative value if it has not
    /// been still for half a second yet.
    #[must_use]
    pub fn measured_noise_dps(&self) -> f64 {
        lock(&self.state)
            .pointer
            .measured_noise_dps()
            .unwrap_or(-1.0)
    }

    /// The pointer's output counters (Q24.8, wrapping) packed as `x << 32 | y`, for transports
    /// that send relative reports (Bluetooth HID). A primitive, so nothing is allocated.
    #[must_use]
    pub fn pointer_counters(&self) -> i64 {
        let (x, y) = lock(&self.state).pointer.counters();
        (i64::from(x) << 32) | i64::from(y.cast_unsigned())
    }

    /// The wheel counters (Q24.8 wheel units), packed like [`Self::pointer_counters`].
    #[must_use]
    pub fn wheel_counters(&self) -> i64 {
        let s = lock(&self.state);
        let (x, y) = (to_fixed(s.wheel.0), to_fixed(s.wheel.1));
        (i64::from(x) << 32) | i64::from(y.cast_unsigned())
    }

    /// The connected computer's network card ("00:1b:63:84:45:e6"), once its companion has said,
    /// so the app can store it and wake the computer later. `None` when not connected.
    #[must_use]
    pub fn companion_mac(&self) -> Option<String> {
        let s = lock(&self.state);
        s.connection.as_ref()?.wake.as_ref().map(format_mac)
    }

    /// Remote Unlock: asks the connected computer for a challenge. Clears any earlier one.
    pub fn request_unlock(&self) {
        let mut s = lock(&self.state);
        if let Some(c) = s.connection.as_mut() {
            c.unlock_challenge = None;
            c.unlock_result = None;
            c.send(Message::UnlockRequest);
        }
    }

    /// Sends the challenge request again without forgetting anything: call it every few hundred
    /// milliseconds until a challenge or an answer arrives, since a datagram can be lost. The
    /// computer answers repeats with the same challenge.
    pub fn repeat_unlock_request(&self) {
        let mut s = lock(&self.state);
        if let Some(c) = s.connection.as_mut()
            && c.unlock_challenge.is_none()
            && c.unlock_result.is_none()
        {
            c.send(Message::UnlockRequest);
        }
    }

    /// The challenge the computer sent, waiting for the user's approval.
    #[must_use]
    pub fn unlock_challenge(&self) -> Option<Vec<u8>> {
        let s = lock(&self.state);
        s.connection.as_ref()?.unlock_challenge.map(|n| n.to_vec())
    }

    /// Sends the approval for `nonce`: the phone's share, released by the user's biometric.
    /// Sent three times, since nothing is retransmitted; the computer uses the first. This copy
    /// of the share is wiped before returning (the caller wipes its own).
    ///
    /// # Errors
    ///
    /// [`LinkError::InvalidAddress`] unless both are exactly 32 bytes;
    /// [`LinkError::Unreachable`] when not connected.
    #[allow(clippy::needless_pass_by_value)] // UniFFI lifts byte arrays as owned values.
    pub fn approve_unlock(&self, nonce: Vec<u8>, share: Vec<u8>) -> Result<(), LinkError> {
        let share = Zeroizing::new(share);
        let nonce: [u8; 32] = nonce.try_into().map_err(|_| LinkError::InvalidAddress)?;
        let secret = Secret(
            share
                .as_slice()
                .try_into()
                .map_err(|_| LinkError::InvalidAddress)?,
        );
        let mut s = lock(&self.state);
        let c = s.connection.as_mut().ok_or(LinkError::Unreachable)?;
        c.unlock_result = None;
        for _ in 0..3 {
            c.send(Message::UnlockApproval {
                nonce,
                share: secret,
            });
        }
        Ok(())
    }

    /// The computer's answer to the latest request or approval.
    #[must_use]
    pub fn unlock_result(&self) -> Option<UnlockStatus> {
        lock(&self.state).connection.as_ref()?.unlock_result
    }

    /// A Remote Unlock share the computer is handing over (enrollment), until acknowledged.
    /// The app seals it behind a biometric key and wipes its copy.
    #[must_use]
    pub fn enrollment_offer(&self) -> Option<EnrollmentOffer> {
        let s = lock(&self.state);
        let (enrollment, share) = s.connection.as_ref()?.enroll_offer.as_ref()?;
        Some(EnrollmentOffer {
            enrollment: enrollment.to_vec(),
            share: share.to_vec(),
        })
    }

    /// Tells the computer the share for `enrollment` is stored, so its enrollment goes live.
    ///
    /// # Errors
    ///
    /// [`LinkError::InvalidAddress`] unless `enrollment` is 16 bytes;
    /// [`LinkError::Unreachable`] when not connected.
    #[allow(clippy::needless_pass_by_value)] // UniFFI lifts byte arrays as owned values.
    pub fn ack_enrollment(&self, enrollment: Vec<u8>) -> Result<(), LinkError> {
        let enrollment: [u8; 16] = enrollment
            .try_into()
            .map_err(|_| LinkError::InvalidAddress)?;
        let mut s = lock(&self.state);
        let c = s.connection.as_mut().ok_or(LinkError::Unreachable)?;
        if c.enroll_offer
            .as_ref()
            .is_some_and(|(e, _)| *e == enrollment)
        {
            c.enroll_offer = None;
        }
        c.enroll_acked = Some(enrollment);
        for _ in 0..3 {
            c.send(Message::EnrollAck { enrollment });
        }
        Ok(())
    }

    /// Current link counters.
    #[must_use]
    pub fn stats(&self) -> LinkStats {
        let now_us = self.now_us();
        let s = lock(&self.state);
        let c = s.connection.as_ref();
        let rtt = |p: u32| c.and_then(|c| c.rtt.percentile_us(p)).unwrap_or(0);
        LinkStats {
            connected: c.is_some(),
            packets_sent: c.map_or(0, |c| c.packets_sent),
            send_errors: c.map_or(0, |c| c.send_errors),
            unacked_events: c.map_or(0, |c| {
                u32::try_from(c.reliable.unacked()).unwrap_or(u32::MAX)
            }),
            recorded_samples: s
                .recording
                .as_ref()
                .map_or(0, |(rows, _)| u32::try_from(rows.len()).unwrap_or(u32::MAX)),
            rtt_samples: c.map_or(0, |c| c.rtt.count()),
            rtt_last_us: c.and_then(|c| c.rtt.last_us()).unwrap_or(0),
            rtt_p50_us: rtt(50),
            rtt_p95_us: rtt(95),
            rtt_p99_us: rtt(99),
            ms_since_echo: c.map_or(0, |c| {
                u32::try_from(now_us.saturating_sub(c.last_echo_us) / 1_000).unwrap_or(u32::MAX)
            }),
        }
    }

    /// Starts recording raw sensor samples (at most `max_samples`, capped at 200 000) for
    /// golden-trace tests. Memory is reserved now so recording never allocates per sample.
    pub fn start_recording(&self, max_samples: u32) {
        let cap = usize::try_from(max_samples.min(MAX_RECORDING)).unwrap_or(0);
        lock(&self.state).recording = Some((Vec::with_capacity(cap), cap));
    }

    /// Stops recording and returns the trace as CSV in the `core/tests/traces` format.
    /// `device` is reduced to letters, digits, spaces and `-_.()`.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // UniFFI lifts strings as owned values.
    pub fn stop_recording(&self, device: String) -> String {
        let rows = lock(&self.state)
            .recording
            .take()
            .map(|(rows, _)| rows)
            .unwrap_or_default();
        let device: String = device
            .chars()
            .filter_map(|c| match c {
                c if c.is_whitespace() || c.is_control() => Some(' '),
                c if c.is_alphanumeric() || "-_.()".contains(c) => Some(c),
                _ => None,
            })
            .take(MAX_DEVICE_NAME)
            .collect();
        let mut csv = format!("# recorded on {device}\nt_us,wx,wy,wz,gx,gy,gz,clutch\n");
        for r in &rows {
            let _ = writeln!(
                csv,
                "{},{:.6},{:.6},{:.6},{:.5},{:.5},{:.5},{}",
                r.t_us,
                r.gyro.x,
                r.gyro.y,
                r.gyro.z,
                r.gravity.x,
                r.gravity.y,
                r.gravity.z,
                u8::from(r.clutch)
            );
        }
        csv
    }
}

impl AirLink {
    fn with_identity(identity: StaticKeypair) -> Arc<Self> {
        Arc::new(Self {
            identity,
            epoch: Instant::now(),
            state: Arc::new(Mutex::new(State {
                pointer: AirPointer::new(PointerConfig::default()),
                laser: None,
                sensor_offset_us: None,
                wheel: (0.0, 0.0),
                gravity: Vec3::ZERO,
                connection: None,
                recording: None,
                present: true,
            })),
            receiver: Mutex::new(None),
        })
    }

    fn now_us(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    fn queue(&self, s: &mut State, button: MouseButton, pressed: bool, x: i32, y: i32) {
        let event = Event::Button {
            button: button.into(),
            pressed,
            x,
            y,
        };
        self.push_event(s, event);
    }

    fn queue_event(&self, event: Event) {
        let mut s = lock(&self.state);
        self.push_event(&mut s, event);
    }

    fn push_event(&self, s: &mut State, event: Event) {
        let now_us = self.now_us();
        if let Some(c) = s.connection.as_mut() {
            // a full queue (64 clicks unacknowledged) drops the click; the UI shows
            // the backlog through `stats().unacked_events`.
            if c.reliable.push(event).is_ok() {
                // Send every new click twice right away: one lost datagram then costs nothing
                // instead of a 5 ms retransmit. The receiver applies each sequence number once.
                while let Some(msg) = c.reliable.poll(now_us) {
                    c.send(msg);
                    c.send(msg);
                }
            }
        }
    }
}

impl Drop for AirLink {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// A new random private key for [`AirLink::create_with_identity`], for the caller to keep in
/// secure storage.
///
/// # Errors
///
/// [`LinkError::Internal`] if the OS random source fails.
#[uniffi::export]
pub fn generate_identity() -> Result<Vec<u8>, LinkError> {
    let keypair = StaticKeypair::generate().map_err(|_| LinkError::Internal)?;
    Ok(keypair.private_bytes().to_vec())
}

/// A scanned pairing code, ready for [`AirLink::connect`] and for remembering the computer.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PairingInfo {
    /// Companion IP address.
    pub host: String,
    /// Companion UDP port.
    pub port: u16,
    /// Companion public key, hex.
    pub key_hex: String,
    /// One-time pairing token, hex; send it only on the first connection.
    pub token_hex: String,
    /// Computer name to show.
    pub name: String,
    /// Short key fingerprint the companion advertises over mDNS.
    pub fingerprint: String,
    /// The companion's private-VPN address (for example Tailscale), to reach it away from home.
    pub remote_host: Option<String>,
}

/// Parses the text of a scanned QR code. Untrusted input: anything but an exact AirGlide
/// pairing code for a local-network address is rejected.
///
/// # Errors
///
/// [`LinkError::InvalidPairingCode`] for anything else.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)] // UniFFI lifts strings as owned values.
pub fn parse_pairing(text: String) -> Result<PairingInfo, LinkError> {
    let p = Pairing::parse(text.trim()).map_err(|_| LinkError::InvalidPairingCode)?;
    Ok(PairingInfo {
        host: p.host.to_string(),
        port: p.port,
        key_hex: hex(&p.key),
        token_hex: hex(&p.token),
        fingerprint: p.fingerprint(),
        remote_host: p.remote.map(|ip| ip.to_string()),
        name: p.name,
    })
}

/// Fingerprint of a companion key (hex) as advertised over mDNS; empty for an invalid key.
#[uniffi::export]
#[must_use]
#[allow(clippy::needless_pass_by_value)] // UniFFI lifts strings as owned values.
pub fn key_fingerprint(key_hex: String) -> String {
    unhex::<32>(key_hex.trim()).map_or_else(|_| String::new(), |k| fingerprint(&k))
}

/// Wakes a sleeping computer: sends the Wake-on-LAN magic packet for `mac` (as stored from
/// [`AirLink::companion_mac`]) to each of `targets` (`IP:PORT`, normally the limited broadcast
/// and the Wi-Fi subnet's broadcast on port 9), three times each, since nothing acknowledges it.
///
/// # Errors
///
/// [`LinkError::InvalidAddress`] for a malformed or non-unicast `mac`, or a target that is not a
/// broadcast or local-network IPv4 address; [`LinkError::Unreachable`] if nothing could be sent.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)] // UniFFI lifts strings as owned values.
pub fn wake_to(mac: String, targets: Vec<String>) -> Result<(), LinkError> {
    let mac = parse_mac(mac.trim()).ok_or(LinkError::InvalidAddress)?;
    let targets = targets
        .iter()
        .map(|t| match t.parse::<SocketAddr>() {
            Ok(SocketAddr::V4(a)) if a.ip().is_broadcast() || is_lan(IpAddr::V4(*a.ip())) => {
                Ok(SocketAddr::V4(a))
            }
            _ => Err(LinkError::InvalidAddress),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|_| LinkError::Unreachable)?;
    socket
        .set_broadcast(true)
        .map_err(|_| LinkError::Unreachable)?;
    let packet = magic_packet(&mac);
    let mut sent = false;
    for _ in 0..3 {
        for to in &targets {
            sent |= socket.send_to(&packet, to).is_ok();
        }
    }
    if sent {
        Ok(())
    } else {
        Err(LinkError::Unreachable)
    }
}

/// Default companion port, for the connection form.
#[uniffi::export]
#[must_use]
pub fn default_port() -> u16 {
    DEFAULT_PORT
}

/// A UDP socket connected to `addr` (so only the companion's datagrams are received), marked
/// DSCP EF so routers can queue it as voice traffic. Marking is best effort.
fn open_socket(addr: SocketAddr) -> Result<UdpSocket, LinkError> {
    let socket = Socket::new(Domain::for_address(addr), Type::DGRAM, Some(Protocol::UDP))
        .map_err(|_| LinkError::Unreachable)?;
    let local: SocketAddr = if addr.is_ipv4() {
        let _ = socket.set_tos_v4(DSCP_EF);
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        #[cfg(any(target_os = "android", target_os = "linux", target_os = "macos"))]
        let _ = socket.set_tclass_v6(DSCP_EF);
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    socket
        .bind(&local.into())
        .and_then(|()| socket.connect(&addr.into()))
        .map_err(|_| LinkError::Unreachable)?;
    Ok(socket.into())
}

/// Wall-clock µs for the handshake, strictly increasing within this process.
fn next_clock_us() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX));
    // fetch_max returns the previous value; if a concurrent caller raced past `now`,
    // bump past it and record that too.
    let prev = LAST.fetch_max(now, Ordering::Relaxed);
    if prev < now {
        return now;
    }
    LAST.fetch_add(1, Ordering::Relaxed).saturating_add(1)
}

/// Runs the IK handshake, sending a fresh initiation per attempt (a resent one would be
/// rejected by the companion as a replay).
fn handshake(
    identity: &StaticKeypair,
    companion: &[u8; 32],
    pairing_token: Option<&[u8; 16]>,
    socket: &UdpSocket,
) -> Result<Session, LinkError> {
    socket
        .set_read_timeout(Some(HANDSHAKE_WAIT))
        .map_err(|_| LinkError::Internal)?;
    let mut init = [0u8; MAX_DATAGRAM_LEN];
    let mut response = [0u8; MAX_DATAGRAM_LEN];
    for _ in 0..HANDSHAKE_ATTEMPTS {
        let (initiator, n) = Initiator::start(
            identity,
            companion,
            next_clock_us(),
            pairing_token,
            &mut init,
        )
        .map_err(|_| LinkError::Internal)?;
        socket
            .send(init.get(..n).ok_or(LinkError::Internal)?)
            .map_err(|_| LinkError::Unreachable)?;
        match socket.recv(&mut response) {
            Ok(m) => {
                if let Some(session) = response.get(..m).and_then(|r| initiator.finish(r).ok()) {
                    return Ok(session);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return Err(LinkError::Unreachable),
        }
    }
    Err(LinkError::Timeout)
}

/// Receives acknowledgements and latency echoes until `stop` is set.
fn spawn_receiver(
    socket: Arc<UdpSocket>,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    epoch: Instant,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut datagram = [0u8; MAX_DATAGRAM_LEN];
        let mut plain = [0u8; MAX_DATAGRAM_LEN];
        while !stop.load(Ordering::Relaxed) {
            let received = socket.recv(&mut datagram).ok();
            let mut guard = lock(&state);
            let s = &mut *guard;
            let (x, y) = s.pointer.counters();
            let present = s.present;
            let Some(conn) = s.connection.as_mut() else {
                continue;
            };
            // Heartbeat and retransmits even when no sensor runs (Keys, Media, a still pad).
            let now = u64::try_from(epoch.elapsed().as_micros()).unwrap_or(u64::MAX);
            if present {
                conn.motion(now, x, y);
            }
            conn.flush_reliable(now);
            let Some(received) = received.and_then(|len| datagram.get(..len)) else {
                continue;
            };
            let Ok((_, payload)) = conn.session.open(received, &mut plain) else {
                continue;
            };
            match Message::decode(payload) {
                Ok(Message::Ack { seq }) => conn.reliable.on_ack(seq),
                Ok(Message::Echo { timestamp_us }) => {
                    let now = u64::try_from(epoch.elapsed().as_micros()).unwrap_or(u64::MAX);
                    // An authenticated echo of a timestamp we never sent (future) is ignored.
                    if let Some(rtt) = now.checked_sub(timestamp_us) {
                        conn.rtt.record(u32::try_from(rtt).unwrap_or(u32::MAX));
                        conn.last_echo_us = now;
                    }
                }
                Ok(Message::Wake { mac }) => conn.wake = Some(mac),
                Ok(Message::UnlockChallenge { nonce }) => conn.unlock_challenge = Some(nonce),
                Ok(Message::UnlockResult { nonce, outcome }) => {
                    // Answers to a request carry a zero nonce. The first answer wins: repeated
                    // copies of an approval come back Stale after it worked.
                    let ours = nonce == [0; 32] || conn.unlock_challenge == Some(nonce);
                    if ours && conn.unlock_result.is_none() {
                        conn.unlock_result = Some(outcome.into());
                        conn.unlock_challenge = None;
                    }
                }
                Ok(Message::EnrollShare { enrollment, share })
                    if conn.enroll_acked != Some(enrollment) =>
                {
                    conn.enroll_offer = Some((enrollment, Zeroizing::new(share.0)));
                }
                _ => {}
            }
        }
    })
}
