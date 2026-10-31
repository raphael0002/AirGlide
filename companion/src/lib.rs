//! AirGlide desktop companion: the server, its main loop and the per-OS injectors. The
//! console (`main.rs`) and the tray app (`companion/tray`) are thin front ends over [`runtime`].

pub mod cursor;
pub mod jitter;
pub mod keymap;
pub mod net;
pub mod platform;
pub mod ratelimit;
pub mod runtime;
pub mod server;
pub mod storage;
pub mod unlock_ipc;
