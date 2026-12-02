#!/usr/bin/env bash
# assemble.sh <in> <dist>: gathers the release files from the verified artifacts in <in>/<name>/
# into <dist>, refusing any file that is not a release file of RELEASE_VERSION or that two
# artifacts both hold, and requiring every one (Deadbolt's and Hex's assemble.sh). Then it writes
# install.sh and install.ps1 (render-install.sh) and <dist>/SHA256SUMS over everything, and with
# RELEASE_SIGNING_KEY, SHA256SUMS.sig (sign-checksums.sh). The build artifacts' own install.sh
# install scripts and SHA256SUMS are skipped.
. "$(dirname "$0")/lib.sh"

in=$(posix "$1")
dist=$(posix "$2")
v=$RELEASE_VERSION
files=()
for arch in x64 arm64; do
  files+=("$CLI-$v-linux-$arch.tar.gz" "$CLI-$v-linux-$arch-musl.tar.gz" "$CLI-$v-linux-$arch.deb"
    "$CLI-$v-linux-$arch.rpm" "$CLI-$v-linux-$arch.AppImage" "$CLI-$v-darwin-$arch.tar.gz"
    "$CLI-$v-windows-$arch.exe" "$CLI-setup-$v-windows-$arch.exe" "$CLI-$v-windows-$arch-portable.exe")
done
files+=("$NAME-$v-macos-universal.zip" "$NAME-$v-macos-universal.dmg")
mkdir -p "$dist"
for file in "$in"/*/*; do
  name=$(basename "$file")
  [ "$name" = SHA256SUMS ] || [ "$name" = install.sh ] || [ "$name" = install.ps1 ] && continue
  known=false
  for release in "${files[@]}"; do [ "$name" != "$release" ] || known=true; done
  $known || die "$name is not a release file of $NAME $v."
  [ ! -e "$dist/$name" ] || die "Two artifacts hold $name."
  cp "$file" "$dist/$name"
done
for release in "${files[@]}"; do
  [ -f "$dist/$release" ] || die "The release lacks $release."
done
bash "$(dirname "$0")/render-install.sh" "$dist/install.sh"
bash "$(dirname "$0")/render-install.sh" "$dist/install.ps1"
sums=$(mktemp)
(cd "$dist" && find . -type f ! -name SHA256SUMS ! -name SHA256SUMS.sig ! -name SHA256SUMS.sshsig | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r file; do sha256 "$file"; done) > "$sums"
chmod 644 "$sums"
mv "$sums" "$dist/SHA256SUMS"
bash "$(dirname "$0")/sign-checksums.sh" "$dist"
(cd "$dist" && ls -l && cat SHA256SUMS) | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
