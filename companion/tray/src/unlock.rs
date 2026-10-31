//! Remote Unlock from the tray window: setting it up (the password is typed here, on this
//! computer, and goes straight to the SYSTEM service), turning it off, and showing its state.
//! The service does every check; this module only forwards and words the answers.

use airmouse_companion::runtime::Command;
use airmouse_companion::unlock_ipc::{Failure, Request, Response, Status};
use zeroize::Zeroizing;

use crate::state::UiState;

#[cfg(windows)]
fn call(request: &Request) -> Option<Response> {
    airmouse_companion::platform::unlock_call(request).ok()
}

#[cfg(not(windows))]
fn call(_request: &Request) -> Option<Response> {
    None
}

/// Whether the service is installed even if it did not answer (looking at its file, not its
/// pipe: opening the pipe would take up a connection).
#[cfg(windows)]
fn installed() -> bool {
    std::env::var_os("ProgramFiles").is_some_and(|dir| {
        std::path::Path::new(&dir)
            .join(r"AirGlide\Unlock\airglide-unlock-service.exe")
            .exists()
    })
}

#[cfg(not(windows))]
fn installed() -> bool {
    false
}

/// Reads the service's state into the window ("missing" when it is not installed).
pub fn refresh(ui: &mut UiState) {
    ui.unlock.state = status();
}

/// The service's state as the window names it; asks the service, so call it without locks held.
pub fn status() -> &'static str {
    match call(&Request::Status) {
        Some(Response::Status(status)) => state(status),
        _ if installed() => "broken",
        _ => "missing",
    }
}

fn state(status: Status) -> &'static str {
    match status {
        Status::Off => "off",
        Status::WaitingForPhone => "phone",
        Status::On => "on",
        Status::Paused => "paused",
        Status::Disabled => "disabled",
        Status::Blocked => "blocked",
    }
}

/// Sets Remote Unlock up with `password`. On success, the command that hands the connected phone
/// its share.
pub fn enroll(ui: &mut UiState, password: Zeroizing<String>) -> Option<Command> {
    ui.unlock.error = None;
    if ui.connected.is_none() {
        ui.unlock.error = Some("Connect your phone first: it keeps half of the key.".into());
        return None;
    }
    match call(&Request::Enroll { password }) {
        Some(Response::Enrolled { enrollment, share }) => {
            ui.unlock.state = "phone";
            Some(Command::OfferEnrollment(enrollment, share))
        }
        Some(Response::Error(failure)) => {
            ui.unlock.error = Some(failure_words(failure).into());
            None
        }
        _ => {
            ui.unlock.error = Some("The Remote Unlock service is not running.".into());
            None
        }
    }
}

/// Turns Remote Unlock off and deletes what this computer stored.
pub fn remove(ui: &mut UiState) -> Command {
    if !matches!(call(&Request::Remove), Some(Response::Ok)) {
        ui.unlock.error = Some("Could not turn Remote Unlock off. Is the service running?".into());
    }
    refresh(ui);
    Command::CancelEnrollment
}

fn failure_words(failure: Failure) -> &'static str {
    match failure {
        Failure::WrongPassword => "Windows did not accept that password.",
        Failure::NoTpm => "This computer has no TPM, which Remote Unlock needs.",
        Failure::Policy => "Your organization's policy does not allow other sign-in options.",
        Failure::NotAllowed => "Another account on this computer already uses Remote Unlock.",
        Failure::Internal => "Something went wrong; nothing was stored. Try again.",
        Failure::PasswordSignInOff => {
            "Windows won't check a password for this account (it may be set to sign in with Windows Hello only). In Settings > Accounts > Sign-in options, turn off \"For improved security, only allow Windows Hello sign-in\", then try again."
        }
    }
}
