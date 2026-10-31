//! AirGlide Remote Unlock service (Windows, Phase 1). Runs as SYSTEM. It
//! keeps the enrollment (the sealed password and the TPM-wrapped computer share), checks each
//! approval the companion relays from the phone, and hands the password to the AirGlide sign-in
//! provider, which gives it to Windows. Nothing here is reachable from the network.
#![cfg_attr(not(windows), allow(dead_code))]

mod vault;
#[cfg(windows)]
mod windows;

fn main() {
    #[cfg(windows)]
    windows::run();
    #[cfg(not(windows))]
    eprintln!("Remote Unlock is available on Windows only.");
}
