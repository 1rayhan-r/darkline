#!/bin/bash
# The tab bar in the window's titlebar, in real windows in a nested GNOME Shell (start.sh), on
# Wayland and on X11 (Xwayland): screenshots of a normal window, 12 and 40 tabs, maximised by a
# double click on empty titlebar space and by the maximise button, restored, moved by dragging
# empty space, and full screen. Look at them; they go to out/titlebar/.
#   scripts/linux-nested/titlebar.sh [SCALE]      # default 1.5, on a 2880x1800 virtual monitor
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
OUT=out/titlebar; mkdir -p "$OUT"
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
$HERE/start.sh "$SCALE" 2880x1800 >/dev/null || exit 1
. "$ROOT/env" || exit 1
if [ "${READER_NESTED:-}" != 1 ] || [ "$WAYLAND_DISPLAY" != nested-0 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
# Full screen on Super+F, in the nested session's own settings.
gsettings set org.gnome.desktop.wm.keybindings toggle-fullscreen "['<Super>f']"
W=$(mktemp -d)
M="python3 -I $HERE/mouse.py $SCALE"
shot() { python3 -I $HERE/shot.py "$1" >/dev/null; }
# geo PNG: the window's left, right and top edges and the titlebar band's middle, in pixels.
geo() { python3 -I -c "
from PIL import Image
im = Image.open('$1').convert('RGB'); px = im.load(); w, h = im.size
light = lambda c: sum(c) > 690
top = next(y for y in range(40, h) if light(px[w // 2, y]))
xs = [x for x in range(w) if light(px[x, top + 200])]
print(xs[0], xs[-1], top)"; }
for i in $(seq -w 1 40); do cp -f corpus/f1040.pdf "$W/form-$i.pdf"; done
FOUR="corpus/attention.pdf corpus/progit.pdf corpus/f1040.pdf corpus/udhr_ar.pdf"
TWELVE="$FOUR corpus/udhr_chn.pdf corpus/map_sf_north.pdf corpus/scan_harryallen.pdf corpus/pdf32000_2008.pdf corpus/pdf_reference_1-7.pdf corpus/bench/paper_gqa_2col.pdf corpus/bench/photo_menu.pdf corpus/bench/cad_nps_floorplans.pdf"
band=$(python3 -I -c "print(round(36 * $SCALE))")

for display in wayland x11; do
  if [ $display = x11 ]; then
    # The nested shell runs no settings daemon to tell Xwayland clients the scale (Xft.dpi).
    run() { env -u WAYLAND_DISPLAY WINIT_X11_SCALE_FACTOR=$(python3 -I -c "import math; print(math.ceil($SCALE))") RUNE_DIRS_ROOT="$W/dirs" "$APP" "$@" > "$W/app.log" 2>&1 & pid=$!; sleep 4.5; }
    frame=$((band * 0 + 28))
  else
    run() { env RUNE_DIRS_ROOT="$W/dirs" "$APP" "$@" > "$W/app.log" 2>&1 & pid=$!; sleep 4; }
    frame=0
  fi
  stop() { kill $pid 2>/dev/null; wait $pid 2>/dev/null; rm -rf "$W/dirs"; }
  p="$OUT/$display-$SCALE"
  run $TWELVE; shot "$p-12tabs.png"; stop
  run "$W"/form-*.pdf; shot "$p-40tabs.png"; stop
  run $FOUR; shot "$p-normal.png"
  read -r L R T < <(geo "$p-normal.png")
  y=$((T + frame + band / 2))
  gap=$((R - band * 5))     # between the + and the window's buttons (Wayland) or the right edge (X11)
  $M at $gap $y dbl sleep 2; shot "$p-maximised-dblclick.png"
  read -r _ _ MT < <(geo "$p-maximised-dblclick.png")
  $M at $(( (L + R) / 2 + 400 )) $((MT + frame + band / 2)) dbl sleep 2; shot "$p-restored-dblclick.png"
  $M at $gap $y drag -450 300 sleep 2; shot "$p-moved.png"
  if [ $display = wayland ]; then
    read -r L2 R2 T2 < <(geo "$p-moved.png")
    $M at $((R2 - band * 5 / 3)) $((T2 + band / 2)) click sleep 2; shot "$p-maximised-button.png"
  fi
  $M super f sleep 2; shot "$p-fullscreen.png"; $M super f sleep 1
  stop
done
$HERE/stop.sh
rm -rf "$W"
ls "$OUT"/*-"$SCALE"-*.png
