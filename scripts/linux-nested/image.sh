#!/bin/bash
# Image checks in real Wayland windows in a nested GNOME Shell (start.sh): a transparent PNG
# dragged in from a GTK window onto page 1 lands where it's dropped, picked; dragged to another
# place; resized by a corner; BackSpace removes it, Ctrl+Z brings it back; Ctrl+S saves it as an
# incremental update that the CLI lists and qpdf checks. Pointer input (pointer.py), keys
# (mouse.py). Screenshots go to out/image/.
#   scripts/linux-nested/image.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/image; mkdir -p "$OUT"
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
$HERE/start.sh "$SCALE" >/dev/null || exit 1
. "$ROOT/env" || exit 1
# Everything below must reach the nested shell, not the desktop you're logged into.
if [ "${READER_NESTED:-}" != 1 ] || [ "$WAYLAND_DISPLAY" != nested-0 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
W=$(mktemp -d)
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; }
shot() { python3 -I $HERE/shot.py "$OUT/$1.png" >/dev/null; }
px() { python3 -c "print($1 * $SCALE + ${2:-0} * $SCALE)"; }
# click X Y and drag X0 Y0 X1 Y1, in points of the maximised window (the top bar is 32 points).
click() { python3 -I $HERE/pointer.py "$SCALE" "$(px "$1")" "$(px "$2" 32)" "$(px "$1")" "$(px "$2" 32)" >/dev/null; }
drag() { python3 -I $HERE/pointer.py "$SCALE" "$(px "$1")" "$(px "$2" 32)" "$(px "$3")" "$(px "$4" 32)" >/dev/null; }
keys() { python3 -I $HERE/mouse.py "$SCALE" "$@" >/dev/null; }
# The last image rectangle the app traced (page space), as window points with the markup row on
# (zoom 203%, the page's top left at 21, 143): "x0 y0 x1 y1".
rect() { grep -o "trace: image .*\[.*\]" "$W/app.log" | tail -1 | python3 -I -c "
import sys, re
r = [float(v) for v in re.search(r'\[(.*)\]', sys.stdin.read()).group(1).split(',')]
print(*(round(21 + r[0] * 2.03), round(143 + r[1] * 2.03), round(21 + r[2] * 2.03), round(143 + r[3] * 2.03)))"; }
python3 -I -c "
from PIL import Image, ImageDraw
im = Image.new('RGBA', (600, 300), (0, 0, 0, 0)); d = ImageDraw.Draw(im)
d.ellipse((10, 10, 290, 290), fill=(230, 90, 30, 255)); d.rectangle((320, 60, 590, 240), fill=(40, 90, 200, 200))
im.save('$W/logo.png', dpi=(300, 300))"
cp corpus/attention.pdf "$W/doc.pdf"
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app.log" 2>&1 & pid=$!
sleep 4
# The logo dragged from a GTK window onto page 1.
python3 -I $HERE/dragsrc.py "$W/logo.png" > "$W/src.log" 2>&1 & src=$!
sleep 2
shot before-drop
read -r X0 Y0 < <(python3 -I -c "
from PIL import Image
im = Image.open('$OUT/before-drop.png').convert('RGB'); w, h = im.size; px = im.load()
pts = [(x, y) for y in range(0, h, 4) for x in range(0, w, 4) if px[x, y] == (255, 0, 255)]
xs = [p[0] for p in pts] or [w / 2]; ys = [p[1] for p in pts] or [h / 2]
print((min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2)")
# Is the page's left edge (x 21) at mid-height in screenshot $1 the accent?
ringed() { python3 -I -c "
from PIL import Image
import sys
im = Image.open('$OUT/$1.png').convert('RGB'); px = im.load(); s = $SCALE
c = [px[round((21 + d) * s), round((400 + 32) * s)] for d in (0, 1)]
sys.exit(not any(b > r + 60 and b > 150 for r, g, b in c))"; }
# Held over the page for a screenshot: the page ringed in the accent. (A screenshot during a drag
# cancels it, so this one doesn't drop; the next does.)
POINTER_HOLD=3 python3 -I $HERE/pointer.py "$SCALE" "$X0" "$Y0" "$(px 640)" "$(px 520 32)" >/dev/null & drag_pid=$!
sleep 5.5
shot hover
wait $drag_pid
ringed hover && ok "the page ringed in the accent while the image is over it ($OUT/hover.png)" || fail "no ring over the page"
sleep 1
python3 -I $HERE/pointer.py "$SCALE" "$X0" "$Y0" "$(px 640)" "$(px 520 32)" >/dev/null
kill $src 2>/dev/null
sleep 2
shot dropped
ringed dropped && fail "the ring stays after the drop" || ok "the ring gone after the drop"
grep -q 'image logo.png added to page 1' "$W/app.log" && ok "dropped on page 1, picked ($OUT/dropped.png)" || fail "drop"
# Dragged up by its body, then made larger by its bottom-right corner.
read -r a b c d < <(rect)
drag $(( (a + c) / 2 )) $(( (b + d) / 2 )) $(( (a + c) / 2 - 200 )) $(( (b + d) / 2 - 180 ))
sleep 1.5
shot moved
read -r a2 b2 c2 d2 < <(rect)
[ "$(( a - a2 ))" -gt 150 ] && [ "$(( b - b2 ))" -gt 130 ] && ok "moved ($OUT/moved.png)" || fail "move: $a $b -> $a2 $b2"
drag "$c2" "$d2" $(( c2 + 120 )) $(( d2 + 60 ))
sleep 1.5
shot resized
read -r a3 b3 c3 d3 < <(rect)
w2=$(( c2 - a2 )); h2=$(( d2 - b2 )); w3=$(( c3 - a3 )); h3=$(( d3 - b3 ))
[ "$a3" -eq "$a2" ] && [ "$b3" -eq "$b2" ] && [ "$w3" -gt $(( w2 + 80 )) ] && python3 -c "import sys; sys.exit(abs($w3 / $h3 - $w2 / $h2) > 0.05)" \
  && ok "resized by a corner, the shape kept: ${w2}x${h2} -> ${w3}x${h3} ($OUT/resized.png)" || fail "resize: $a2 $b2 $w2 $h2 -> $a3 $b3 $w3 $h3"
# Picked by a click, removed with BackSpace, brought back with Ctrl+Z.
click $(( (a3 + c3) / 2 )) $(( (b3 + d3) / 2 ))
keys key BackSpace sleep 1.5
shot deleted
keys ctrl z sleep 1.5
shot undone
n=$(grep -c 'edit shown' "$W/app.log")
[ "$n" -eq 5 ] && ok "removed with BackSpace and back with Ctrl+Z: $n edits ($OUT/deleted.png, $OUT/undone.png)" || fail "delete and undo ($n edits; moves: $(grep -o 'image moved on page [0-9]* to \[[^]]*\]' "$W/app.log" | tr '\n' ' '))"
keys ctrl s sleep 1.5
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'saved .*doc.pdf (incremental' "$W/app.log" && cmp -s -n "$(stat -c %s corpus/attention.pdf)" corpus/attention.pdf "$W/doc.pdf" && ok "Ctrl+S saved an incremental update" || fail "save"
"$CLI" images "$W/doc.pdf" -p 1 | grep -q '600x300 ' && ok "the CLI lists the 600x300 image on page 1" || fail "CLI images"
qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1)"
pdftoppm -r 60 -f 1 -l 1 -png "$W/doc.pdf" "$OUT/saved" 2>/dev/null
$HERE/stop.sh
cp "$W"/app.log "$OUT"/ 2>/dev/null; rm -rf "$W"
