//! Linux input injection through a kernel `uinput` virtual device (works on X11 and
//! Wayland alike, unlike display-server APIs). Opening `/dev/uinput` needs the udev rule the
//! packages install (`companion/packaging/linux/70-airmouse-uinput.rules`); the companion never
//! runs as root. Secrets go to the desktop's Secret Service keyring.
//!
//! No `unsafe` here: the `evdev` crate wraps the uinput ioctls.

use std::fs::OpenOptions;
use std::io;

use airmouse_core::packet::{Button, PowerAction};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode};

use crate::cursor::Rect;
use crate::keymap::{linux_key, linux_media_key, us_key};
use crate::server::Desktop;

/// Where secrets live on this platform, for messages.
pub const SECURE_STORE: &str = "the Secret Service keyring";
/// What to do when [`input_allowed`] is false.
pub const INPUT_PERMISSION_HELP: &str = "AirGlide cannot open /dev/uinput. Install the AirGlide \
     package (it adds a udev rule giving the logged-in user access), then log out and back in.";

const UINPUT: &str = "/dev/uinput";
/// One wheel notch in the hi-res scroll units the kernel and the protocol share.
const NOTCH: i32 = 120;
const SHIFT: u8 = 0xE1;

/// A virtual mouse and keyboard. uinput is relative-only, so the cursor position is the
/// companion's own model; the desktop's pointer acceleration applies on top of the phone's.
#[derive(Debug)]
pub struct NativeDesktop {
    device: VirtualDevice,
    position: (i32, i32),
    wheel_remainder: (i32, i32),
    failed: u64,
}

impl NativeDesktop {
    /// Creates the virtual device.
    ///
    /// # Errors
    ///
    /// A user-facing reason if `/dev/uinput` cannot be opened, usually because the udev rule is
    /// missing or the user has not logged in again since installing it.
    pub fn new() -> Result<Self, String> {
        Self::create().map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound => format!(
                "cannot open {UINPUT} ({e}). Install the AirGlide package (it adds a udev rule \
                 giving the logged-in user access), then log out and back in."
            ),
            _ => format!("cannot create the virtual input device: {e}"),
        })
    }

    fn create() -> io::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for code in (0..=u8::MAX).filter_map(linux_key) {
            keys.insert(KeyCode::new(code));
        }
        for code in (0..=0x3FF).filter_map(linux_media_key) {
            keys.insert(KeyCode::new(code));
        }
        for button in [KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE] {
            keys.insert(button);
        }
        let mut axes = AttributeSet::<RelativeAxisCode>::new();
        for axis in [
            RelativeAxisCode::REL_X,
            RelativeAxisCode::REL_Y,
            RelativeAxisCode::REL_WHEEL,
            RelativeAxisCode::REL_HWHEEL,
            RelativeAxisCode::REL_WHEEL_HI_RES,
            RelativeAxisCode::REL_HWHEEL_HI_RES,
        ] {
            axes.insert(axis);
        }
        let device = VirtualDevice::builder()?
            .name("AirGlide")
            .with_keys(&keys)?
            .with_relative_axes(&axes)?
            .build()?;
        Ok(Self {
            device,
            position: (0, 0),
            wheel_remainder: (0, 0),
            failed: 0,
        })
    }

    fn emit(&mut self, events: &[InputEvent]) {
        if self.device.emit(events).is_err() {
            self.failed += 1;
        }
    }

    fn press(&mut self, code: u16, pressed: bool) {
        self.emit(&[InputEvent::new(EventType::KEY.0, code, i32::from(pressed))]);
    }

    fn relative(axis: RelativeAxisCode, value: i32) -> InputEvent {
        InputEvent::new(EventType::RELATIVE.0, axis.0, value)
    }

    fn tap_us_key(&mut self, usage: u8, shift: bool) {
        let (Some(code), Some(shift_code)) = (linux_key(usage), linux_key(SHIFT)) else {
            return;
        };
        if shift {
            self.press(shift_code, true);
        }
        self.press(code, true);
        self.press(code, false);
        if shift {
            self.press(shift_code, false);
        }
    }
}

impl Desktop for NativeDesktop {
    fn blocked(&self) -> u64 {
        self.failed
    }

    fn cursor(&mut self) -> (i32, i32) {
        self.position
    }

    /// No edges: a relative device cannot know them, and the desktop clamps the real cursor.
    fn bounds(&mut self) -> Rect {
        Rect {
            left: i32::MIN / 4,
            top: i32::MIN / 4,
            width: i32::MAX / 2,
            height: i32::MAX / 2,
        }
    }

