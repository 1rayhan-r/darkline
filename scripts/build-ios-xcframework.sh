#!/bin/sh
# The iOS app's native library: derringer.xcframework (crates/ffi's libderringer.a for devices,
# arm64, and the simulator on Apple silicon, arm64), the mobile profile (fat LTO, one codegen
# unit), iOS 26 and later. Its headers are reader.h and a module map, so Swift imports ReaderFFI
# and calls the C functions directly. Into target/ios/. On a Mac with Xcode.
#   scripts/build-ios-xcframework.sh
set -eu
cd "$(dirname "$0")/.."
[ "$(uname)" = Darwin ] || { echo "macOS only (Xcode)" >&2; exit 2; }
export IPHONEOS_DEPLOYMENT_TARGET=26.0
OUT=target/ios
HDR=$OUT/include
rm -rf "$OUT/derringer.xcframework" "$HDR"
mkdir -p "$HDR"
cp crates/ffi/include/reader.h "$HDR/"
printf 'module ReaderFFI {\n    header "reader.h"\n    export *\n}\n' > "$HDR/module.modulemap"
args=""
for triple in aarch64-apple-ios aarch64-apple-ios-sim; do
  rustup target add "$triple" >/dev/null 2>&1 || true
  cargo build -q --profile mobile --locked -p derringer-ffi --target "$triple"
  args="$args -library target/$triple/mobile/libderringer.a -headers $HDR"
done
xcodebuild -create-xcframework $args -output "$OUT/derringer.xcframework" >/dev/null
for triple in aarch64-apple-ios aarch64-apple-ios-sim; do
  echo "target/$triple/mobile/libderringer.a: $(wc -c < "target/$triple/mobile/libderringer.a") bytes"
done
echo "$OUT/derringer.xcframework"
