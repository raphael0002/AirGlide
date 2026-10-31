# iOS app

Swift + SwiftUI on the shared Rust core (UniFFI): Core Motion pointing, Bonjour discovery
(`NWBrowser`), Keychain identity, VisionKit QR pairing, touchpad, keys, media and the Pro
presentation mode with StoreKit 2. Wi-Fi mode only (iOS has no Bluetooth HID peripheral API).

Build (macOS with Xcode 16+, Rust, `brew install xcodegen`):

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
ios/scripts/build-core.sh          # AirMouseCore.xcframework + AirMouse/Generated bindings
cd ios && xcodegen generate        # AirMouse.xcodeproj (not committed)
open AirMouse.xcodeproj           # run it on your iPhone from Xcode
```

App Store Connect needs two non-consumables: `app.airmouse.pro` (Pro, about US$7.99) and
`app.airmouse.pro.trial` (free, "7-day trial"; its purchase date starts the trial).

Status: preview. The iOS app has not been through a full release yet.
