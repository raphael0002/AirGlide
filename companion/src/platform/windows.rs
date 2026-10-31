//! Windows input injection with `SendInput`.
//!
//! This is the only module in the workspace with `unsafe` code. It is unavoidable: Win32 is a C
//! API and every call crosses the FFI boundary. Each block's `SAFETY` comment states why the call
//! is sound; all pointers passed point to live, correctly sized stack values.
#![allow(unsafe_code)]

use std::mem::size_of;
use std::ptr::null;

use airmouse_core::packet::{Button, PowerAction};
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
use windows_sys::Win32::System::Power::SetSuspendState;
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VK_0,
    VK_A, VK_ADD, VK_APPS, VK_BACK, VK_CAPITAL, VK_DECIMAL, VK_DELETE, VK_DIVIDE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP, VK_MULTIPLY,
    VK_NEXT, VK_NUMLOCK, VK_NUMPAD0, VK_NUMPAD1, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5,
    VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PAUSE, VK_PRIOR,
    VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SNAPSHOT,
    VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP, VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

use crate::cursor::Rect;
use crate::server::Desktop;
use crate::unlock_ipc::{Request, Response, SERVICE_PIPE, call};
use airmouse_core::packet::UnlockOutcome;
use airmouse_core::unlock::Share;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;

/// Injects into the interactive desktop of the current user.
#[derive(Debug, Default)]
pub struct Win32Desktop {
    last_cursor: (i32, i32),
    /// Events Windows refused, typically because an elevated window has focus (UIPI).
    blocked: u64,
}

impl Win32Desktop {
    /// Makes the process per-monitor DPI aware, so every coordinate is in physical pixels.
    ///
    /// # Errors
    ///
    /// Never on Windows; the signature matches the other platforms.
    pub fn new() -> Result<Self, String> {
        // SAFETY: takes a constant context handle and no pointers. It fails harmlessly if the
        // awareness was already set (for example by a manifest).
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        Ok(Self::default())
    }

    fn send(&mut self, dx: i32, dy: i32, flags: MOUSE_EVENT_FLAGS) {
        self.mouse(dx, dy, 0, flags);
    }

    fn mouse(&mut self, dx: i32, dy: i32, data: u32, flags: MOUSE_EVENT_FLAGS) {
        self.inject(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }

    fn keyboard(&mut self, vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) {
        self.inject(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        });
    }

    fn virtual_key(&mut self, vk: u16, extended: bool, pressed: bool) {
        let mut flags = if pressed { 0 } else { KEYEVENTF_KEYUP };
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        self.keyboard(vk, 0, flags);
    }

    fn inject(&mut self, input: INPUT) {
        let size = i32::try_from(size_of::<INPUT>()).unwrap_or(i32::MAX);
        // SAFETY: `input` is a fully initialised INPUT on the stack, we pass a count of 1 and
        // its exact size, and SendInput only reads it during the call.
        let sent = unsafe { SendInput(1, &raw const input, size) };
        if sent != 1 {
            self.blocked += 1;
        }
    }
}

/// Raises the calling thread to time-critical priority ("real-time thread").
pub fn raise_thread_priority() {
    // SAFETY: GetCurrentThread returns a pseudo-handle that is always valid for the calling
    // thread; SetThreadPriority takes it and a constant, no pointers.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
}

impl Desktop for Win32Desktop {
    fn blocked(&self) -> u64 {
        self.blocked
    }

    fn cursor(&mut self) -> (i32, i32) {
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: `p` is a valid, writable POINT for the duration of the call.
        if unsafe { GetCursorPos(&raw mut p) } != 0 {
            self.last_cursor = (p.x, p.y);
        }
        self.last_cursor
    }

    fn bounds(&mut self) -> Rect {
        // SAFETY: GetSystemMetrics takes a constant index and returns a value; no pointers.
        let metric = |index| unsafe { GetSystemMetrics(index) };
        Rect {
            left: metric(SM_XVIRTUALSCREEN),
            top: metric(SM_YVIRTUALSCREEN),
            width: metric(SM_CXVIRTUALSCREEN),
            height: metric(SM_CYVIRTUALSCREEN),
        }
    }

