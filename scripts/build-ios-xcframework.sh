#!/bin/sh
# The iOS app's native library: <LIB>.xcframework (crates/ffi's lib<LIB>.a for devices,
# arm64, and the simulator on Apple silicon, arm64), the mobile profile (fat LTO, one codegen
# unit), iOS 26 and later. Its headers are reader.h and a module map, so Swift imports ReaderFFI
# and calls the C functions directly. Into target/ios/. On a Mac with Xcode. --dev: the
# mobile-dev profile (thin LTO, sixteen codegen units), for Debug builds while changing the core.
#   scripts/build-ios-xcframework.sh [--dev]
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
. scripts/brand.sh
[ "$(uname)" = Darwin ] || { echo "macOS only (Xcode)" >&2; exit 2; }
export IPHONEOS_DEPLOYMENT_TARGET=26.0
OUT=target/ios
PROFILE=mobile
[ "${1:-}" = --dev ] && PROFILE=mobile-dev
HDR=$OUT/include
rm -rf "$OUT/$LIB.xcframework" "$HDR"
mkdir -p "$HDR"
cp crates/ffi/include/reader.h "$HDR/"
printf 'module ReaderFFI {\n    header "reader.h"\n    export *\n}\n' > "$HDR/module.modulemap"
args=""
for triple in aarch64-apple-ios aarch64-apple-ios-sim; do
  rustup target add "$triple" >/dev/null 2>&1 || true
  cargo build -q --profile "$PROFILE" --locked -p "$FFI" --target "$triple"
  args="$args -library $TARGET/$triple/$PROFILE/lib$LIB.a -headers $HDR"
done
xcodebuild -create-xcframework $args -output "$OUT/$LIB.xcframework" >/dev/null
for triple in aarch64-apple-ios aarch64-apple-ios-sim; do
  echo "$TARGET/$triple/$PROFILE/lib$LIB.a: $(wc -c < "$TARGET/$triple/$PROFILE/lib$LIB.a") bytes"
done
echo "$OUT/$LIB.xcframework"
