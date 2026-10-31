//! Messages between the companion (running as the user) and the Remote Unlock service (running
//! as SYSTEM), and between the service and the credential provider, over named pipes.
//!
//! Each frame is `kind u8, length u16 LE, payload`, at most [`MAX_FRAME`] bytes. Decoding is
//! strict: an unknown kind or a wrong length is an error, never a guess. Who is asking is never
//! part of a message: the service reads it from the pipe client's token.

use std::io::{self, Read, Write};

use airmouse_core::packet::UnlockOutcome;
use airmouse_core::unlock::{MAX_PASSWORD_LEN, NONCE_LEN, SHARE_LEN, Share};
use zeroize::Zeroizing;

/// The pipe the companion talks to the service on (the user's own requests).
pub const SERVICE_PIPE: &str = r"\\.\pipe\AirGlideUnlock";
/// The pipe the credential provider (inside the SYSTEM sign-in screen) talks to the service on.
pub const PROVIDER_PIPE: &str = r"\\.\pipe\AirGlideUnlock.provider";
/// Largest frame: header plus the longest payload (a credential).
pub const MAX_FRAME: usize = 3 + 2 + 512 + 2 + MAX_PASSWORD_LEN;

/// Companion → service.
#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    /// A fresh challenge for the phone.
    Challenge,
    /// The phone's approval.
    Approve {
        /// The challenge answered.
        nonce: [u8; NONCE_LEN],
        /// The phone's share.
        share: Share,
    },
    /// Set up Remote Unlock for the calling account with its password, typed on this computer.
    Enroll {
        /// The account password (UTF-8). Wiped when dropped.
        password: Zeroizing<String>,
    },
    /// The phone stored its share: the enrollment goes live.
    Confirm {
        /// The enrollment.
        enrollment: [u8; 16],
    },
    /// What state Remote Unlock is in.
    Status,
    /// Turn Remote Unlock off and delete the stored secrets.
    Remove,
}

/// Service → companion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Response {
    /// A challenge to send to the phone.
    Challenge([u8; NONCE_LEN]),
    /// The outcome of a challenge request or an approval.
    Outcome(UnlockOutcome),
    /// Enrollment worked on this side: hand `share` to the phone.
    Enrolled {
        /// The enrollment, confirmed later with [`Request::Confirm`].
        enrollment: [u8; 16],
        /// The phone's share.
        share: Share,
    },
    /// Current state.
    Status(Status),
    /// The request failed.
    Error(Failure),
    /// Done.
    Ok,
}

/// Remote Unlock's state on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not set up.
    Off = 0,
    /// Set up here, waiting for the phone to store its share.
    WaitingForPhone = 1,
    /// Ready.
    On = 2,
    /// Windows refused the stored password: set up again.
    Paused = 3,
    /// Too many failures: off until a local sign-in.
    Disabled = 4,
    /// Not possible here: no TPM, or policy blocks third-party sign-in providers.
    Blocked = 5,
}

/// Why a request failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Windows did not accept the password.
    WrongPassword = 1,
    /// This computer has no usable TPM.
    NoTpm = 2,
    /// Group Policy excludes the AirGlide sign-in provider.
    Policy = 3,
    /// Something else went wrong; nothing was stored.
    Internal = 4,
    /// The caller is not the account that enrolled.
    NotAllowed = 5,
    /// Windows will not check a password for this account (for example, sign-in is set to
    /// Windows Hello only), so Remote Unlock cannot be set up with one.
    PasswordSignInOff = 6,
}

/// Service → credential provider: the credential to hand to Windows.
#[derive(Clone, PartialEq, Eq)]
pub struct Credential {
    /// The account's SID (`S-1-5-21-…`). The provider signs in the tile for this SID, under the
    /// name Windows lists for it (local, domain or Microsoft account).
    pub sid: String,
    /// The password. Wiped when dropped.
    pub password: Zeroizing<String>,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Challenge => "Challenge",
            Self::Approve { .. } => "Approve(<redacted>)",
            Self::Enroll { .. } => "Enroll(<redacted>)",
            Self::Confirm { .. } => "Confirm",
            Self::Status => "Status",
            Self::Remove => "Remove",
        })
    }
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Credential({}, <redacted>)", self.sid)
    }
}

fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "malformed unlock frame")
}

/// Writes one frame. The scratch buffer is wiped (it may hold a password or a share).
///
/// # Errors
///
/// The writer's error, or `InvalidData` for a payload over the frame limit.
pub fn write_frame(w: &mut impl Write, kind: u8, payload: &[u8]) -> io::Result<()> {
    let len = u16::try_from(payload.len()).map_err(|_| bad())?;
    if payload.len() + 3 > MAX_FRAME {
        return Err(bad());
    }
    let mut frame = Zeroizing::new(Vec::with_capacity(payload.len() + 3));
    frame.push(kind);
    frame.extend_from_slice(&len.to_le_bytes());
    frame.extend_from_slice(payload);
    w.write_all(&frame)?;
    w.flush()
}

/// Reads one frame: its kind and payload (wiped when dropped).
///
/// # Errors
///
/// The reader's error, or `InvalidData` for a frame over the limit.
pub fn read_frame(r: &mut impl Read) -> io::Result<(u8, Zeroizing<Vec<u8>>)> {
    let mut head = [0u8; 3];
    r.read_exact(&mut head)?;
    let len = usize::from(u16::from_le_bytes([head[1], head[2]]));
    if len + 3 > MAX_FRAME {
        return Err(bad());
    }
    let mut payload = Zeroizing::new(vec![0u8; len]);
    r.read_exact(&mut payload)?;
    Ok((head[0], payload))
}

fn array<const N: usize>(bytes: &[u8]) -> io::Result<[u8; N]> {
    bytes.try_into().map_err(|_| bad())
}

impl Request {
    /// Kind byte and payload.
    #[must_use]
    pub fn encode(&self) -> (u8, Zeroizing<Vec<u8>>) {
        let payload = |b: &[u8]| Zeroizing::new(b.to_vec());
        match self {
            Self::Challenge => (1, payload(&[])),
            Self::Approve { nonce, share } => {
                (2, payload(&[&nonce[..], share.as_bytes()].concat()))
            }
            Self::Enroll { password } => (3, payload(password.as_bytes())),
            Self::Confirm { enrollment } => (4, payload(enrollment)),
            Self::Status => (5, payload(&[])),
            Self::Remove => (6, payload(&[])),
        }
    }

    /// Parses a frame.
    ///
    /// # Errors
    ///
    /// `InvalidData` for an unknown kind, a wrong length, or a password that is empty, too long
    /// or not UTF-8.
    pub fn decode(kind: u8, p: &[u8]) -> io::Result<Self> {
        Ok(match (kind, p.len()) {
            (1, 0) => Self::Challenge,
            (2, 64) => {
                let (nonce, share) = p.split_at(NONCE_LEN);
                Self::Approve {
                    nonce: array(nonce)?,
                    share: Share::from_bytes(array::<SHARE_LEN>(share)?),
                }
            }
            (3, 1..=MAX_PASSWORD_LEN) => Self::Enroll {
                password: Zeroizing::new(std::str::from_utf8(p).map_err(|_| bad())?.to_owned()),
            },
            (4, 16) => Self::Confirm {
                enrollment: array(p)?,
            },
            (5, 0) => Self::Status,
            (6, 0) => Self::Remove,
            _ => return Err(bad()),
        })
    }
}