    /// systemd-logind: lock the session, or suspend (allowed for the active local user by the
    /// default polkit rules).
    fn power(&mut self, action: PowerAction) {
        let (program, args): (&str, &[&str]) = match action {
            PowerAction::Lock => ("/usr/bin/loginctl", &["lock-session"]),
            PowerAction::Sleep => ("/usr/bin/systemctl", &["suspend"]),
        };
        let ok = std::process::Command::new(program)
            .args(args)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            self.failed += 1;
        }
    }

    /// Unknown: a relative device cannot see screens, so recentering leaves the cursor where it is
    /// rather than jumping somewhere arbitrary.
    fn screen_at(&mut self, x: i32, y: i32) -> Rect {
        Rect {
            left: x,
            top: y,
            width: 0,
            height: 0,
        }
    }

    fn move_to(&mut self, x: i32, y: i32) {
        let dx = x.saturating_sub(self.position.0);
        let dy = y.saturating_sub(self.position.1);
        self.position = (x, y);
        self.emit(&[
            Self::relative(RelativeAxisCode::REL_X, dx),
            Self::relative(RelativeAxisCode::REL_Y, dy),
        ]);
    }

    fn button(&mut self, button: Button, pressed: bool) {
        let code = match button {
            Button::Left => KeyCode::BTN_LEFT,
            Button::Right => KeyCode::BTN_RIGHT,
            Button::Middle => KeyCode::BTN_MIDDLE,
        };
        self.press(code.code(), pressed);
    }

    /// Hi-res wheel events for smooth scrolling, plus whole notches for older applications.
    fn wheel(&mut self, dx: i32, dy: i32) {
        let (rx, ry) = self.wheel_remainder;
        let (sx, sy) = (rx.saturating_add(dx), ry.saturating_add(dy));
        self.wheel_remainder = (sx % NOTCH, sy % NOTCH);
        let mut events = Vec::with_capacity(4);
        if dy != 0 {
            events.push(Self::relative(RelativeAxisCode::REL_WHEEL_HI_RES, dy));
        }
        if dx != 0 {
            events.push(Self::relative(RelativeAxisCode::REL_HWHEEL_HI_RES, dx));
        }
        if sy / NOTCH != 0 {
            events.push(Self::relative(RelativeAxisCode::REL_WHEEL, sy / NOTCH));
        }
        if sx / NOTCH != 0 {
            events.push(Self::relative(RelativeAxisCode::REL_HWHEEL, sx / NOTCH));
        }
        if !events.is_empty() {
            self.emit(&events);
        }
    }

    fn key(&mut self, usage: u8, pressed: bool) {
        if let Some(code) = linux_key(usage) {
            self.press(code, pressed);
        }
    }

    fn consumer(&mut self, usage: u16, pressed: bool) {
        if let Some(code) = linux_media_key(usage) {
            self.press(code, pressed);
        }
    }

    /// Typed with US-layout keys: uinput can only press keys, so characters without one are
    /// skipped (Windows and macOS type any Unicode text).
    fn text(&mut self, text: &str) {
        for (usage, shift) in text.chars().filter_map(us_key) {
            self.tap_us_key(usage, shift);
        }
    }
}

/// Makes the desktop's Secret Service keyring (GNOME Keyring, `KWallet`) the store behind
/// [`crate::storage`].
///
/// # Errors
///
/// The store's error if no Secret Service is running.
pub fn install_secure_store() -> Result<(), String> {
    let store = zbus_secret_service_keyring_store::Store::new().map_err(|e| e.to_string())?;
    keyring_core::set_default_store(store);
    Ok(())
}

/// The kernel's host name.
#[must_use]
pub fn computer_name() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_owned())
}

/// Whether this user may open `/dev/uinput` (the udev rule is installed and active).
#[must_use]
pub fn input_allowed() -> bool {
    OpenOptions::new().write(true).open(UINPUT).is_ok()
}

/// A no-op on Linux: raising scheduling priority needs privileges the companion does not ask for.
pub fn raise_thread_priority() {}

/// The hardware address of interface `name`, as the kernel lists it in sysfs.
#[must_use]
pub fn mac_address(name: &str, _index: Option<u32>) -> Option<[u8; 6]> {
    // Interface names never contain '/', but the path must not escape /sys/class/net either way.
    if name.contains(['/', '.']) {
        return None;
    }
    let text = std::fs::read_to_string(format!("/sys/class/net/{name}/address")).ok()?;
    airmouse_core::wake::parse_mac(text.trim())
}
