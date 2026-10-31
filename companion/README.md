# Desktop companion

Receives the phone's encrypted input and injects it: `SendInput` on Windows, Quartz events
(`CGEventPost`) on macOS, a `uinput` virtual device on Linux. Two front ends drive the same
runtime (`src/runtime.rs`):

- **Tray app** (`tray/`, Tauri 2): the one people install. Shows the pairing QR code, asks before
  any new phone gets in, lists paired phones (forget them there), shows the connected phone and
  link quality, and can start at login.
- **Console** (`airmouse-companion`): headless, for servers and debugging.

```sh
cargo run -p airmouse-tray                                # tray app (debug)
cargo run --release -p airmouse-companion                 # console, LAN address of the default route
cargo run --release -p airmouse-companion -- --bind 192.168.1.24:50707
cd companion/tray && cargo tauri build                    # installer for this OS (unsigned locally)
```

The companion listens only on a local-network address and never on public or wildcard ones.
Secrets live in Windows Credential Manager, the macOS Keychain or the Secret Service keyring.

Permissions: macOS asks for Accessibility (System Settings > Privacy & Security > Accessibility).
Linux needs access to `/dev/uinput`; the deb and rpm install `packaging/linux/70-airmouse-uinput.rules`
(active local user only), so log out and back in once after installing.

- `src/server.rs`: protocol logic: pairing, sessions, rate limits and input.
- `src/runtime.rs`: the main loop both front ends run.
- `src/platform/`: per-OS injection, secure storage and naming; the only `unsafe` code.
- `src/keymap.rs`: HID usage tables for macOS and Linux.
- `src/jitter.rs`: arrival-jitter measurement behind the network hint.
