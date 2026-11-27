#!/bin/sh
# Make a macOS .app from the release build. The name and bundle id come from
# apps/desktop/src/brand.rs, the one place they are spelled.
set -eu
cd "$(dirname "$0")/.."
BRAND=apps/desktop/src/brand.rs
NAME=$(sed -n 's/^pub const NAME: &str = "\(.*\)";/\1/p' "$BRAND")
ID=$(sed -n 's/^pub const BUNDLE_ID: &str = "\(.*\)";/\1/p' "$BRAND")
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' apps/desktop/Cargo.toml | head -1)
# The shipping profile (fat LTO, Cargo.toml); PROFILE=release for a quicker local bundle.
PROFILE=${PROFILE:-dist}
cargo build --profile "$PROFILE" -p reader-desktop
APP="target/$PROFILE/$NAME.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "target/$PROFILE/reader-desktop" "$APP/Contents/MacOS/$NAME"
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
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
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
echo "$APP"
