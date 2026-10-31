//! macOS input injection with Quartz events posted at the HID level (`CGEventPost`).
//! Posting needs the Accessibility permission: [`NativeDesktop::new`] asks for it through
//! `CGRequestPostEventAccess`, which shows the system prompt, and [`input_allowed`] checks it
//! with `CGPreflightPostEventAccess`. Secrets go to the login Keychain.
//!
//! Coordinates are in points (the global display space), which keeps the pointer's physical
//! speed the same on Retina and standard displays.
#![allow(unsafe_code)]

use std::time::{Duration, Instant};

use airmouse_core::packet::{Button, PowerAction};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGEvent, CGEventField, CGEventFlags, CGEventSource,
    CGEventSourceStateID, CGEventTapLocation, CGEventType, CGGetActiveDisplayList, CGMouseButton,
    CGPreflightPostEventAccess, CGRequestPostEventAccess, CGScrollEventUnit,
};

use crate::cursor::Rect;
use crate::keymap::{mac_key, mac_media_key};
use crate::server::Desktop;

/// Where secrets live on this platform, for messages.
pub const SECURE_STORE: &str = "the macOS Keychain";
/// What to do when [`input_allowed`] is false.
pub const INPUT_PERMISSION_HELP: &str = "AirGlide needs permission to control the pointer and \
     keyboard. Allow it in System Settings > Privacy & Security > Accessibility, then start the \
     companion again.";

/// Pixels per wheel notch (120 protocol units) for smooth pixel scrolling.
const PIXELS_PER_NOTCH: i32 = 40;
/// Presses this close in space count towards a double or triple click.
const CLICK_SLOP: i32 = 4;
/// `CGEventKeyboardSetUnicodeString` takes at most 20 UTF-16 units per event.
const UNICODE_CHUNK: usize = 20;
/// `NSEventSubtype` for system-defined auxiliary (media) key events (`NX_SUBTYPE_AUX_CONTROL_BUTTONS`).
const AUX_CONTROL_BUTTONS: i16 = 8;
/// Held-modifier flags for each HID modifier usage 0xE0-0xE7 (left then right).
const MODIFIER_FLAGS: [CGEventFlags; 8] = [
    CGEventFlags::MaskControl,
    CGEventFlags::MaskShift,
    CGEventFlags::MaskAlternate,
    CGEventFlags::MaskCommand,
    CGEventFlags::MaskControl,
    CGEventFlags::MaskShift,
    CGEventFlags::MaskAlternate,
    CGEventFlags::MaskCommand,
];

/// Posts mouse and keyboard events for the logged-in user.
#[derive(Debug)]
pub struct NativeDesktop {
    source: Option<CFRetained<CGEventSource>>,
    held: [bool; 3],
    modifiers: [bool; 8],
    last_press: Option<(Instant, Button, (i32, i32))>,
    clicks: i64,
    double_click: Duration,
    failed: u64,
}

impl NativeDesktop {
    /// Asks for the Accessibility permission if it is missing (macOS shows its prompt once);
    /// events are dropped by the OS until the user allows it.
    ///
    /// # Errors
    ///
    /// Never; the signature matches the other platforms.
    pub fn new() -> Result<Self, String> {
        if !CGPreflightPostEventAccess() {
            CGRequestPostEventAccess();
        }
        Ok(Self {
            source: CGEventSource::new(CGEventSourceStateID::HIDSystemState),
            held: [false; 3],
            modifiers: [false; 8],
            last_press: None,
            clicks: 0,
            double_click: Duration::from_secs_f64(NSEvent::doubleClickInterval().clamp(0.1, 5.0)),
            failed: 0,
        })
    }

    fn flags(&self) -> CGEventFlags {
        self.modifiers
            .iter()
            .zip(MODIFIER_FLAGS)
            .filter(|(held, _)| **held)
            .fold(CGEventFlags(0), |all, (_, flag)| all | flag)
    }

    fn post(&mut self, event: Option<CFRetained<CGEvent>>) {
        match event {
            Some(event) => {
                CGEvent::set_flags(Some(&event), self.flags());
                CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
            }
            None => self.failed += 1,
        }
    }

    fn location() -> CGPoint {
        let here = CGEvent::new(None);
        CGEvent::location(here.as_deref())
    }

    fn mouse(
        &mut self,
        kind: CGEventType,
        at: CGPoint,
        button: CGMouseButton,
    ) -> Option<CFRetained<CGEvent>> {
        CGEvent::new_mouse_event(self.source.as_deref(), kind, at, button)
    }

    fn key_event(&mut self, code: u16, pressed: bool) {
        let event = CGEvent::new_keyboard_event(self.source.as_deref(), code, pressed);
        self.post(event);
    }