    fn power(&mut self, action: PowerAction) {
        let done = match action {
            // SAFETY: takes no arguments; it only asks Windows to show the lock screen.
            PowerAction::Lock => (unsafe { LockWorkStation() }) != 0,
            // SAFETY: three plain booleans (no hibernate, no forced suspend, wake events kept); no
            // pointers.
            PowerAction::Sleep => unsafe { SetSuspendState(false, false, false) },
        };
        if !done {
            self.blocked += 1;
        }
    }

    fn unlock_challenge(&mut self) -> Result<[u8; 32], UnlockOutcome> {
        match unlock_call(&Request::Challenge) {
            Ok(Response::Challenge(nonce)) => Ok(nonce),
            Ok(Response::Outcome(outcome)) => Err(outcome),
            _ => Err(UnlockOutcome::Unavailable),
        }
    }

    fn unlock_approve(&mut self, nonce: &[u8; 32], share: Share) -> UnlockOutcome {
        let request = Request::Approve {
            nonce: *nonce,
            share,
        };
        match unlock_call(&request) {
            Ok(Response::Outcome(outcome)) => outcome,
            _ => UnlockOutcome::Unavailable,
        }
    }

    fn enroll_ack(&mut self, enrollment: [u8; 16]) {
        let _ = unlock_call(&Request::Confirm { enrollment });
    }

