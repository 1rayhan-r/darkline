#!/bin/bash
# GPU pages must stay inside the page area: each scene in scripts/clip/ (and the unscrolled view)
# snapped headless with the GPU pages and with CPU tiles, then everything outside the page areas
# compared (scripts/clip-check.py). Headless, so it runs on macOS and Linux alike; a headless
# snapshot composites the GPU pages through the same effect slot as a window (gpu.rs). Exit 1 if
# any scene differs. Real windows: scripts/toolbar-check.sh (macOS).
#   scripts/clip-check.sh APP [FILE.pdf]   (default corpus/progit.pdf)
set -u
cd "$(dirname "$0")/.."
APP=$1
PDF=${2:-corpus/progit.pdf}
OUT=out/clip
rm -rf "$OUT"; mkdir -p "$OUT"
S=$(mktemp -d); cp "$PDF" "$S/doc.pdf"
echo '{"events":[]}' > "$S/none.json"
fail=0
for sc in "$S/none.json" scripts/clip/*.json; do
  name=$(basename "$sc" .json); [ "$name" = none ] && name=top
  for theme in dark light; do
    for gpu in 1 0; do
      rm -rf "$S/dirs"
      READER_GPU=$gpu RUNE_DIRS_ROOT="$S/dirs" "$APP" --size 1180x860 --scale 2 --theme $theme --script "$sc" --at 3 \
        --snap "$OUT/$name-$theme-gpu$gpu.png" --tree "$OUT/$name-$theme.json" "$S/doc.pdf" > /dev/null 2>> "$OUT/app.log"
    done
    printf "%-10s %-5s " "$name" "$theme"
    python3 -I scripts/clip-check.py "$OUT/$name-$theme-gpu1.png" "$OUT/$name-$theme-gpu0.png" "$OUT/$name-$theme.json" 2 || fail=1
  done
done
rm -rf "$S"
exit $fail
