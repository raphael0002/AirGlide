//! What the tray window shows, built from the runtime's notices, and the checks on what the
//! window may ask for. The window is untrusted input like any other: it can only answer a phone
//! that is actually waiting, and only forget a phone that is actually paired.

use std::collections::VecDeque;
use std::net::SocketAddr;

use airmouse_companion::jitter::UNEVEN_HINT;
use airmouse_companion::runtime::{Command, Notice};
use airmouse_companion::server::PAIRING_WINDOW;
use airmouse_core::packet::UnlockOutcome;
use airmouse_core::pairing::{Pairing, hex, unhex};
use qrcode::QrCode;
use qrcode::render::svg;
use serde::Serialize;

/// The most recent problems kept for the window.
pub const MAX_WARNINGS: usize = 5;
/// Hex digits of a key shown to people (64 bits: enough to tell phones apart).
const SHORT_KEY: usize = 16;

/// What applying a notice asks of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Nothing beyond refreshing the window.
    None,
    /// Bring the window up: a phone is waiting for an answer, or a code was asked for.
    ShowWindow,
    /// Show (true) or hide the presentation spotlight.
    Spotlight(bool),
}

/// A pairing code ready to show.
#[derive(Clone, Debug, Serialize)]
pub struct PairingView {
    /// The QR code as an SVG document.
    pub qr_svg: String,
    /// Manual entry: address, port, key and token.
    pub host: String,
    /// Manual entry: port.
    pub port: u16,
    /// Manual entry: the companion's key (hex).
    pub key: String,
    /// Manual entry: the one-time token (hex).
    pub token: String,
    /// How long the code works.
    pub minutes: u64,
    /// The whole code as text (the QR code's content), for "Copy pairing code".
    pub uri: String,
}

/// A phone waiting for Allow or Don't allow.
#[derive(Clone, Debug, Serialize)]
pub struct PendingView {
    /// Full key (hex), echoed back with the answer.
    pub phone: String,
    /// Shortened key for people.
    pub short: String,
    /// Its IP address.
    pub from: String,
}

/// A paired phone.
#[derive(Clone, Debug, Serialize)]
pub struct PhoneView {
    /// Full key (hex), echoed back to forget it.
    pub key: String,
    /// Shortened key for people.
    pub short: String,
}

/// The phone in control right now.
#[derive(Clone, Debug, Serialize)]
pub struct ConnectedView {
    /// Shortened key for people.
    pub short: String,
    /// Its IP address.
    pub from: String,
}

/// How evenly the phone's packets arrive.
#[derive(Clone, Debug, Serialize)]
pub struct LinkView {
    /// 95% of packets arrive within this much extra delay, in milliseconds (one decimal).
    pub p95_ms: String,
    /// What to do about it, when the link is uneven.
    pub hint: Option<String>,
}

/// Everything the window shows. Holds no input content: notices never carry any.
#[derive(Clone, Debug, Serialize)]
pub struct UiState {
    /// This computer's name, as phones see it.
    pub name: String,
    /// Where the companion listens, once it does.
    pub address: Option<String>,
    /// The private-VPN (Tailscale) address phones can use away from home, if any.
    pub remote: Option<String>,
    /// The pairing code on screen, if any.
    pub pairing: Option<PairingView>,
    /// Phones waiting for an answer, oldest first.
    pub pending: Vec<PendingView>,
    /// Approved phones.
    pub paired: Vec<PhoneView>,
    /// The phone in control, if any.
    pub connected: Option<ConnectedView>,
    /// The connected phone's latest link report.
    pub link: Option<LinkView>,
    /// Recent problems, newest last.
    pub warnings: VecDeque<String>,
    /// Why the companion is not running, if it is not.
    pub error: Option<String>,
    /// What the user must allow before input works, if anything.
    pub permission: Option<String>,
    /// Whether the app starts at login (`None` until known).
    pub autostart: Option<bool>,
    /// Remote Unlock on this computer.
    pub unlock: UnlockView,
}

/// Remote Unlock as the window shows it.
#[derive(Clone, Debug, Default, Serialize)]
pub struct UnlockView {
    /// "missing" (service not installed), "broken" (installed but not answering), "off", "phone" (waiting for the phone to store its
    /// share), "on", "paused", "disabled" (too many failures) or "blocked" (no TPM or policy).
    pub state: &'static str,
    /// The last setup problem, in words.
    pub error: Option<String>,
    /// The latest remote unlock attempt, for the banner and the activity line.
    pub last: Option<UnlockAttempt>,
}

/// One remote unlock attempt.
#[derive(Clone, Debug, Serialize)]
pub struct UnlockAttempt {
    /// Shortened phone key.
    pub phone: String,
    /// Whether the computer unlocked.
    pub unlocked: bool,
    /// What happened, in words.
    pub outcome: String,
    /// When, in Unix milliseconds (the window formats it in local time).
    pub at_ms: u64,
}

