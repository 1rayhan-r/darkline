#!/bin/sh
# Install on Linux, or make a .deb or an AppImage, from the release build. The names come from
# apps/desktop/src/brand.rs (NAME, BUNDLE_ID) and the CLI's [[bin]] name, the places they are
# spelled: the desktop entry, icon and Wayland app id are all BUNDLE_ID.
#   scripts/package-linux.sh install [PREFIX]   # default ~/.local
#   scripts/package-linux.sh deb                # target/release/<name>_<version>_<arch>.deb
#   scripts/package-linux.sh appimage           # target/release/<Name>-<version>-<arch>.AppImage
# BUNDLE_OCR_MODELS=1 adds the PP-OCR detection and recognition models (31 MB) from
# crates/ocr/scripts/fetch-models.sh's directory; without them OCR looks in the user's cache.
# Nothing here publishes anything.
set -eu
cd "$(dirname "$0")/.."
BRAND=apps/desktop/src/brand.rs
NAME=$(sed -n 's/^pub const NAME: &str = "\(.*\)";/\1/p' "$BRAND")
ID=$(sed -n 's/^pub const BUNDLE_ID: &str = "\(.*\)";/\1/p' "$BRAND")
CLI=$(awk '/^\[\[bin\]\]/{b=1} b && /^name/{gsub(/"/,"",$3); print $3; exit}' apps/cli/Cargo.toml)
LOWER=$(echo "$NAME" | tr '[:upper:]' '[:lower:]')
APP="$LOWER-desktop"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' apps/desktop/Cargo.toml | head -1)
WHAT=${1:-install}

cargo build --release -p reader-desktop -p reader-cli

desktop_entry() { # Exec command
  cat <<EOF
[Desktop Entry]
Type=Application
Name=$NAME
GenericName=PDF Reader
Comment=Read PDF documents
Exec=$1 %F
Icon=$ID
Terminal=false
Categories=Office;Viewer;
MimeType=application/pdf;
Keywords=pdf;document;reader;viewer;
StartupNotify=true
StartupWMClass=$ID
EOF
}

# stage ROOT PREFIX EXEC: binaries, desktop entry, icons and (optionally) OCR models under ROOT/PREFIX.
stage() {
  r="$1$2"
  install -Dm755 target/release/reader-desktop "$r/bin/$APP"
  install -Dm755 "target/release/$CLI" "$r/bin/$CLI"
  for size in 16 32 64 128 256 512; do
    install -Dm644 "apps/desktop/assets/icon/png/icon-$size.png" "$r/share/icons/hicolor/${size}x${size}/apps/$ID.png"
  done
  install -Dm644 apps/desktop/assets/icon/icon.svg "$r/share/icons/hicolor/scalable/apps/$ID.svg"
  install -d -m755 "$r/share/applications"
  desktop_entry "$3" > "$r/share/applications/$ID.desktop"
  if [ "${BUNDLE_OCR_MODELS:-0}" = 1 ]; then
    m="${READER_OCR_MODELS:-$HOME/.cache/reader-ocr/models}"
    mkdir -p "$r/share/$ID/ocr-models"
    for d in PP-OCRv6_small_det PP-OCRv6_small_rec; do cp -R "$m/$d" "$r/share/$ID/ocr-models/"; done
  fi
}

case "$WHAT" in
install)
  PREFIX=${2:-$HOME/.local}
  stage "" "$PREFIX" "$PREFIX/bin/$APP"
  update-desktop-database "$PREFIX/share/applications" 2>/dev/null || true
  gtk-update-icon-cache -q -t "$PREFIX/share/icons/hicolor" 2>/dev/null || true
  echo "$PREFIX/bin/$APP, $PREFIX/share/applications/$ID.desktop"
  ;;
deb)
  ARCH=$(dpkg --print-architecture)
  D=target/release/deb/$LOWER
  rm -rf "$D"
  stage "$D" /usr "$APP"
  mkdir -p "$D/DEBIAN"
  # The binaries link only libc; Rune loads Wayland, X11, xkbcommon, Vulkan and fontconfig at run time.
  cat > "$D/DEBIAN/control" <<EOF
Package: $LOWER
Version: $VERSION
Architecture: $ARCH
Maintainer: ${MAINTAINER:-$NAME maintainers <noreply@localhost>}
Section: text
Priority: optional
Depends: libc6 (>= 2.35), libgcc-s1
Recommends: libvulkan1, mesa-vulkan-drivers | nvidia-vulkan-icd, libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, libfontconfig1, libx11-6, libx11-xcb1, libxcursor1, xdg-desktop-portal
Description: Fast PDF reader
 A native PDF reader with tabs, text selection, search and OCR, and $CLI,
 a command-line tool with JSON output for scripts.
EOF
  OUT="target/release/${LOWER}_${VERSION}_$ARCH.deb"
  dpkg-deb --root-owner-group -Zxz --build "$D" "$OUT" >/dev/null
  echo "$OUT"
  ;;
appimage)
  ARCH=$(uname -m)
  A=target/release/AppDir
  rm -rf "$A"
  stage "$A" /usr "$APP"
  cp "$A/usr/share/applications/$ID.desktop" "$A/usr/share/icons/hicolor/scalable/apps/$ID.svg" "$A/"
  printf '#!/bin/sh\nHERE=$(dirname "$(readlink -f "$0")")\nexec "$HERE/usr/bin/%s" "$@"\n' "$APP" > "$A/AppRun"
  chmod +x "$A/AppRun"
  # appimagetool, fetched once into its own directory (not published, not run from the AppDir).
  T=target/tools/appimagetool
  if [ ! -x "$T/appimagetool" ]; then
    mkdir -p "$T"
    curl -fsSL -o "$T/appimagetool.part" "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage"
    chmod +x "$T/appimagetool.part" && mv "$T/appimagetool.part" "$T/appimagetool"
  fi
  OUT="target/release/$NAME-$VERSION-$ARCH.AppImage"
  # No FUSE needed: the tool extracts itself.
  APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$ARCH "$T/appimagetool" --no-appstream "$A" "$OUT" >/dev/null
  echo "$OUT"
  ;;
*)
  echo "usage: $0 install [PREFIX] | deb | appimage" >&2
  exit 2
  ;;
esac