    /// Click count for a press: macOS recognises double clicks by this field, not by timing.
    fn click_state(&mut self, button: Button, at: (i32, i32)) -> i64 {
        let now = Instant::now();
        let repeat = self.last_press.is_some_and(|(t, b, p)| {
            b == button
                && now.duration_since(t) <= self.double_click
                && (p.0 - at.0).abs() <= CLICK_SLOP
                && (p.1 - at.1).abs() <= CLICK_SLOP
        });
        self.clicks = if repeat { self.clicks + 1 } else { 1 };
        self.last_press = Some((now, button, at));
        self.clicks
    }
}

/// The active displays' rectangles in global points.
fn displays() -> Vec<CGRect> {
    let mut ids: [CGDirectDisplayID; 16] = [0; 16];
    let mut count = 0u32;
    // SAFETY: `ids` holds 16 entries and 16 is passed as the maximum, so the call writes at most
    // 16 IDs; `count` is a live u32 the call sets to the number written.
    let _ = unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &raw mut count) };
    let shown = ids.get(..count as usize).unwrap_or_default();
    shown.iter().map(|id| CGDisplayBounds(*id)).collect()
}

fn rect(left: f64, top: f64, width: f64, height: f64) -> Rect {
    let (l, t) = pixel(CGPoint::new(left, top));
    let (r, b) = pixel(CGPoint::new(left + width, top + height));
    Rect {
        left: l,
        top: t,
        width: r - l,
        height: b - t,
    }
}

fn point((x, y): (i32, i32)) -> CGPoint {
    CGPoint::new(f64::from(x), f64::from(y))
}

#[allow(clippy::cast_possible_truncation)] // Display coordinates are far inside i32.
fn pixel(p: CGPoint) -> (i32, i32) {
    (p.x.round() as i32, p.y.round() as i32)
}

impl Desktop for NativeDesktop {
    fn blocked(&self) -> u64 {
        self.failed
    }

    fn cursor(&mut self) -> (i32, i32) {
        pixel(Self::location())
    }

    /// `pmset`: sleeping the display locks when "Require password after sleep" is on (the
    /// default); `sleepnow` sleeps the Mac.
    fn power(&mut self, action: PowerAction) {
        let arg = match action {
            PowerAction::Lock => "displaysleepnow",
            PowerAction::Sleep => "sleepnow",
        };
        if std::process::Command::new("/usr/bin/pmset")
            .arg(arg)
            .status()
            .map_or(true, |s| !s.success())
        {
            self.failed += 1;
        }
    }

    fn screen_at(&mut self, x: i32, y: i32) -> Rect {
        let at = point((x, y));
        displays()
            .into_iter()
            .find(|r| {
                at.x >= r.origin.x
                    && at.y >= r.origin.y
                    && at.x < r.origin.x + r.size.width
                    && at.y < r.origin.y + r.size.height
            })
            .map_or_else(
                || self.bounds(),
                |r| rect(r.origin.x, r.origin.y, r.size.width, r.size.height),
            )
    }

    /// The union of all active displays, in global points.
    fn bounds(&mut self) -> Rect {
        let rects = displays();
        let Some(first) = rects.first() else {
            return Rect {
                left: 0,
                top: 0,
                width: 1,
                height: 1,
            };
        };
        let (mut left, mut top) = (first.origin.x, first.origin.y);
        let (mut right, mut bottom) = (left + first.size.width, top + first.size.height);
        for r in &rects {
            left = left.min(r.origin.x);
            top = top.min(r.origin.y);
            right = right.max(r.origin.x + r.size.width);
            bottom = bottom.max(r.origin.y + r.size.height);
        }
        rect(left, top, right - left, bottom - top)
    }

    fn move_to(&mut self, x: i32, y: i32) {
        let from = Self::location();
        let (kind, button) = match self.held {
            [true, _, _] => (CGEventType::LeftMouseDragged, CGMouseButton::Left),
            [_, true, _] => (CGEventType::RightMouseDragged, CGMouseButton::Right),
            [_, _, true] => (CGEventType::OtherMouseDragged, CGMouseButton::Center),
            _ => (CGEventType::MouseMoved, CGMouseButton::Left),
        };
        let event = self.mouse(kind, point((x, y)), button);
        if let Some(e) = &event {
            // Games and 3D apps read deltas rather than positions.
            let (fx, fy) = pixel(from);
            CGEvent::set_integer_value_field(
                Some(e),
                CGEventField::MouseEventDeltaX,
                i64::from(x - fx),
            );
            CGEvent::set_integer_value_field(
                Some(e),
                CGEventField::MouseEventDeltaY,
                i64::from(y - fy),
            );
        }
        self.post(event);
    }

