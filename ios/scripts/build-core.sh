#!/usr/bin/env bash
# Builds the shared Rust core for iOS (device and Apple-silicon simulator) as
# AirMouseCore.xcframework and generates its Swift bindings into AirMouse/Generated.
# Needs macOS with Xcode and the Rust targets aarch64-apple-ios and aarch64-apple-ios-sim.
set -euo pipefail
cd "$(dirname "$0")/../.."
# iOS links the core statically; the crate itself builds only the shared library Android uses.
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo rustc --locked -p airmouse-ffi --lib --release --target "$target" --crate-type staticlib
done
out=ios/AirMouse/Generated
mkdir -p "$out"
cargo run --locked -q -p uniffi-bindgen -- generate \
  --library target/aarch64-apple-ios/release/libairmouse_ffi.a \
  --language swift --out-dir "$out"
headers=$(mktemp -d)
cp "$out/airmouse_ffiFFI.h" "$headers/"
cp "$out/airmouse_ffiFFI.modulemap" "$headers/module.modulemap"
rm -rf ios/AirMouseCore.xcframework
xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/libairmouse_ffi.a -headers "$headers" \
  -library target/aarch64-apple-ios-sim/release/libairmouse_ffi.a -headers "$headers" \
  -output ios/AirMouseCore.xcframework
rm -rf "$headers"
echo "Built ios/AirMouseCore.xcframework and $out"
