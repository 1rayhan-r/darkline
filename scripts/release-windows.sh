#!/bin/sh
# Builds the Windows release for READER_WINDOWS_ARCH (x86_64, the default, or aarch64) from Git
# Bash on Windows, as the Release workflow's build-windows jobs publish it,
# into dist/ or <out>:
#   <cli>-<v>-windows-<x64|arm64>.zip         <cli>.exe, <lower>-desktop.exe and dxcompiler.dll, to run unpacked
#   <cli>-setup-<v>-windows-<x64|arm64>.exe   the per-user setup (apps/setup), the app inside it
#   <cli>-<v>-windows-<x64|arm64>-portable.exe the app alone, DXC inside it (src/portable.rs), to run anywhere
#   install.sh, install.ps1, SHA256SUMS       the install scripts (macOS and Linux; Windows) and the checksums
# Unsigned: Hex Authenticode-signs its executables and installers through Azure Artifact
# Signing, which this release has no account for yet. READER_VERSION stamps
# a release version first (scripts/set-crate-version.sh; CI does, and never commits it).
#
#   scripts/release-windows.sh [<out>]
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
case "$(uname -s)" in
  MINGW* | MSYS*) ;;
  *) echo "Windows releases are built from Git Bash on Windows." >&2; exit 1 ;;
esac
[ -z "${READER_VERSION:-}" ] || scripts/set-crate-version.sh "$ROOT" "$READER_VERSION"
. scripts/brand.sh
mkdir -p "${1:-dist}"
out=$(cd "${1:-dist}" && pwd)
PROFILE=${PROFILE:-dist}
v=$VERSION
arch=${READER_WINDOWS_ARCH:-x86_64}
case "$arch" in
  x86_64) label=x64 ;;
  aarch64) label=arm64 ;;
  *) echo "READER_WINDOWS_ARCH must be x86_64 or aarch64." >&2; exit 1 ;;
esac
triple="$arch-pc-windows-msvc"
zip="$out/$CLI-$v-windows-$label.zip"
setup="$out/$CLI-setup-$v-windows-$label.exe"
portable="$out/$CLI-$v-windows-$label-portable.exe"
rm -f "$zip" "$setup" "$portable" "$out/install.sh" "$out/install.ps1" "$out/SHA256SUMS"

rustup target add "$triple" >&2
# The setup built without an app is the uninstaller the setup's app carries (apps/setup/build.rs).
READER_SETUP_PAYLOAD= cargo build --locked --profile "$PROFILE" -p reader-desktop -p reader-cli -p reader-setup --target "$triple"
bin="$TARGET/$triple/$PROFILE"
stage=$(mktemp -d)
payload=$(mktemp -d)
trap 'rm -rf "$stage" "$payload"' EXIT
mkdir -p "$payload/bin"
cp "$bin/reader-setup.exe" "$payload/uninstall.exe"
cp "$bin/reader-desktop.exe" "$stage/$APP.exe"
cp "$bin/$CLI.exe" "$stage/$CLI.exe"
for exe in "$stage/$APP.exe" "$stage/$CLI.exe"; do
  [ "$(head -c 2 "$exe")" = MZ ] || { echo "$exe is not a Windows executable." >&2; exit 1; }
done
# DX12 compiles the app's shaders with DXC when dxcompiler.dll sits beside it (Rune's
# Gpu::dx12_compiler; FXC otherwise, slower and wrong on some GPUs): the Windows SDK's, or
# READER_DXC's, signed by Microsoft. The CLI draws nothing on the GPU.
dxc=${READER_DXC:-"/c/Program Files (x86)/Windows Kits/10/Redist/D3D/$label/dxcompiler.dll"}
[ -f "$dxc" ] || { echo "No dxcompiler.dll at $dxc (the Windows SDK's; READER_DXC names another)." >&2; exit 1; }
signer=$(powershell.exe -NoProfile -Command "\$s = Get-AuthenticodeSignature '$(cygpath -w "$dxc")'; if (\$s.Status -eq 'Valid') { \$s.SignerCertificate.Subject }" | tr -d '\r')
case "$signer" in
  *"O=Microsoft Corporation"*) cp "$dxc" "$stage/dxcompiler.dll" ;;
  *) echo "$dxc isn't validly signed by Microsoft." >&2; exit 1 ;;
esac
# An executable for the other architecture cannot run here.
if [ "$(uname -m)" = "$arch" ] || { [ "$arch" = aarch64 ] && [ "$(uname -m)" = arm64 ]; }; then
  "$stage/$CLI.exe" --version | tr -d '\r' | grep -qxF "$CLI $v" || { echo "$CLI.exe is not version $v." >&2; exit 1; }
fi

# A virus scanner may still be reading the executables just run: the archive tries again.
for try in 1 2 3 4 5; do
  rm -f "$zip"
  powershell.exe -NoProfile -Command "Compress-Archive -Path '$(cygpath -w "$stage")\\*' -DestinationPath '$(cygpath -w "$zip")'" && break
  [ "$try" = 5 ] && { echo "Could not write $zip." >&2; exit 1; }
  sleep 3
done
# The setup: the install folder (the app and DXC, the CLI in bin, the uninstaller), packed and
# compressed into it (apps/setup/build.rs).
cp "$stage/$APP.exe" "$stage/dxcompiler.dll" "$payload/"
cp "$stage/$CLI.exe" "$payload/bin/"
READER_SETUP_PAYLOAD=$(cygpath -w "$payload") cargo build --locked --profile "$PROFILE" -p reader-setup --target "$triple"
cp "$bin/reader-setup.exe" "$setup"
# The portable app: the app built again with DXC inside it, the copy checked above, which it
# unpacks into its cache folder on first launch. Last, as it replaces the app the target holds.
READER_DXC=$(cygpath -w "$dxc") cargo build --locked --profile "$PROFILE" -p reader-desktop --features portable --target "$triple"
cp "$bin/reader-desktop.exe" "$portable"
[ "$(head -c 2 "$portable")" = MZ ] || { echo "$portable is not a Windows executable." >&2; exit 1; }
# Installed and uninstalled as a user would, where it can run: a runner's profile, or when asked.
if { [ "${CI:-}" = true ] || [ "${READER_VERIFY_INSTALL:-}" = 1 ]; } && { [ "$(uname -m)" = "$arch" ] || { [ "$arch" = aarch64 ] && [ "$(uname -m)" = arm64 ]; }; }; then
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$ROOT/scripts/verify-windows-release.ps1")" \
    -Setup "$(cygpath -w "$setup")" -Version "$v" -Name "$NAME" -Id "$ID" -CliName "$CLI" >&2
fi

bash .github/release/render-install.sh "$out/install.sh"
bash .github/release/render-install.sh "$out/install.ps1"
sha256_sums "$out"
ls -l "$out" >&2
