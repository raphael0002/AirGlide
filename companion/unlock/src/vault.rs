//! The service's decisions, free of Windows calls so every rule is unit-tested: who may enroll,
//! confirm, ask for a challenge or approve; when the TPM share is unwrapped; what happens when
//! Windows refuses the stored password; and when a local sign-in turns Remote Unlock back on.

use std::time::{Duration, Instant};

use airmouse_companion::unlock_ipc::{Credential, Failure, Request, Response, Status};
use airmouse_core::packet::UnlockOutcome;
use airmouse_core::unlock::{
    Gate, Refusal, SHARE_LEN, Share, combine, new_split_key, open_password, seal_password,
};
use zeroize::Zeroizing;

/// A sign-in within this long after we handed over a password was ours, not a local one.
const OURS: Duration = Duration::from_secs(15);

/// The TPM: wraps the computer's share so only this machine can unwrap it.
pub trait Tpm {
    /// Wraps `data`.
    ///
    /// # Errors
    ///
    /// No TPM, or the TPM refused.
    fn wrap(&self, data: &[u8]) -> Result<Vec<u8>, ()>;
    /// Unwraps a [`Tpm::wrap`] blob.
    ///
    /// # Errors
    ///
    /// Not this machine's blob, or the TPM refused.
    fn unwrap(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, ()>;
}

/// Facts about this computer the vault asks for.
pub trait Host {
    /// Whether Windows accepts `password` for `user` (checked at enrollment, never stored if
    /// not), and if not, why.
    ///
    /// # Errors
    ///
    /// [`Failure::WrongPassword`], or [`Failure::PasswordSignInOff`] when the account cannot sign
    /// in with a password at all.
    fn check_password(&self, user: &str, password: &str) -> Result<(), Failure>;
    /// Whether Group Policy excludes the AirGlide sign-in provider.
    fn policy_blocks(&self) -> bool;
    /// Hands the credential to the sign-in screen and waits for Windows' verdict.
    fn deliver(&mut self, credential: Credential) -> Delivery;
}

/// What happened to a credential handed to the sign-in screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Windows signed the user in.
    Accepted,
    /// Windows refused the password (changed since enrollment?).
    Rejected,
    /// No AirGlide tile is on screen (not locked, or the provider is not installed).
    NoScreen,
}

/// The account on the other end of the pipe, read from its token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    /// Its SID as text, `S-1-5-21-…`.
    pub sid: String,
    /// `DOMAIN\user`, as the sign-in screen takes it.
    pub user: String,
}

/// One enrolled account. Everything here is safe at rest: the password needs both shares and
/// the computer share needs this machine's TPM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Enrollment id, also sent to the phone.
    pub id: [u8; 16],
    /// The account's SID (the sealed password is bound to it).
    pub sid: String,
    /// `DOMAIN\user`.
    pub user: String,
    /// The password sealed under the split key.
    pub sealed: Vec<u8>,
    /// The computer's share, wrapped by the TPM.
    pub wrapped: Vec<u8>,
    /// The phone confirmed it stored its share.
    pub live: bool,
    /// Windows refused the password: needs a new enrollment.
    pub paused: bool,
}

/// The service's state: the enrollment and the challenge rules.
#[derive(Debug, Default)]
pub struct Vault {
    record: Option<Record>,
    gate: Gate,
    delivered_at: Option<Instant>,
}

impl Vault {
    /// Starts from the stored enrollment, if any.
    #[must_use]
    pub fn new(record: Option<Record>) -> Self {
        Self {
            record,
            ..Self::default()
        }
    }

    /// The SID of a live, unpaused enrollment: the only account the sign-in tile is shown for.
    #[must_use]
    pub fn live_sid(&self) -> Option<&str> {
        self.record
            .as_ref()
            .filter(|r| r.live && !r.paused)
            .map(|r| r.sid.as_str())
    }

    /// The enrollment to persist.
    #[must_use]
    pub fn record(&self) -> Option<&Record> {
        self.record.as_ref()
    }

    /// Answers one request from `caller`. Returns the response and whether the record changed
    /// (and must be saved).
    pub fn handle(
        &mut self,
        caller: &Caller,
        request: Request,
        now: Instant,
        tpm: &impl Tpm,
        host: &mut impl Host,
    ) -> (Response, bool) {
        let mine = self.record.as_ref().is_some_and(|r| r.sid == caller.sid);
        match request {
            Request::Status => (Response::Status(self.status(caller, host)), false),
            Request::Enroll { password } => {
                if self.record.is_some() && !mine {
                    return (Response::Error(Failure::NotAllowed), false);
                }
                match enroll(caller, &password, tpm, host) {
                    Ok((record, share)) => {
                        let enrollment = record.id;
                        self.record = Some(record);
                        self.gate = Gate::default();
                        (Response::Enrolled { enrollment, share }, true)
                    }
                    Err(failure) => (Response::Error(failure), false),
                }
            }
            Request::Confirm { enrollment } => match self.record.as_mut() {
                Some(r) if mine && r.id == enrollment => {
                    r.live = true;
                    (Response::Ok, true)
                }
                _ => (Response::Error(Failure::NotAllowed), false),
            },
            Request::Remove => {
                if mine {
                    self.record = None;
                    (Response::Ok, true)
                } else {
                    (Response::Error(Failure::NotAllowed), false)
                }
            }
            Request::Challenge => match self.usable(mine, host) {
                Err(outcome) => (Response::Outcome(outcome), false),
                Ok(()) => match self.gate.issue(now) {
                    Ok(nonce) => (Response::Challenge(nonce), false),
                    Err(refusal) => (Response::Outcome(refused(refusal)), false),
                },
            },
            Request::Approve { nonce, share } => {
                if let Err(outcome) = self.usable(mine, host) {
                    return (Response::Outcome(outcome), false);
                }
                if let Err(refusal) = self.gate.take(&nonce, now) {
                    return (Response::Outcome(refused(refusal)), false);
                }
                self.approve(&share, now, tpm, host)
            }
        }
    }

