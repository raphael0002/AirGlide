//! Noise session over UDP: `Noise_IK_25519_ChaChaPoly_BLAKE2s` with explicit nonces.
//!
//! The phone (initiator) knows the companion's static key from the pairing QR. IK authenticates
//! both sides in one round trip and never sends the phone's identity in clear. Transport frames
//! carry their nonce, so loss and reordering never desynchronise the ciphers (snow's stateless
//! transport mode); a sliding window rejects replays.
//!
//! Frames (little-endian):
//!
//! | Kind | Layout | Bytes |
//! | --- | --- | --- |
//! | 1 Initiation | Noise message 1 (payload: initiator clock µs u64, initiator id u32, optional 16-byte pairing token) | 109 or 125 |
//! | 2 Response | initiator id u32 (routing only), Noise message 2 (payload: responder id u32) | 57 |
//! | 3 Transport | receiver id u32, nonce u64, ciphertext with 16-byte tag | 30..=1200 |
//!
//! Session ids travel inside the encrypted handshake payloads, so an attacker cannot rewrite
//! them. The cleartext ids (response routing, transport receiver) only select a session; a
//! changed one makes the frame fail, never redirects it. The transport nonce is authenticated
//! as the AEAD nonce.

use std::fmt;

use snow::{Builder, HandshakeState, StatelessTransportState, params::NoiseParams};
use zeroize::{Zeroize, Zeroizing};

use crate::error::Error;
use crate::replay::ReplayWindow;

/// The Noise protocol name.
pub const NOISE_PARAMS: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
/// Largest datagram sent or accepted; stays under common path MTUs.
pub const MAX_DATAGRAM_LEN: usize = 1200;
/// UDP port the companion listens on unless configured otherwise (IANA dynamic range).
pub const DEFAULT_PORT: u16 = 50_707;

/// Bound into the handshake hash: a peer speaking another protocol version fails the handshake.
const PROLOGUE: &[u8] = b"airmouse/1";
const KIND_INITIATION: u8 = 1;
const KIND_RESPONSE: u8 = 2;
const KIND_TRANSPORT: u8 = 3;
const INITIATION_HEADER: usize = 1;
const RESPONSE_HEADER: usize = 5;
const TRANSPORT_HEADER: usize = 13;
/// Noise IK message 1: e (32) + encrypted s (32 + 16) + encrypted 12-byte payload (12 + 16).
const INITIATION_LEN: usize = INITIATION_HEADER + 108;
/// The same with a 16-byte pairing token appended to the payload.
const PAIRING_INITIATION_LEN: usize = INITIATION_LEN + 16;
const TOKEN_LEN: usize = 16;
/// Noise IK message 2: e (32) + encrypted 4-byte payload (4 + 16).
const RESPONSE_LEN: usize = RESPONSE_HEADER + 52;
const TAG_LEN: usize = 16;
const MIN_TRANSPORT_LEN: usize = TRANSPORT_HEADER + TAG_LEN + 1;
/// Scratch space for handshake payloads; larger than any handshake message.
const SCRATCH: usize = 128;

/// A long-term X25519 identity. The private half is wiped from memory on drop.
pub struct StaticKeypair {
    private: Zeroizing<[u8; 32]>,
    public: [u8; 32],
}

impl StaticKeypair {
    /// Generates a new keypair from the OS random source.
    ///
    /// # Errors
    ///
    /// [`Error::Random`] if the OS random source fails.
    pub fn generate() -> Result<Self, Error> {
        let mut kp = Builder::new(params()?)
            .generate_keypair()
            .map_err(|_| Error::Random)?;
        let private = Zeroizing::new(key32(&kp.private)?);
        kp.private.zeroize();
        Ok(Self {
            private,
            public: key32(&kp.public)?,
        })
    }

    /// Restores a keypair from a stored private key, deriving the public key as snow does.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] unless `private` is exactly 32 bytes.
    pub fn from_private(private: &[u8]) -> Result<Self, Error> {
        let private = Zeroizing::new(<[u8; 32]>::try_from(private).map_err(|_| Error::Malformed)?);
        let public = curve25519_dalek::MontgomeryPoint::mul_base_clamped(*private).to_bytes();
        Ok(Self { private, public })
    }

