//! AirGlide tray app: the desktop companion with a tray icon and a small window for pairing,
//! approving phones and managing paired ones (Tauri 2 tray app). The companion runtime
//! runs on its own thread in this process, so there is no control port or IPC channel another
//! program could reach. The window loads only bundled files.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod state;
mod unlock;

use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use airmouse_companion::net::{advertise, listen_address, listen_on_vpn};
use airmouse_companion::platform::{
    INPUT_PERMISSION_HELP, NativeDesktop, SECURE_STORE, display_name, input_allowed,
    install_secure_store, raise_thread_priority,
};
use airmouse_companion::runtime::{Command, Companion};
use airmouse_companion::server::Server;
use airmouse_companion::storage;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use state::{Effect, UiState};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use zeroize::Zeroizing;

/// The spotlight overlay window's label.
const SPOTLIGHT: &str = "spotlight";
/// Argument the login item passes: start in the tray without opening the window.
const BACKGROUND: &str = "--background";

/// What the window and the companion thread share.
struct Shared {
    ui: Mutex<UiState>,
    commands: Mutex<Option<Sender<Command>>>,
    /// The presentation spotlight is showing (its cursor-following thread runs while true).
    spotlight: AtomicBool,
}

impl Shared {
    fn ui(&self) -> std::sync::MutexGuard<'_, UiState> {
        self.ui.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, command: Command) {
        let commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tx) = commands.as_ref() {
            let _ = tx.send(command);
        }
    }
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![BACKGROUND]),
        ))
        .manage(Shared {
            ui: Mutex::new(UiState::new(display_name())),
            commands: Mutex::new(None),
            spotlight: AtomicBool::new(false),
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            open_pairing,
            close_pairing,
            answer,
            forget,
            set_autostart,
            unlock_enroll,
            unlock_remove
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            build_tray(app.handle())?;
            build_spotlight(app.handle())?;
            start_companion(app.handle());
            // Opened by the user: show the window. Started at login (`--background`): tray only.
            if !std::env::args().any(|a| a == BACKGROUND) {
                show_window(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the companion running in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|_, _| {}),
        Err(e) => eprintln!("AirGlide could not start: {e}"),
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open AirGlide", true, None::<&str>)?;
    let pair = MenuItem::with_id(app, "pair", "Pair a phone…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit AirGlide", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &pair, &quit])?;
    // macOS tints a black template image for light and dark menu bars; Windows and Linux show
    // the brand gradient, which reads on light and dark taskbars alike.
    let (bytes, template): (&[u8], bool) = if cfg!(target_os = "macos") {
        (include_bytes!("../icons/tray-template.png"), true)
    } else {
        (include_bytes!("../icons/tray.png"), false)
    };
    TrayIconBuilder::with_id("main")
        .icon(tauri::image::Image::from_bytes(bytes)?)
        .icon_as_template(template)
        .tooltip("AirGlide")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_window(app),
            "pair" => app.state::<Shared>().send(Command::OpenPairing),
            "quit" => {
                app.state::<Shared>().send(Command::Stop);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// The presentation spotlight: a transparent, click-through window over the screen with the
/// cursor, dimming everything but a circle around the cursor. Clicks pass through to the slides.
fn build_spotlight(app: &AppHandle) -> tauri::Result<()> {
    let window =
        WebviewWindowBuilder::new(app, SPOTLIGHT, WebviewUrl::App("spotlight.html".into()))
            .title("AirGlide spotlight")
            .transparent(true)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .focusable(false)
            .shadow(false)
            .resizable(false)
            .visible(false)
            .build()?;
    window.set_ignore_cursor_events(true)
}

fn set_spotlight(app: &AppHandle, on: bool) {
    let Some(window) = app.get_webview_window(SPOTLIGHT) else {
        return;
    };
    let shared = app.state::<Shared>();
    if !on {
        shared.spotlight.store(false, Ordering::Relaxed);
        let _ = window.hide();
        return;
    }
    if shared.spotlight.swap(true, Ordering::Relaxed) {
        return;
    }
    cover_cursor_monitor(app, &window);
    let _ = window.show();
    let _ = window.set_ignore_cursor_events(true);
    let handle = app.clone();
    std::thread::spawn(move || follow_cursor(&handle));
}

/// Moves the spotlight window over the monitor the cursor is on, if it is not there already.
fn cover_cursor_monitor(app: &AppHandle, window: &tauri::WebviewWindow) {
    let Ok(cursor) = app.cursor_position() else {
        return;
    };
    let Ok(Some(monitor)) = app.monitor_from_point(cursor.x, cursor.y) else {
        return;
    };
    if window.outer_position().ok() != Some(*monitor.position()) {
        let _ = window.set_position(*monitor.position());
        let _ = window.set_size(*monitor.size());
    }
}

/// Streams the cursor position (CSS pixels within the spotlight window) at about 60 Hz, and
/// follows the cursor onto other monitors.
fn follow_cursor(app: &AppHandle) {
    let shared = app.state::<Shared>();
    while shared.spotlight.load(Ordering::Relaxed) {
        if let Some(window) = app.get_webview_window(SPOTLIGHT) {
            cover_cursor_monitor(app, &window);
            if let (Ok(cursor), Ok(origin), Ok(scale)) = (
                app.cursor_position(),
                window.outer_position(),
                window.scale_factor(),
            ) {
                let x = (cursor.x - f64::from(origin.x)) / scale;
                let y = (cursor.y - f64::from(origin.y)) / scale;
                let _ = app.emit_to(SPOTLIGHT, "cursor", (x, y));
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Sends the window the current state.
/// Re-reads Remote Unlock's state every few seconds, so installing, removing or restarting the
/// service shows up without restarting the tray. Publishes only when it changed.
fn watch_unlock(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(3));
            let state = unlock::status();
            let shared = app.state::<Shared>();
            let changed = {
                let mut ui = shared.ui();
                let changed = ui.unlock.state != state;
                ui.unlock.state = state;
                changed
            };
            if changed {
                publish(&app);
            }
        }
    });
}

fn publish(app: &AppHandle) {
    let snapshot = app.state::<Shared>().ui().clone();
    let _ = app.emit_to("main", "state", snapshot);
}

/// Opens storage and the socket, then runs the companion on its own thread. Failures are shown
/// in the window instead of a silent exit.
fn start_companion(app: &AppHandle) {
    let (tx, rx) = mpsc::channel();
    match open_companion() {
        Ok((companion, first_run)) => {
            let shared = app.state::<Shared>();
            {
                let mut ui = shared.ui();
                ui.set_address(companion.addr());
                ui.remote = companion.remote_addr().map(|a| a.ip().to_string());
                if !input_allowed() {
                    ui.permission = Some(INPUT_PERMISSION_HELP.into());
                }
            }
            if first_run {
                let _ = tx.send(Command::OpenPairing);
                // A fresh install starts at login by default; the window has the switch.
                let _ = app.autolaunch().enable();
            }
            shared.ui().autostart = app.autolaunch().is_enabled().ok();
            unlock::refresh(&mut shared.ui());
            watch_unlock(app);
            *shared
                .commands
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(tx);
            let handle = app.clone();
            std::thread::spawn(move || run_companion(&handle, companion, &rx));
        }
        Err(e) => {
            app.state::<Shared>().ui().error = Some(e);
            show_window(app);
        }
    }
}

fn open_companion() -> Result<(Companion, bool), String> {
    install_secure_store().map_err(|e| format!("{SECURE_STORE} is unavailable: {e}"))?;
    let identity =
        storage::identity().map_err(|e| format!("Could not read the identity key: {e}"))?;
    let paired = storage::paired().map_err(|e| format!("Could not read paired phones: {e}"))?;
    let addr = listen_address(None)?;
    let socket = UdpSocket::bind(addr).map_err(|e| {
        format!("Cannot listen on {addr} ({e}). Is another AirGlide companion running?")
    })?;
    let server = Server::new(identity, paired);
    let first_run = server.paired().is_empty();
    let mut companion =
        Companion::new(socket, server, display_name()).map_err(|e| e.to_string())?;
    listen_on_vpn(addr.port(), |s| {
        let _ = companion.add_remote(s);
    });
    Ok((companion, first_run))
}

fn run_companion(app: &AppHandle, mut companion: Companion, commands: &Receiver<Command>) {
    let shared = app.state::<Shared>();
    let name = shared.ui().name.clone();
    // Keeps the mDNS advertisement alive as long as the companion runs.
    let _mdns = advertise(companion.addr(), &name, companion.public_key()).inspect_err(|e| {
        shared
            .ui()
            .warn(format!("{e}; pair by QR code on this network"));
    });
    let mut desktop = match NativeDesktop::new() {
        Ok(d) => d,
        Err(e) => {
            shared.ui().error = Some(e);
            publish(app);
            show_window(app);
            return;
        }
    };
    raise_thread_priority();
    let result = companion.run(
        &mut desktop,
        commands,
        &mut |notice| {
            let effect = shared.ui().apply(notice);
            publish(app);
            match effect {
                Effect::ShowWindow => show_window(app),
                Effect::Spotlight(on) => set_spotlight(app, on),
                Effect::None => {}
            }
        },
        &mut |phones| storage::save_paired(phones).map_err(|e| e.to_string()),
    );
    if let Err(e) = result {
        shared.ui().error = Some(format!("The companion stopped: {e}"));
        publish(app);
        show_window(app);
    }
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands State and AppHandle by value.
fn get_state(shared: State<'_, Shared>) -> UiState {
    shared.ui().clone()
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands State and AppHandle by value.
fn open_pairing(shared: State<'_, Shared>) {
    shared.send(Command::OpenPairing);
}

/// The user closed the pairing dialog: hide the code and stop it working.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands State and AppHandle by value.
fn close_pairing(app: AppHandle, shared: State<'_, Shared>) {
    shared.ui().pairing = None;
    shared.send(Command::ClosePairing);
    publish(&app);
}

/// Allow or refuse a phone. Only a phone that is waiting for an answer can be answered.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands State and AppHandle by value.
fn answer(app: AppHandle, shared: State<'_, Shared>, phone: &str, allow: bool) {
    let command = shared.ui().answer(phone, allow);
    if let Some(command) = command {
        shared.send(command);
        publish(&app);
    }
}

/// Forget a paired phone. Only a phone in the paired list can be forgotten.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands State and AppHandle by value.
fn forget(shared: State<'_, Shared>, phone: &str) {
    let command = shared.ui().forget(phone);
    if let Some(command) = command {
        shared.send(command);
    }
}

/// Sets up Remote Unlock with the account password typed in the window.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands State and AppHandle by value.
fn unlock_enroll(app: AppHandle, shared: State<'_, Shared>, password: String) {
    let command = unlock::enroll(&mut shared.ui(), Zeroizing::new(password));
    if let Some(command) = command {
        shared.send(command);
    }
    publish(&app);
}

/// Turns Remote Unlock off.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands State and AppHandle by value.
fn unlock_remove(app: AppHandle, shared: State<'_, Shared>) {
    let command = unlock::remove(&mut shared.ui());
    shared.send(command);
    publish(&app);
}

/// Turns starting at login on or off.
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri hands commands State and AppHandle by value.
fn set_autostart(app: AppHandle, shared: State<'_, Shared>, enabled: bool) {
    let manager = app.autolaunch();
    let changed = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    if let Err(e) = changed {
        shared
            .ui()
            .warn(format!("Could not change starting at login: {e}"));
    }
    shared.ui().autostart = manager.is_enabled().ok();
    publish(&app);
}