    fn button(&mut self, button: Button, pressed: bool) {
        let at = Self::location();
        let (index, kind, cg_button) = match (button, pressed) {
            (Button::Left, true) => (0, CGEventType::LeftMouseDown, CGMouseButton::Left),
            (Button::Left, false) => (0, CGEventType::LeftMouseUp, CGMouseButton::Left),
            (Button::Right, true) => (1, CGEventType::RightMouseDown, CGMouseButton::Right),
            (Button::Right, false) => (1, CGEventType::RightMouseUp, CGMouseButton::Right),
            (Button::Middle, true) => (2, CGEventType::OtherMouseDown, CGMouseButton::Center),
            (Button::Middle, false) => (2, CGEventType::OtherMouseUp, CGMouseButton::Center),
        };
        if let Some(h) = self.held.get_mut(index) {
            *h = pressed;
        }
        let clicks = if pressed {
            self.click_state(button, pixel(at))
        } else {
            self.clicks
        };
        let event = self.mouse(kind, at, cg_button);
        if let Some(e) = &event {
            CGEvent::set_integer_value_field(Some(e), CGEventField::MouseEventClickState, clicks);
        }
        self.post(event);
    }

    fn wheel(&mut self, dx: i32, dy: i32) {
        let event = CGEvent::new_scroll_wheel_event2(
            self.source.as_deref(),
            CGScrollEventUnit::Pixel,
            2,
            dy * PIXELS_PER_NOTCH / 120,
            dx * PIXELS_PER_NOTCH / 120,
            0,
        );
        self.post(event);
    }

    fn key(&mut self, usage: u8, pressed: bool) {
        if let Some(m) = usage
            .checked_sub(0xE0)
            .and_then(|i| self.modifiers.get_mut(usize::from(i)))
        {
            *m = pressed;
        }
        if let Some(code) = mac_key(usage) {
            self.key_event(code, pressed);
        }
    }

    /// Media keys are system-defined `NSEvent`s (auxiliary control buttons), not key codes.
    fn consumer(&mut self, usage: u16, pressed: bool) {
        let Some(key) = mac_media_key(usage) else {
            return;
        };
        let state: u32 = if pressed { 0xA } else { 0xB };
        let data1 = isize::try_from((key << 16) | (state << 8)).unwrap_or_default();
        let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::SystemDefined,
            CGPoint::new(0.0, 0.0),
            NSEventModifierFlags(usize::try_from(state << 8).unwrap_or_default()),
            0.0,
            0,
            None,
            AUX_CONTROL_BUTTONS,
            data1,
            -1,
        );
        let cg = event.and_then(|e| e.CGEvent());
        match cg {
            Some(cg) => CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&cg)),
            None => self.failed += 1,
        }
    }

    /// Types any Unicode text, whatever the keyboard layout.
    fn text(&mut self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut start = 0;
        while start < units.len() {
            let mut end = (start + UNICODE_CHUNK).min(units.len());
            // Never split a surrogate pair across two events.
            if end < units.len()
                && units
                    .get(end - 1)
                    .is_some_and(|u| (0xD800..0xDC00).contains(u))
            {
                end -= 1;
            }
            let chunk = units.get(start..end).unwrap_or_default();
            for pressed in [true, false] {
                let event = CGEvent::new_keyboard_event(self.source.as_deref(), 0, pressed);
                if let Some(e) = &event {
                    // SAFETY: `chunk` is a live slice of `chunk.len()` UTF-16 units; the call
                    // copies them into the event before returning.
                    unsafe {
                        CGEvent::keyboard_set_unicode_string(
                            Some(e),
                            chunk.len() as _,
                            chunk.as_ptr(),
                        );
                    }
                }
                self.post(event);
            }
            start = end;
        }
    }
}

/// Makes the login Keychain the store behind [`crate::storage`].
///
/// # Errors
///
/// The store's error if the Keychain is unavailable.
pub fn install_secure_store() -> Result<(), String> {
    let store = apple_native_keyring_store::keychain::Store::new().map_err(|e| e.to_string())?;
    keyring_core::set_default_store(store);
    Ok(())
}

/// The computer's Bonjour name (System Settings > General > Sharing).
#[must_use]
pub fn computer_name() -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "LocalHostName"])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Whether the user has allowed AirGlide to post input events (Accessibility).
#[must_use]
pub fn input_allowed() -> bool {
    CGPreflightPostEventAccess()
}

/// A no-op on macOS: the default scheduling of an interactive process already suits the loop.
pub fn raise_thread_priority() {}

/// The hardware address of interface `name`, from `ifconfig` (its "ether" line).
// parses ifconfig output, stable since 10.x; switch to getifaddrs AF_LINK if it changes.
#[must_use]
pub fn mac_address(name: &str, _index: Option<u32>) -> Option<[u8; 6]> {
    let out = std::process::Command::new("/sbin/ifconfig")
        .arg(name)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| line.trim().strip_prefix("ether "))
        .and_then(|mac| airmouse_core::wake::parse_mac(mac.trim()))
}