    /// The private key, for the platform's secure storage only. Wiped when dropped.
    #[must_use]
    pub fn private_bytes(&self) -> Zeroizing<[u8; 32]> {
        self.private.clone()
    }

    /// The public key, as shown in the pairing QR (companion) or stored by the companion (phone).
    #[must_use]
    pub fn public(&self) -> &[u8; 32] {
        &self.public
    }
}

impl fmt::Debug for StaticKeypair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StaticKeypair")
            .field("public", &self.public)
            .field("private", &"<redacted>")
            .finish()
    }
}

/// Phone side of a handshake in progress.
pub struct Initiator {
    hs: HandshakeState,
    local_id: u32,
}

impl Initiator {
    /// Writes an initiation frame to `out` for the companion whose static key is
    /// `companion_public`. `clock_us` must increase across handshakes (wall-clock µs); the
    /// companion uses it to reject replayed initiations. `pairing_token` (from the companion's
    /// QR code) is sent, encrypted, only when pairing for the first time.
    ///
    /// # Errors
    ///
    /// [`Error::BufferTooSmall`] if `out` is shorter than an initiation frame; [`Error::Crypto`] or [`Error::Random`] on internal failure.
    pub fn start(
        local: &StaticKeypair,
        companion_public: &[u8; 32],
        clock_us: u64,
        pairing_token: Option<&[u8; 16]>,
        out: &mut [u8],
    ) -> Result<(Self, usize), Error> {
        let mut hs = Builder::new(params()?)
            .prologue(PROLOGUE)
            .and_then(|b| b.local_private_key(local.private.as_slice()))
            .and_then(|b| b.remote_public_key(companion_public))
            .and_then(Builder::build_initiator)
            .map_err(|_| Error::Crypto)?;
        let local_id = getrandom::u32().map_err(|_| Error::Random)?;
        let len = if pairing_token.is_some() {
            PAIRING_INITIATION_LEN
        } else {
            INITIATION_LEN
        };
        let frame = out.get_mut(..len).ok_or(Error::BufferTooSmall)?;
        let (header, body) = frame
            .split_at_mut_checked(INITIATION_HEADER)
            .ok_or(Error::BufferTooSmall)?;
        header.copy_from_slice(&[KIND_INITIATION]);
        let c = clock_us.to_le_bytes();
        let id = local_id.to_le_bytes();
        let mut payload = [0u8; 12 + TOKEN_LEN];
        let fixed = [
            c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], id[0], id[1], id[2], id[3],
        ];
        let (head, tail) = payload.split_at_mut(12);
        head.copy_from_slice(&fixed);
        let payload_len = match pairing_token {
            Some(token) => {
                tail.copy_from_slice(token);
                12 + TOKEN_LEN
            }
            None => 12,
        };
        let n = hs
            .write_message(payload.get(..payload_len).ok_or(Error::Crypto)?, body)
            .map_err(|_| Error::Crypto)?;
        if n != body.len() {
            return Err(Error::Crypto);
        }
        Ok((Self { hs, local_id }, len))
    }

    /// Completes the handshake from the companion's response frame.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for a malformed frame, [`Error::WrongSession`] for another handshake's response, [`Error::Crypto`] if it does not authenticate.
    pub fn finish(mut self, response: &[u8]) -> Result<Session, Error> {
        if response.len() != RESPONSE_LEN || response.first() != Some(&KIND_RESPONSE) {
            return Err(Error::Malformed);
        }
        if u32_at(response, 1)? != self.local_id {
            return Err(Error::WrongSession);
        }
        let body = response.get(RESPONSE_HEADER..).ok_or(Error::Malformed)?;
        let mut payload = [0u8; SCRATCH];
        let n = self
            .hs
            .read_message(body, &mut payload)
            .map_err(|_| Error::Crypto)?;
        let responder_id = payload
            .get(..n)
            .filter(|p| p.len() == 4)
            .and_then(|p| u32_at(p, 0).ok())
            .ok_or(Error::Malformed)?;
        Session::new(self.hs, self.local_id, responder_id)
    }
}

