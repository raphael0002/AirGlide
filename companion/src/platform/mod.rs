//! The OS-specific half of the companion: input injection, secure storage and naming. Every
//! platform module exports the same items:
//!
//! - `NativeDesktop`, the [`crate::server::Desktop`] that injects input (`new()` fails with a
//!   user-facing reason when the OS denies access);
//! - `install_secure_store()` and `SECURE_STORE`, the keychain behind [`crate::storage`];
//! - `input_allowed()` and `INPUT_PERMISSION_HELP`, the OS permission to inject input;
//! - `computer_name()`, `raise_thread_priority()` and `mac_address()` (Wake-on-LAN).
//!
//! These are the only modules allowed `unsafe` code: each OS API is C, every call crosses the FFI
//! boundary, and each block carries a `SAFETY` comment.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{
    INPUT_PERMISSION_HELP, NativeDesktop, SECURE_STORE, computer_name, input_allowed,
    install_secure_store, mac_address, raise_thread_priority,
};
#[cfg(target_os = "macos")]
pub use macos::{
    INPUT_PERMISSION_HELP, NativeDesktop, SECURE_STORE, computer_name, input_allowed,
    install_secure_store, mac_address, raise_thread_priority,
};
#[cfg(windows)]
pub use windows::{
    INPUT_PERMISSION_HELP, SECURE_STORE, Win32Desktop as NativeDesktop, computer_name,
    input_allowed, install_secure_store, mac_address, open_system_pipe, raise_thread_priority,
    unlock_call,
};

/// This computer's name, reduced to what mDNS host labels and the phone UI accept.
#[must_use]
pub fn display_name() -> String {
    sanitize_name(computer_name().as_deref().unwrap_or_default())
}

fn sanitize_name(raw: &str) -> String {
    let name: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(32)
        .collect();
    if name.is_empty() {
        "Computer".into()
    } else {
        name
    }
}
