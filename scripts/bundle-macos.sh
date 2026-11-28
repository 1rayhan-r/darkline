#!/bin/sh
# Make a macOS .app from the release build, signed ad hoc (or with READER_CODESIGN_IDENTITY). The
# name and bundle id come from apps/desktop/src/brand.rs, the one place they are spelled.
#   scripts/bundle-macos.sh               target/<profile>/<Name>.app, for this Mac
#   scripts/bundle-macos.sh --universal   target/universal/<profile>/<Name>.app, arm64 + x86_64
# The CLI rides along as its own binary, Contents/Helpers/<cli> (the app menu's Install Command
# Line Tool links it onto the PATH): a separate executable, not the app's in another mode, so it
# starts in a millisecond without AppKit or Metal.
set -eu
cd "$(dirname "$0")/.."
ROOT=$PWD
. scripts/brand.sh
# The shipping profile (fat LTO, Cargo.toml); PROFILE=release for a quicker local bundle.
PROFILE=${PROFILE:-dist}
case "${1:-}" in
  "")
    cargo build --locked --profile "$PROFILE" -p reader-desktop -p reader-cli
    OUT="target/$PROFILE"
    BIN="$OUT/reader-desktop"
    CLIBIN="$OUT/$CLI"
    ;;
  --universal)
    cargo build --locked --profile "$PROFILE" -p reader-desktop -p reader-cli --target aarch64-apple-darwin --target x86_64-apple-darwin
    OUT="target/universal/$PROFILE"
    BIN="$OUT/reader-desktop"
    CLIBIN="$OUT/$CLI"
    mkdir -p "$OUT"
    lipo -create -output "$BIN" "target/aarch64-apple-darwin/$PROFILE/reader-desktop" "target/x86_64-apple-darwin/$PROFILE/reader-desktop"
    lipo -create -output "$CLIBIN" "target/aarch64-apple-darwin/$PROFILE/$CLI" "target/x86_64-apple-darwin/$PROFILE/$CLI"
    ;;
  *)
    echo "usage: $0 [--universal]" >&2
    exit 2
    ;;
esac
# CFBundleVersion must be numbers: a dev build's run number, else X.Y.Z as one number (Hex's).
case "$VERSION" in
  0.0.0-dev-[0-9]*) BUILD=${VERSION#0.0.0-dev-} ;;
  *) BUILD=$(printf '%s\n' "${VERSION%%-*}" | awk -F. '{ print ($1 * 10000) + ($2 * 100) + $3 }') ;;
esac
APP="$OUT/$NAME.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Helpers" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/$NAME"
cp "$CLIBIN" "$APP/Contents/Helpers/$CLI"
# The icon (apps/desktop/assets/icon), a plain .icns as Deadbolt's and Knife's bundles carry.
cp apps/desktop/assets/icon/icon.icns "$APP/Contents/Resources/icon.icns"
# PP-OCR models (optional on macOS, where Apple Vision is the default): BUNDLE_OCR_MODELS=1
# copies the detection and recognition models (31 MB) from crates/ocr/scripts/fetch-models.sh's
# directory into the bundle, for vertical CJK and as a fallback.
if [ "${BUNDLE_OCR_MODELS:-0}" = 1 ]; then
  M="${READER_OCR_MODELS:-$HOME/.cache/reader-ocr/models}"
  mkdir -p "$APP/Contents/Resources/ocr-models"
  for m in PP-OCRv6_small_det PP-OCRv6_small_rec; do cp -R "$M/$m" "$APP/Contents/Resources/ocr-models/"; done
fi
# The languages the app speaks (crates/i18n/locales), so macOS treats it as localised: the
# per-app language in System Settings lists them, and NSLocale.preferredLanguages follows it.
LOCALIZATIONS=$(for f in "$ROOT"/crates/i18n/locales/*.ftl; do printf '<string>%s</string>' "$(basename "$f" .ftl)"; done)
cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>$ID</string>
  <key>CFBundleExecutable</key><string>$NAME</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundleVersion</key><string>$BUILD</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleLocalizations</key><array>$LOCALIZATIONS</array>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>PDF document</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key><array><string>com.adobe.pdf</string></array>
    </dict>
  </array>
</dict>
</plist>
EOF
# Ad hoc, as Deadbolt's and Hex's build jobs sign: the Release workflow's sign-macos job signs
# with the Developer ID when it has one (.github/release/sign-macos.sh).
# The helper first: a bundle's signature seals the code inside it, which must be signed already.
IDENTITY=${READER_CODESIGN_IDENTITY:--}
if [ "$IDENTITY" = - ]; then
  codesign --force --sign - --identifier "$ID.cli" "$APP/Contents/Helpers/$CLI" >&2
  codesign --force --sign - "$APP" >&2
else
  codesign --force --timestamp --options runtime --sign "$IDENTITY" --identifier "$ID.cli" "$APP/Contents/Helpers/$CLI" >&2
  codesign --force --timestamp --options runtime --sign "$IDENTITY" "$APP" >&2
fi
codesign --verify --deep --strict "$APP" >&2
echo "$APP"
