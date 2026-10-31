//! `airmouse-companion [--bind IP[:PORT]]`
//!
//! The console front end (the tray app is the other one). Listens on one local-network address
//! and advertises itself there over mDNS. Shows a pairing QR code, asks before letting any new
//! phone in, remembers approved phones in the OS secure store, and injects the connected phone's
//! input. Prints connection events only, never input.
#![allow(clippy::print_stdout, clippy::print_stderr)] // This is the companion's console UI.

use std::collections::VecDeque;
use std::io::BufRead;
use std::net::UdpSocket;
use std::process::ExitCode;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use airmouse_companion::jitter::UNEVEN_HINT;
use airmouse_companion::net::{advertise, listen_address, listen_on_vpn};
use airmouse_companion::platform::{
    INPUT_PERMISSION_HELP, NativeDesktop, SECURE_STORE, display_name, input_allowed,
    install_secure_store, raise_thread_priority,
};
use airmouse_companion::runtime::{Command, Companion, Notice};
use airmouse_companion::server::{PAIRING_WINDOW, Server};
use airmouse_companion::storage;
use airmouse_core::pairing::{Pairing, hex};
use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What the stdin thread needs to turn a typed line into a command.
#[derive(Default)]
struct Console {
    /// Phones waiting for y/N, oldest first.
    asking: VecDeque<[u8; 32]>,
    paired: Vec<[u8; 32]>,
    /// The last link report was uneven (the hint is printed once per change).
    uneven: bool,
}

fn run() -> Result<(), String> {
    install_secure_store().map_err(|e| format!("{SECURE_STORE} unavailable: {e}"))?;
    let identity = storage::identity().map_err(|e| format!("identity key: {e}"))?;
    let paired = storage::paired().map_err(|e| format!("paired phones: {e}"))?;
    let addr = listen_address(bind_argument()?.as_deref())?;
    let socket = UdpSocket::bind(addr).map_err(|e| format!("cannot listen on {addr}: {e}"))?;
    let name = display_name();
    let server = Server::new(identity, paired);
    let _mdns = advertise(addr, &name, server.public_key())
        .inspect_err(|e| eprintln!("{e}; phones must be paired by QR code on this network"));
    let first_run = server.paired().is_empty();
    let mut companion = Companion::new(socket, server, name.clone()).map_err(|e| e.to_string())?;
    listen_on_vpn(addr.port(), |s| {
        let _ = companion.add_remote(s);
    });
    if let Some(remote) = companion.remote_addr() {
        println!("Also reachable away from home over your private VPN at {remote}");
    }
    if !input_allowed() {
        println!("{INPUT_PERMISSION_HELP}");
    }
    let mut desktop = NativeDesktop::new()?;
    println!("AirGlide companion \"{name}\" listening on {addr}");
    println!("Phones must be approved here before they can control this computer.");
    match airmouse_companion::net::wake_mac(addr.ip()) {
        Some(mac) => println!(
            "Wake-on-LAN card {}: turn on Wake-on-LAN for it in the firmware and adapter settings.",
            airmouse_core::wake::format_mac(&mac)
        ),
        None => println!("This network has no card that can wake the computer (Wake-on-LAN)."),
    }

    let (commands, command_rx) = mpsc::channel();
    if first_run {
        let _ = commands.send(Command::OpenPairing);
    }
    print_help();
    let console = Arc::new(Mutex::new(Console::default()));
    spawn_stdin_reader(Arc::clone(&console), commands);
    raise_thread_priority();
    companion.run(
        &mut desktop,
        &command_rx,
        &mut |notice| show(&notice, &console),
        &mut |phones| storage::save_paired(phones).map_err(|e| e.to_string()),
    )
}

fn bind_argument() -> Result<Option<String>, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => Ok(None),
        [flag, value] if flag == "--bind" => Ok(Some(value.clone())),
        _ => Err("usage: airmouse-companion [--bind IP[:PORT]]".into()),
    }
}

