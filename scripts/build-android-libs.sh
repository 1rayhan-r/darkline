#!/bin/sh
# The Android app's native library: lib<LIB>.so (crates/ffi, its JNI shim on) for arm64-v8a
# (devices) and x86_64 (the emulator), built by cargo with the NDK's clang as the linker (no
# cargo-ndk), 16 KB pages (Play requires them of updates from 2027-02-01), the mobile profile
# (fat LTO, one codegen unit, stripped). Into target/android/jniLibs/<abi>/, for Gradle's jniLibs.
# --dev: the mobile-dev profile (thin LTO, sixteen codegen units: a core change relinks far
# faster), into target/android/jniLibs-dev/ (Gradle's debug builds).
#   scripts/build-android-libs.sh [--dev]
# ANDROID_NDK_HOME, else the newest NDK under $ANDROID_HOME (or ~/Android/Sdk)/ndk.
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
. scripts/brand.sh
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}
NDK=${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)}
[ -d "$NDK" ] || { echo "no Android NDK (set ANDROID_NDK_HOME)" >&2; exit 2; }
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) host=linux-x86_64 ;;
  Darwin-*) host=darwin-x86_64 ;;
  *) echo "no NDK toolchain for this machine" >&2; exit 2 ;;
esac
BIN=$NDK/toolchains/llvm/prebuilt/$host/bin
# The app's minSdk: the oldest Android the library links against.
API=29
PROFILE=mobile OUT=target/android/jniLibs
[ "${1:-}" = --dev ] && PROFILE=mobile-dev OUT=target/android/jniLibs-dev
for pair in arm64-v8a:aarch64-linux-android x86_64:x86_64-linux-android; do
  abi=${pair%%:*}; triple=${pair#*:}
  rustup target add "$triple" >/dev/null 2>&1 || true
  var=$(echo "$triple" | tr 'a-z-' 'A-Z_')
  env "CARGO_TARGET_${var}_LINKER=$BIN/$triple$API-clang" \
      "CARGO_TARGET_${var}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384" \
      cargo build -q --profile "$PROFILE" --locked -p "$FFI" --features jni --target "$triple"
  # Only this library: one built under an older name would otherwise ship beside it.
  rm -rf "${OUT:?}/$abi"
  mkdir -p "$OUT/$abi"
  cp "target/$triple/$PROFILE/lib$LIB.so" "$OUT/$abi/"
  align=$("$BIN/llvm-readelf" -lW "$OUT/$abi/lib$LIB.so" | awk '$1 == "LOAD" { print $NF; exit }')
  echo "$OUT/$abi/lib$LIB.so: $(wc -c < "$OUT/$abi/lib$LIB.so") bytes, LOAD alignment $align"
done