impl Response {
    /// Kind byte and payload.
    #[must_use]
    pub fn encode(&self) -> (u8, Zeroizing<Vec<u8>>) {
        let payload = |b: &[u8]| Zeroizing::new(b.to_vec());
        match self {
            Self::Challenge(nonce) => (1, payload(nonce)),
            Self::Outcome(o) => (2, payload(&[*o as u8])),
            Self::Enrolled { enrollment, share } => {
                (3, payload(&[&enrollment[..], share.as_bytes()].concat()))
            }
            Self::Status(s) => (4, payload(&[*s as u8])),
            Self::Error(e) => (5, payload(&[*e as u8])),
            Self::Ok => (6, payload(&[])),
        }
    }

    /// Parses a frame.
    ///
    /// # Errors
    ///
    /// `InvalidData` for an unknown kind, a wrong length or an unknown code.
    pub fn decode(kind: u8, p: &[u8]) -> io::Result<Self> {
        Ok(match (kind, p) {
            (1, _) => Self::Challenge(array(p)?),
            (2, [o]) => Self::Outcome(outcome(*o)?),
            (3, _) if p.len() == 48 => {
                let (enrollment, share) = p.split_at(16);
                Self::Enrolled {
                    enrollment: array(enrollment)?,
                    share: Share::from_bytes(array::<SHARE_LEN>(share)?),
                }
            }
            (4, [s]) => Self::Status(match s {
                0 => Status::Off,
                1 => Status::WaitingForPhone,
                2 => Status::On,
                3 => Status::Paused,
                4 => Status::Disabled,
                5 => Status::Blocked,
                _ => return Err(bad()),
            }),
            (5, [e]) => Self::Error(match e {
                1 => Failure::WrongPassword,
                2 => Failure::NoTpm,
                3 => Failure::Policy,
                4 => Failure::Internal,
                5 => Failure::NotAllowed,
                6 => Failure::PasswordSignInOff,
                _ => return Err(bad()),
            }),
            (6, []) => Self::Ok,
            _ => return Err(bad()),
        })
    }
}

fn outcome(b: u8) -> io::Result<UnlockOutcome> {
    Ok(match b {
        0 => UnlockOutcome::Unlocked,
        1 => UnlockOutcome::Disabled,
        2 => UnlockOutcome::Stale,
        3 => UnlockOutcome::WrongShare,
        4 => UnlockOutcome::Unavailable,
        5 => UnlockOutcome::PasswordRejected,
        _ => return Err(bad()),
    })
}

impl Credential {
    /// Payload: user length u16 LE, user, password (all UTF-8). Kind 1.
    #[must_use]
    pub fn encode(&self) -> Zeroizing<Vec<u8>> {
        let user = self.sid.as_bytes();
        let len = u16::try_from(user.len()).unwrap_or(u16::MAX).to_le_bytes();
        Zeroizing::new([&len[..], user, self.password.as_bytes()].concat())
    }

    /// Parses a credential payload.
    ///
    /// # Errors
    ///
    /// `InvalidData` for bad lengths or non-UTF-8 text.
    pub fn decode(p: &[u8]) -> io::Result<Self> {
        let (len, rest) = p.split_first_chunk::<2>().ok_or_else(bad)?;
        let (user, password) = rest
            .split_at_checked(usize::from(u16::from_le_bytes(*len)))
            .ok_or_else(bad)?;
        if user.is_empty()
            || user.len() > 512
            || password.is_empty()
            || password.len() > MAX_PASSWORD_LEN
        {
            return Err(bad());
        }
        Ok(Self {
            sid: std::str::from_utf8(user).map_err(|_| bad())?.to_owned(),
            password: Zeroizing::new(std::str::from_utf8(password).map_err(|_| bad())?.to_owned()),
        })
    }
}

/// One request/response round trip on an open pipe.
///
/// # Errors
///
/// I/O errors and malformed replies.
pub fn call(pipe: &mut (impl Read + Write), request: &Request) -> io::Result<Response> {
    let (kind, payload) = request.encode();
    write_frame(pipe, kind, &payload)?;
    let (kind, payload) = read_frame(pipe)?;
    Response::decode(kind, &payload)
}