    /// Someone signed in or unlocked the session. Unless it was us, that is a local sign-in, so
    /// failures are forgiven.
    pub fn signed_in(&mut self, now: Instant) {
        if self
            .delivered_at
            .is_none_or(|t| now.duration_since(t) > OURS)
        {
            self.gate.local_sign_in();
        }
    }

    fn status(&self, caller: &Caller, host: &impl Host) -> Status {
        match &self.record {
            _ if host.policy_blocks() => Status::Blocked,
            Some(r) if r.sid == caller.sid => {
                if r.paused {
                    Status::Paused
                } else if !r.live {
                    Status::WaitingForPhone
                } else if self.gate.disabled() {
                    Status::Disabled
                } else {
                    Status::On
                }
            }
            _ => Status::Off,
        }
    }

    fn usable(&self, mine: bool, host: &impl Host) -> Result<(), UnlockOutcome> {
        match &self.record {
            Some(r) if mine && r.live && !host.policy_blocks() => {
                if r.paused {
                    Err(UnlockOutcome::PasswordRejected)
                } else if self.gate.disabled() {
                    Err(UnlockOutcome::Disabled)
                } else {
                    Ok(())
                }
            }
            _ => Err(UnlockOutcome::Unavailable),
        }
    }

    fn approve(
        &mut self,
        phone: &Share,
        now: Instant,
        tpm: &impl Tpm,
        host: &mut impl Host,
    ) -> (Response, bool) {
        let Some(record) = self.record.as_mut() else {
            return (Response::Outcome(UnlockOutcome::Unavailable), false);
        };
        let Some(computer) = tpm
            .unwrap(&record.wrapped)
            .ok()
            .and_then(|b| <[u8; SHARE_LEN]>::try_from(b.as_slice()).ok())
            .map(Share::from_bytes)
        else {
            return (Response::Outcome(UnlockOutcome::Unavailable), false);
        };
        let key = combine(&computer, phone);
        let Ok(password) = open_password(&key, record.sid.as_bytes(), &record.sealed) else {
            let outcome = if self.gate.fail(now) {
                UnlockOutcome::Disabled
            } else {
                UnlockOutcome::WrongShare
            };
            return (Response::Outcome(outcome), false);
        };
        let Ok(text) = std::str::from_utf8(&password) else {
            return (Response::Outcome(UnlockOutcome::Unavailable), false);
        };
        let credential = Credential {
            sid: record.sid.clone(),
            password: Zeroizing::new(text.to_owned()),
        };
        match host.deliver(credential) {
            Delivery::Accepted => {
                self.delivered_at = Some(now);
                (Response::Outcome(UnlockOutcome::Unlocked), false)
            }
            Delivery::Rejected => {
                record.paused = true;
                (Response::Outcome(UnlockOutcome::PasswordRejected), true)
            }
            Delivery::NoScreen => (Response::Outcome(UnlockOutcome::Unavailable), false),
        }
    }
}

fn enroll(
    caller: &Caller,
    password: &str,
    tpm: &impl Tpm,
    host: &impl Host,
) -> Result<(Record, Share), Failure> {
    if host.policy_blocks() {
        return Err(Failure::Policy);
    }
    host.check_password(&caller.user, password)?;
    let (key, computer, phone) = new_split_key().map_err(|_| Failure::Internal)?;
    let sealed = seal_password(&key, caller.sid.as_bytes(), password.as_bytes())
        .map_err(|_| Failure::Internal)?;
    let wrapped = tpm.wrap(computer.as_bytes()).map_err(|()| Failure::NoTpm)?;
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|_| Failure::Internal)?;
    let record = Record {
        id,
        sid: caller.sid.clone(),
        user: caller.user.clone(),
        sealed,
        wrapped,
        live: false,
        paused: false,
    };
    Ok((record, phone))
}

fn refused(refusal: Refusal) -> UnlockOutcome {
    match refusal {
        Refusal::Disabled => UnlockOutcome::Disabled,
        Refusal::Stale => UnlockOutcome::Stale,
    }
}

/// Stored form: each field as length (u32 LE) + bytes, then two flag bytes. Nothing secret in
/// the clear.
#[must_use]
pub fn encode_record(r: &Record) -> Vec<u8> {
    let mut out = Vec::new();
    for field in [
        &r.id[..],
        r.sid.as_bytes(),
        r.user.as_bytes(),
        &r.sealed,
        &r.wrapped,
    ] {
        out.extend_from_slice(&u32::try_from(field.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(field);
    }
    out.extend_from_slice(&[u8::from(r.live), u8::from(r.paused)]);
    out
}

/// Parses [`encode_record`] output; `None` for anything malformed.
#[must_use]
pub fn decode_record(mut b: &[u8]) -> Option<Record> {
    let mut fields: Vec<Vec<u8>> = Vec::new();
    for _ in 0..5 {
        let (len, rest) = b.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
        let (field, rest) = rest.split_at_checked(len)?;
        fields.push(field.to_vec());
        b = rest;
    }
    let [live, paused] = b else { return None };
    let mut it = fields.into_iter();
    Some(Record {
        id: it.next()?.try_into().ok()?,
        sid: String::from_utf8(it.next()?).ok()?,
        user: String::from_utf8(it.next()?).ok()?,
        sealed: it.next()?,
        wrapped: it.next()?,
        live: *live == 1,
        paused: *paused == 1,
    })
}
