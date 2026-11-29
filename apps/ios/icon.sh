#!/bin/sh
# Remakes the iOS app icon from the desktop's (apps/desktop/assets/icon/icon-1024.svg): iOS masks a
# full square itself, so the artwork inside the macOS rounded square is cropped onto its own ground
# and scaled with nearest neighbours to keep the pixel art sharp. Needs ImageMagick; commit the PNG.
#   apps/ios/icon.sh
set -eu
cd "$(dirname "$0")/../.."
magick -background none -density 96 apps/desktop/assets/icon/icon-1024.svg -background "#111111" -flatten \
  -crop 824x824+100+100 +repage -filter point -resize 1024x1024 \
  PNG24:apps/ios/Sources/Assets.xcassets/AppIcon.appiconset/icon-1024.png