fn unlock_words(outcome: UnlockOutcome) -> &'static str {
    match outcome {
        UnlockOutcome::Unlocked => "Unlocked remotely",
        UnlockOutcome::Disabled => {
            "Refused: too many failed attempts. Sign in here to turn Remote Unlock back on."
        }
        UnlockOutcome::Stale => "Refused: the request had expired",
        UnlockOutcome::WrongShare => "Refused: the phone's key did not match",
        UnlockOutcome::Unavailable => "Refused: Remote Unlock is not available",
        UnlockOutcome::PasswordRejected => {
            "Windows refused the stored password. Set up Remote Unlock again."
        }
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn short(key: &[u8; 32]) -> String {
    hex(key).chars().take(SHORT_KEY).collect()
}

fn key(hex_key: &str) -> Option<[u8; 32]> {
    unhex(hex_key).ok()
}

impl UiState {
    /// Nothing running yet.
    #[must_use]
    pub fn new(name: String) -> Self {
        Self {
            name,
            address: None,
            remote: None,
            pairing: None,
            pending: Vec::new(),
            paired: Vec::new(),
            connected: None,
            link: None,
            warnings: VecDeque::new(),
            error: None,
            permission: None,
            autostart: None,
            unlock: UnlockView {
                state: "missing",
                error: None,
                last: None,
            },
        }
    }

    /// The companion is listening here.
    pub fn set_address(&mut self, addr: SocketAddr) {
        self.address = Some(addr.to_string());
    }

    /// Records a problem, keeping only the latest few.
    pub fn warn(&mut self, warning: String) {
        if self.warnings.len() == MAX_WARNINGS {
            self.warnings.pop_front();
        }
        self.warnings.push_back(warning);
    }

    /// Updates the view from a runtime notice.
    pub fn apply(&mut self, notice: Notice) -> Effect {
        match notice {
            Notice::PairingCode { uri } => {
                let Some(view) = pairing_view(&uri) else {
                    return Effect::None;
                };
                self.pairing = Some(view);
                return Effect::ShowWindow;
            }
            Notice::ApprovalNeeded { phone, from } => {
                let phone_hex = hex(&phone);
                if !self.pending.iter().any(|p| p.phone == phone_hex) {
                    self.pending.push(PendingView {
                        phone: phone_hex,
                        short: short(&phone),
                        from: from.ip().to_string(),
                    });
                }
                return Effect::ShowWindow;
            }
            Notice::Connected { phone, from } => {
                let phone_hex = hex(&phone);
                self.pending.retain(|p| p.phone != phone_hex);
                self.pairing = None;
                self.connected = Some(ConnectedView {
                    short: short(&phone),
                    from: from.ip().to_string(),
                });
            }
            Notice::Paired(keys) => {
                self.paired = keys
                    .iter()
                    .map(|k| PhoneView {
                        key: hex(k),
                        short: short(k),
                    })
                    .collect();
                if let Some(c) = &self.connected
                    && !self.paired.iter().any(|p| p.short == c.short)
                {
                    self.connected = None;
                }
            }
            Notice::RateLimited { from } => {
                self.warn(format!(
                    "Too many connection attempts from {}; slowed down.",
                    from.ip()
                ));
            }
            Notice::ReplayRejected => self.warn("Ignored a replayed connection attempt.".into()),
            Notice::ReleasedHeldButtons => {
                self.warn("The phone went quiet; held buttons and keys were released.".into());
            }
            Notice::InjectionBlocked => self.warn(
                "The system blocked input (on Windows: an app running as administrator has focus)."
                    .into(),
            ),
            Notice::SaveFailed(e) => self.warn(format!("Could not save paired phones: {e}")),
            Notice::PairingFailed => self.warn("Could not make a pairing code. Try again.".into()),
            Notice::Spotlight(on) => return Effect::Spotlight(on),
            Notice::Unlock { phone, outcome } => {
                let unlocked = outcome == UnlockOutcome::Unlocked;
                if outcome == UnlockOutcome::PasswordRejected {
                    self.unlock.state = "paused";
                }
                self.unlock.last = Some(UnlockAttempt {
                    phone: short(&phone),
                    unlocked,
                    outcome: unlock_words(outcome).to_owned(),
                    at_ms: unix_ms(),
                });
                // The banner: whoever sits at the computer sees that it was unlocked remotely.
                return Effect::ShowWindow;
            }
            Notice::Enrolled(_) => self.unlock.state = "on",
            Notice::PhoneGone => {
                self.connected = None;
                self.link = None;
            }
            Notice::LinkQuality(report) => {
                // Tenths of a millisecond, rounded half up.
                let tenths = (report.p95_us + 50) / 100;
                self.link = Some(LinkView {
                    p95_ms: format!("{}.{}", tenths / 10, tenths % 10),
                    hint: report.is_uneven().then(|| UNEVEN_HINT.to_owned()),
                });
            }
        }
        Effect::None
    }

    /// The command for the user's answer, if `phone` is waiting for one.
    pub fn answer(&mut self, phone: &str, allow: bool) -> Option<Command> {
        let key = key(phone)?;
        let index = self.pending.iter().position(|p| p.phone == phone)?;
        self.pending.remove(index);
        Some(if allow {
            // Approving uses the code up (Server::approve): stop showing it.
            self.pairing = None;
            Command::Approve(key)
        } else {
            Command::Deny(key)
        })
    }

    /// The command to forget `phone`, if it is paired.
    #[must_use]
    pub fn forget(&self, phone: &str) -> Option<Command> {
        let key = key(phone)?;
        self.paired
            .iter()
            .any(|p| p.key == phone)
            .then_some(Command::Forget(key))
    }
}

fn pairing_view(uri: &str) -> Option<PairingView> {
    let pairing = Pairing::parse(uri).ok()?;
    let qr_svg = QrCode::new(uri.as_bytes())
        .ok()?
        .render::<svg::Color<'_>>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .build();
    Some(PairingView {
        qr_svg,
        host: pairing.host.to_string(),
        port: pairing.port,
        key: hex(&pairing.key),
        token: hex(&pairing.token),
        minutes: PAIRING_WINDOW.as_secs() / 60,
        uri: uri.to_owned(),
    })
}