/// Companion side: an authenticated initiation awaiting the caller's decision.
///
/// Before [`accept`](Self::accept), the caller must check that [`remote_static`](Self::remote_static)
/// is a paired phone and that [`timestamp_us`](Self::timestamp_us) is newer than the last one
/// accepted from that phone. Otherwise drop it: unpaired devices are ignored.
pub struct PendingSession {
    hs: HandshakeState,
    initiator_id: u32,
    remote_static: [u8; 32],
    timestamp_us: u64,
    pairing_token: Option<[u8; 16]>,
}

impl PendingSession {
    /// Reads an initiation frame. Fails unless it is well-formed and encrypted to `local`.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for a malformed frame; [`Error::Crypto`] if it was not encrypted to `local` or fails to authenticate.
    pub fn read(local: &StaticKeypair, initiation: &[u8]) -> Result<Self, Error> {
        if !matches!(initiation.len(), INITIATION_LEN | PAIRING_INITIATION_LEN)
            || initiation.first() != Some(&KIND_INITIATION)
        {
            return Err(Error::Malformed);
        }
        let mut hs = Builder::new(params()?)
            .prologue(PROLOGUE)
            .and_then(|b| b.local_private_key(local.private.as_slice()))
            .and_then(Builder::build_responder)
            .map_err(|_| Error::Crypto)?;
        let body = initiation
            .get(INITIATION_HEADER..)
            .ok_or(Error::Malformed)?;
        let mut payload = [0u8; SCRATCH];
        let n = hs
            .read_message(body, &mut payload)
            .map_err(|_| Error::Crypto)?;
        let payload = payload
            .get(..n)
            .filter(|p| p.len() == 12 || p.len() == 12 + TOKEN_LEN)
            .ok_or(Error::Malformed)?;
        let pairing_token = payload.get(12..).and_then(|t| <[u8; 16]>::try_from(t).ok());
        let clock = payload
            .get(..8)
            .and_then(|p| <[u8; 8]>::try_from(p).ok())
            .ok_or(Error::Malformed)?;
        let remote_static = key32(hs.get_remote_static().ok_or(Error::Crypto)?)?;
        Ok(Self {
            hs,
            initiator_id: u32_at(payload, 8)?,
            remote_static,
            timestamp_us: u64::from_le_bytes(clock),
            pairing_token,
        })
    }

    /// The phone's static public key, authenticated by the handshake.
    #[must_use]
    pub fn remote_static(&self) -> &[u8; 32] {
        &self.remote_static
    }

    /// The pairing token the phone sent, if it is pairing for the first time.
    #[must_use]
    pub fn pairing_token(&self) -> Option<[u8; 16]> {
        self.pairing_token
    }

    /// The phone's clock at initiation (µs), for rejecting replayed initiations.
    #[must_use]
    pub fn timestamp_us(&self) -> u64 {
        self.timestamp_us
    }

    /// Writes the response frame to `out` and returns the established session.
    ///
    /// # Errors
    ///
    /// [`Error::BufferTooSmall`] if `out` is shorter than a response frame; [`Error::Crypto`] or [`Error::Random`] on internal failure.
    pub fn accept(mut self, out: &mut [u8]) -> Result<(Session, usize), Error> {
        let local_id = getrandom::u32().map_err(|_| Error::Random)?;
        let frame = out.get_mut(..RESPONSE_LEN).ok_or(Error::BufferTooSmall)?;
        let (header, body) = frame
            .split_at_mut_checked(RESPONSE_HEADER)
            .ok_or(Error::BufferTooSmall)?;
        header.copy_from_slice(&header5(KIND_RESPONSE, self.initiator_id));
        let n = self
            .hs
            .write_message(&local_id.to_le_bytes(), body)
            .map_err(|_| Error::Crypto)?;
        if n != body.len() {
            return Err(Error::Crypto);
        }
        Ok((
            Session::new(self.hs, local_id, self.initiator_id)?,
            RESPONSE_LEN,
        ))
    }
}

/// An established, authenticated, encrypted session.
pub struct Session {
    transport: StatelessTransportState,
    local_id: u32,
    remote_id: u32,
    next_nonce: u64,
    replay: ReplayWindow,
}

