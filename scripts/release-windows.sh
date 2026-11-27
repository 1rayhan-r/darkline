#!/bin/sh
# Builds the Windows release for READER_WINDOWS_ARCH (x86_64, the default, or aarch64) from Git
# Bash on Windows, as the Release workflow's build-windows jobs publish it (docs/releasing.md),
# into dist/ or <out>:
#   <cli>-<v>-windows-<x64|arm64>.zip         <cli>.exe and <lower>-desktop.exe, to run unpacked
#   <cli>-setup-<v>-windows-<x64|arm64>.exe   the per-user installer (packaging/windows/setup.iss)
#   install.sh, SHA256SUMS                    the install script (macOS, Linux) and the checksums
# Unsigned: Hex Authenticode-signs its executables and installers through Azure Artifact
# Signing, which this release has no account for yet (docs/releasing.md). READER_VERSION stamps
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
rm -f "$zip" "$setup" "$out/install.sh" "$out/SHA256SUMS"

rustup target add "$triple" >&2
cargo build --locked --profile "$PROFILE" -p reader-desktop -p reader-cli --target "$triple"
bin="target/$triple/$PROFILE"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp "$bin/reader-desktop.exe" "$stage/$APP.exe"
cp "$bin/$CLI.exe" "$stage/$CLI.exe"
for exe in "$stage/$APP.exe" "$stage/$CLI.exe"; do
  [ "$(head -c 2 "$exe")" = MZ ] || { echo "$exe is not a Windows executable." >&2; exit 1; }
done
# An executable for the other architecture cannot run here.
if [ "$(uname -m)" = "$arch" ] || { [ "$arch" = aarch64 ] && [ "$(uname -m)" = arm64 ]; }; then
  "$stage/$CLI.exe" --version | tr -d '\r' | grep -qxF "$CLI $v" || { echo "$CLI.exe is not version $v." >&2; exit 1; }
fi

powershell.exe -NoProfile -Command "Compress-Archive -Path '$(cygpath -w "$stage")\\*' -DestinationPath '$(cygpath -w "$zip")'"
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$ROOT/scripts/build-windows-installer.ps1")" \
  -App "$(cygpath -w "$stage/$APP.exe")" -Cli "$(cygpath -w "$stage/$CLI.exe")" -Version "$v" -Arch "$label" \
  -Name "$NAME" -Id "$ID" -CliName "$CLI" -OutDir "$(cygpath -w "$out")" >&2
[ -f "$setup" ] || { echo "The installer build made no $setup." >&2; exit 1; }

bash .github/release/render-install.sh "$out/install.sh"
sha256_sums "$out"
ls -l "$out" >&2