    fn screen_at(&mut self, x: i32, y: i32) -> Rect {
        // SAFETY: MonitorFromPoint takes the point by value; with MONITOR_DEFAULTTONEAREST it
        // always returns a valid monitor handle.
        let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        let empty = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut info = MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
            rcMonitor: empty,
            rcWork: empty,
            dwFlags: 0,
        };
        // SAFETY: `info` is a live MONITORINFO whose cbSize is set, as the call requires; it
        // only writes inside that struct.
        if unsafe { GetMonitorInfoW(monitor, &raw mut info) } == 0 {
            return self.bounds();
        }
        let r = info.rcMonitor;
        Rect {
            left: r.left,
            top: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        }
    }

    fn move_to(&mut self, x: i32, y: i32) {
        let (nx, ny) = self.bounds().normalized((x, y));
        self.send(
            nx,
            ny,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        );
    }

    fn button(&mut self, button: Button, pressed: bool) {
        let flags = match (button, pressed) {
            (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (Button::Left, false) => MOUSEEVENTF_LEFTUP,
            (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
            (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        self.send(0, 0, flags);
    }

    fn wheel(&mut self, dx: i32, dy: i32) {
        // mouseData carries the signed delta in the u32 field, as the Win32 docs describe.
        if dy != 0 {
            self.mouse(0, 0, dy.cast_unsigned(), MOUSEEVENTF_WHEEL);
        }
        if dx != 0 {
            self.mouse(0, 0, dx.cast_unsigned(), MOUSEEVENTF_HWHEEL);
        }
    }

    fn key(&mut self, usage: u8, pressed: bool) {
        if let Some((vk, extended)) = vk_for_usage(usage) {
            self.virtual_key(vk, extended, pressed);
        }
    }

    fn consumer(&mut self, usage: u16, pressed: bool) {
        if let Some(vk) = vk_for_consumer(usage) {
            self.virtual_key(vk, true, pressed);
        }
    }

    fn text(&mut self, text: &str) {
        for c in text.chars() {
            match c {
                '\n' => self.tap(VK_RETURN),
                '\t' => self.tap(VK_TAB),
                _ => {
                    let mut units = [0u16; 2];
                    for &unit in c.encode_utf16(&mut units).iter() {
                        self.keyboard(0, unit, KEYEVENTF_UNICODE);
                        self.keyboard(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
                    }
                }
            }
        }
    }
}

impl Win32Desktop {
    fn tap(&mut self, vk: u16) {
        self.virtual_key(vk, false, true);
        self.virtual_key(vk, false, false);
    }
}

/// Windows virtual key (and whether it is an extended key) for a USB HID keyboard usage
/// (HID Usage Tables, Keyboard/Keypad page 0x07).
fn vk_for_usage(usage: u8) -> Option<(u16, bool)> {
    let plain = |vk: u16| Some((vk, false));
    let extended = |vk: u16| Some((vk, true));
    match usage {
        0x04..=0x1D => plain(VK_A + u16::from(usage - 0x04)),
        0x1E..=0x26 => plain(VK_0 + 1 + u16::from(usage - 0x1E)),
        0x27 => plain(VK_0),
        0x28 => plain(VK_RETURN),
        0x29 => plain(VK_ESCAPE),
        0x2A => plain(VK_BACK),
        0x2B => plain(VK_TAB),
        0x2C => plain(VK_SPACE),
        0x2D => plain(VK_OEM_MINUS),
        0x2E => plain(VK_OEM_PLUS),
        0x2F => plain(VK_OEM_4),
        0x30 => plain(VK_OEM_6),
        0x31 => plain(VK_OEM_5),
        0x33 => plain(VK_OEM_1),
        0x34 => plain(VK_OEM_7),
        0x35 => plain(VK_OEM_3),
        0x36 => plain(VK_OEM_COMMA),
        0x37 => plain(VK_OEM_PERIOD),
        0x38 => plain(VK_OEM_2),
        0x39 => plain(VK_CAPITAL),
        0x3A..=0x45 => plain(VK_F1 + u16::from(usage - 0x3A)),
        0x46 => extended(VK_SNAPSHOT),
        0x47 => plain(VK_SCROLL),
        0x48 => plain(VK_PAUSE),
        0x49 => extended(VK_INSERT),
        0x4A => extended(VK_HOME),
        0x4B => extended(VK_PRIOR),
        0x4C => extended(VK_DELETE),
        0x4D => extended(VK_END),
        0x4E => extended(VK_NEXT),
        0x4F => extended(VK_RIGHT),
        0x50 => extended(VK_LEFT),
        0x51 => extended(VK_DOWN),
        0x52 => extended(VK_UP),
        0x53 => extended(VK_NUMLOCK),
        0x54 => extended(VK_DIVIDE),
        0x55 => plain(VK_MULTIPLY),
        0x56 => plain(VK_SUBTRACT),
        0x57 => plain(VK_ADD),
        0x58 => extended(VK_RETURN),
        0x59..=0x61 => plain(VK_NUMPAD1 + u16::from(usage - 0x59)),
        0x62 => plain(VK_NUMPAD0),
        0x63 => plain(VK_DECIMAL),
        0x65 => extended(VK_APPS),
        0xE0 => plain(VK_LCONTROL),
        0xE1 => plain(VK_LSHIFT),
        0xE2 => plain(VK_LMENU),
        0xE3 => extended(VK_LWIN),
        0xE4 => extended(VK_RCONTROL),
        0xE5 => plain(VK_RSHIFT),
        0xE6 => extended(VK_RMENU),
        0xE7 => extended(VK_RWIN),
        _ => None,
    }
}

/// Windows media virtual key for a USB HID consumer usage (Consumer page 0x0C).
fn vk_for_consumer(usage: u16) -> Option<u16> {
    match usage {
        0xCD => Some(VK_MEDIA_PLAY_PAUSE),
        0xB5 => Some(VK_MEDIA_NEXT_TRACK),
        0xB6 => Some(VK_MEDIA_PREV_TRACK),
        0xB7 => Some(VK_MEDIA_STOP),
        0xE2 => Some(VK_VOLUME_MUTE),
        0xE9 => Some(VK_VOLUME_UP),
        0xEA => Some(VK_VOLUME_DOWN),
        _ => None,
    }
}

/// Where secrets live on this platform, for messages.
pub const SECURE_STORE: &str = "Windows Credential Manager";
/// What to do when [`input_allowed`] is false (it never is on Windows).
pub const INPUT_PERMISSION_HELP: &str = "";

/// Makes Windows Credential Manager the store behind [`crate::storage`].
///
/// # Errors
///
/// The store's error if Credential Manager is unavailable.
pub fn install_secure_store() -> Result<(), String> {
    let store = windows_native_keyring_store::Store::new().map_err(|e| e.to_string())?;
    keyring_core::set_default_store(store);
    Ok(())
}

/// The hardware address of the adapter with interface index `index` (what `if-addrs` reports).
#[must_use]
pub fn mac_address(_name: &str, index: Option<u32>) -> Option<[u8; 6]> {
    let index = index?;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    // The adapter list can grow between the sizing call and the real one: retry a few times.
    for _ in 0..3 {
        // u64 elements keep the buffer aligned for IP_ADAPTER_ADDRESSES_LH.
        let mut buf = vec![0u64; usize::try_from(size).ok()?.div_ceil(8)];
        let first = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `first` points to at least `size` writable, 8-aligned bytes; the call writes
        // no more than `size` and sets `size` to what it needs on ERROR_BUFFER_OVERFLOW.
        let rc = unsafe {
            GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, null(), first, &raw mut size)
        };
        if rc == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if rc != NO_ERROR {
            return None;
        }
        let mut node = first.cast_const();
        while !node.is_null() {
            // SAFETY: every node lives inside `buf`, which outlives this loop; the OS links the
            // list with valid pointers and ends it with null.
            let adapter = unsafe { &*node };
            // SAFETY: IfIndex is the member Windows fills for IPv4-capable adapters (Vista+).
            let if_index = unsafe { adapter.Anonymous1.Anonymous.IfIndex };
            if if_index == index {
                let mac: [u8; 6] = adapter.PhysicalAddress.get(..6)?.try_into().ok()?;
                return (adapter.PhysicalAddressLength == 6
                    && airmouse_core::wake::is_unicast_mac(&mac))
                .then_some(mac);
            }
            node = adapter.Next;
        }
        return None;
    }
    None
}

/// One request to the Remote Unlock service (`companion/unlock`), which runs as SYSTEM. Fails
/// when the service is not installed or not running.
///
/// # Errors
///
/// The pipe's error (not found when Remote Unlock is not installed) or a malformed reply.
pub fn unlock_call(request: &Request) -> std::io::Result<Response> {
    let mut pipe = open_system_pipe(SERVICE_PIPE)?;
    call(&mut pipe, request)
}

/// Opens a named pipe only if SYSTEM created it. Any local user can try to create a pipe of the
/// same name while the service is not running (to catch a password or a key share); its owner is
/// then that user, which no unprivileged user can change. The server may only identify, never
/// impersonate, this client.
///
/// # Errors
///
/// The open's error, or `PermissionDenied` when the pipe is not SYSTEM's.
pub fn open_system_pipe(name: &str) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    let pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(name)?;
    if owned_by_system(pipe.as_raw_handle()) {
        Ok(pipe)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the Remote Unlock pipe does not belong to SYSTEM",
        ))
    }
}

/// Whether the kernel object behind `handle` is owned by `LocalSystem`.
fn owned_by_system(handle: std::os::windows::io::RawHandle) -> bool {
    let mut owner: PSID = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: valid handle opened with read access (READ_CONTROL); `owner` points into `sd`,
    // which LocalFree releases below.
    let status = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &raw mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &raw mut sd,
        )
    };
    if status != 0 || owner.is_null() {
        return false;
    }
    // SAFETY: `owner` is a valid SID inside `sd`.
    let system = unsafe { IsWellKnownSid(owner, WinLocalSystemSid) } != 0;
    // SAFETY: frees the descriptor GetSecurityInfo allocated.
    unsafe { LocalFree(sd.cast()) };
    system
}

/// The computer's name as Windows reports it.
#[must_use]
pub fn computer_name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

/// Windows needs no permission to inject input (elevated windows aside, see [`Desktop::blocked`]).
#[must_use]
pub fn input_allowed() -> bool {
    true
}