impl Session {
    fn new(hs: HandshakeState, local_id: u32, remote_id: u32) -> Result<Self, Error> {
        Ok(Self {
            transport: hs
                .into_stateless_transport_mode()
                .map_err(|_| Error::Crypto)?,
            local_id,
            remote_id,
            next_nonce: 0,
            replay: ReplayWindow::default(),
        })
    }

    /// The id peers put in frames addressed to this session.
    #[must_use]
    pub fn local_id(&self) -> u32 {
        self.local_id
    }

    /// Encrypts `plaintext` into a transport frame in `out`. Returns the frame's nonce (the
    /// packet sequence number) and length.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] for empty or oversized plaintext, [`Error::BufferTooSmall`], or [`Error::Exhausted`] when nonces run out.
    pub fn seal(&mut self, plaintext: &[u8], out: &mut [u8]) -> Result<(u64, usize), Error> {
        let len = TRANSPORT_HEADER + TAG_LEN + plaintext.len();
        if plaintext.is_empty() || len > MAX_DATAGRAM_LEN {
            return Err(Error::Malformed);
        }
        let nonce = self.next_nonce;
        if nonce == u64::MAX {
            return Err(Error::Exhausted);
        }
        let frame = out.get_mut(..len).ok_or(Error::BufferTooSmall)?;
        let (header, body) = frame
            .split_at_mut_checked(TRANSPORT_HEADER)
            .ok_or(Error::BufferTooSmall)?;
        let a = header5(KIND_TRANSPORT, self.remote_id);
        let n = nonce.to_le_bytes();
        header.copy_from_slice(&[
            a[0], a[1], a[2], a[3], a[4], n[0], n[1], n[2], n[3], n[4], n[5], n[6], n[7],
        ]);
        let written = self
            .transport
            .write_message(nonce, plaintext, body)
            .map_err(|_| Error::Crypto)?;
        self.next_nonce = nonce + 1;
        Ok((nonce, TRANSPORT_HEADER + written))
    }

    /// Authenticates and decrypts a transport frame into `out`.
    ///
    /// Length, kind and session id are checked before any cryptography; the nonce is recorded
    /// only after the frame authenticates. Returns the nonce and the plaintext.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`], [`Error::WrongSession`], [`Error::Replay`], or [`Error::Crypto`] if the frame does not authenticate.
    pub fn open<'a>(
        &mut self,
        datagram: &[u8],
        out: &'a mut [u8],
    ) -> Result<(u64, &'a [u8]), Error> {
        if !(MIN_TRANSPORT_LEN..=MAX_DATAGRAM_LEN).contains(&datagram.len())
            || datagram.first() != Some(&KIND_TRANSPORT)
        {
            return Err(Error::Malformed);
        }
        if u32_at(datagram, 1)? != self.local_id {
            return Err(Error::WrongSession);
        }
        let nonce = u64::from_le_bytes(
            datagram
                .get(5..TRANSPORT_HEADER)
                .and_then(|b| b.try_into().ok())
                .ok_or(Error::Malformed)?,
        );
        if !self.replay.check(nonce) {
            return Err(Error::Replay);
        }
        let body = datagram.get(TRANSPORT_HEADER..).ok_or(Error::Malformed)?;
        let n = self
            .transport
            .read_message(nonce, body, out)
            .map_err(|_| Error::Crypto)?;
        self.replay.mark(nonce);
        Ok((nonce, out.get(..n).ok_or(Error::Crypto)?))
    }
}

/// Session id a transport frame is addressed to, for routing it to the right [`Session`].
#[must_use]
pub fn receiver_id(datagram: &[u8]) -> Option<u32> {
    (datagram.first() == Some(&KIND_TRANSPORT))
        .then(|| u32_at(datagram, 1).ok())
        .flatten()
}

fn params() -> Result<NoiseParams, Error> {
    NOISE_PARAMS.parse().map_err(|_| Error::Crypto)
}

fn key32(bytes: &[u8]) -> Result<[u8; 32], Error> {
    bytes.try_into().map_err(|_| Error::Crypto)
}

fn header5(kind: u8, id: u32) -> [u8; 5] {
    let b = id.to_le_bytes();
    [kind, b[0], b[1], b[2], b[3]]
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Error> {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or(Error::Malformed)
}