fn show(notice: &Notice, console: &Mutex<Console>) {
    let mut state = console.lock().unwrap_or_else(PoisonError::into_inner);
    match notice {
        Notice::PairingCode { uri } => show_pairing_code(uri),
        Notice::ApprovalNeeded { phone, from } => {
            println!("New phone at {}", from.ip());
            if state.asking.is_empty() {
                ask(phone);
            }
            state.asking.push_back(*phone);
        }
        Notice::Connected { phone, from } => {
            println!("Phone {} connected from {}", short(phone), from.ip());
        }
        Notice::Unlock { phone, outcome } => {
            println!("Remote Unlock from phone {}: {outcome:?}", short(phone));
        }
        Notice::Enrolled(_) => println!("The phone stored its Remote Unlock share."),
        Notice::PhoneGone => println!("The phone went quiet."),
        Notice::Paired(keys) => {
            if !keys.is_empty() && state.paired.is_empty() {
                println!("{} paired phone(s) can connect automatically.", keys.len());
            }
            state.paired.clone_from(keys);
        }
        Notice::RateLimited { from } => {
            println!("Too many handshakes from {}; slowing it down.", from.ip());
        }
        Notice::ReplayRejected => println!("Ignored a replayed handshake."),
        Notice::ReleasedHeldButtons => println!("Phone went quiet; released held buttons."),
        Notice::InjectionBlocked => eprintln!(
            "The system blocked injected input (on Windows: an app running as administrator \
             has focus)."
        ),
        Notice::SaveFailed(e) => eprintln!("could not save paired phones to {SECURE_STORE}: {e}"),
        Notice::PairingFailed => {
            eprintln!("could not make a pairing code: the system random source failed");
        }
        // The console has nothing to draw a spotlight on; the tray app shows it.
        Notice::Spotlight(_) => {}
        Notice::LinkQuality(report) => {
            if report.is_uneven() != state.uneven {
                state.uneven = report.is_uneven();
                if state.uneven {
                    println!(
                        "{UNEVEN_HINT} (95% of packets within {} ms)",
                        report.p95_us / 1_000
                    );
                } else {
                    println!("Packets are arriving evenly again.");
                }
            }
        }
    }
}

fn show_pairing_code(uri: &str) {
    match QrCode::new(uri.as_bytes()) {
        Ok(code) => {
            // Light modules as full blocks: dark-on-light on a dark console background.
            let art = code
                .render::<Dense1x2>()
                .dark_color(Dense1x2::Light)
                .light_color(Dense1x2::Dark)
                .quiet_zone(true)
                .build();
            println!("\n{art}");
        }
        Err(e) => eprintln!("could not draw the QR code: {e}"),
    }
    println!(
        "Scan this with the AirGlide app (\"Scan pairing code\"). It works for {} minutes.",
        PAIRING_WINDOW.as_secs() / 60
    );
    if let Ok(p) = Pairing::parse(uri) {
        println!("Can't scan? Enter manually: IP {}  port {}", p.host, p.port);
        println!("  key   {}", hex(&p.key));
        println!("  token {}\n", hex(&p.token));
    }
}

fn print_help() {
    println!("Commands: p = pair a new phone, l = list paired phones, f N = forget phone N");
}

fn short(phone: &[u8; 32]) -> String {
    hex(phone).chars().take(16).collect()
}

fn ask(phone: &[u8; 32]) {
    println!(
        "A phone (key {}…) scanned the pairing code and wants to control this computer. \
         Allow? [y/N]",
        short(phone)
    );
}

/// Turns typed lines into commands. Answers go to the oldest pending phone first.
fn command(line: &str, console: &Mutex<Console>) -> Option<Command> {
    let mut state = console.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(phone) = state.asking.pop_front() {
        let allowed = line.eq_ignore_ascii_case("y");
        println!(
            "{}",
            if allowed {
                "Allowed. The phone connects in a moment."
            } else {
                "Refused. That phone is ignored until the companion restarts."
            }
        );
        if let Some(next) = state.asking.front() {
            ask(next);
        }
        return Some(if allowed {
            Command::Approve(phone)
        } else {
            Command::Deny(phone)
        });
    }
    let mut words = line.split_whitespace();
    match (words.next(), words.next()) {
        (Some("p"), None) => return Some(Command::OpenPairing),
        (Some("l"), None) => {
            if state.paired.is_empty() {
                println!("No paired phones.");
            }
            for (i, key) in state.paired.iter().enumerate() {
                println!("  {}. phone key {}", i + 1, short(key));
            }
        }
        (Some("f"), Some(n)) => {
            let phone = n
                .parse::<usize>()
                .ok()
                .and_then(|i| state.paired.get(i.wrapping_sub(1)));
            match phone {
                Some(key) => {
                    println!("Forgotten. It must scan a new pairing code to connect again.");
                    return Some(Command::Forget(*key));
                }
                None => println!("No phone {n}. Type l to list them."),
            }
        }
        (None, _) => {}
        _ => print_help(),
    }
    None
}

fn spawn_stdin_reader(console: Arc<Mutex<Console>>, commands: Sender<Command>) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { return };
            if let Some(c) = command(line.trim(), &console)
                && commands.send(c).is_err()
            {
                return;
            }
        }
    });
}
