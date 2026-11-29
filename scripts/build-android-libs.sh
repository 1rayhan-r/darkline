#!/bin/sh
# The Android app's native library: libderringer.so (crates/ffi, its JNI shim on) for arm64-v8a
# (devices) and x86_64 (the emulator), built by cargo with the NDK's clang as the linker (no
# cargo-ndk), 16 KB pages (Play requires them of updates from 2027-02-01), the mobile profile
# (fat LTO, one codegen unit, stripped). Into target/android/jniLibs/<abi>/, for Gradle's jniLibs.
#   scripts/build-android-libs.sh
# ANDROID_NDK_HOME, else the newest NDK under $ANDROID_HOME (or ~/Android/Sdk)/ndk.
set -eu
cd "$(dirname "$0")/.."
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
OUT=target/android/jniLibs
for pair in arm64-v8a:aarch64-linux-android x86_64:x86_64-linux-android; do
  abi=${pair%%:*}; triple=${pair#*:}
  rustup target add "$triple" >/dev/null 2>&1 || true
  var=$(echo "$triple" | tr 'a-z-' 'A-Z_')
  env "CARGO_TARGET_${var}_LINKER=$BIN/$triple$API-clang" \
      "CARGO_TARGET_${var}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384" \
      cargo build -q --profile mobile --locked -p derringer-ffi --features jni --target "$triple"
  mkdir -p "$OUT/$abi"
  cp "target/$triple/mobile/libderringer.so" "$OUT/$abi/"
  align=$("$BIN/llvm-readelf" -lW "$OUT/$abi/libderringer.so" | awk '$1 == "LOAD" { print $NF; exit }')
  echo "$OUT/$abi/libderringer.so: $(wc -c < "$OUT/$abi/libderringer.so") bytes, LOAD alignment $align"
done
