#!/bin/bash
# Checks for images a page already draws, in real Wayland windows in a nested GNOME Shell
# (start.sh): the figure on page 3 of the paper (extracted to a file of its own), picked by a
# click with markup's Select, dragged to another place, shrunk by its top-right corner with its
# shape kept, BackSpace removes it and Ctrl+Z brings it back, Ctrl+S saves an incremental update
# that the CLI reads back where it was put and qpdf checks. Pointer input (pointer.py), keys
# (mouse.py). Screenshots go to out/page-image/.
#   scripts/linux-nested/page-image.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/page-image; mkdir -p "$OUT"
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
# The page fits the width with the markup row on: zoom (1280 - 42) / 612, its top left at 21, 143.
Z=$(python3 -c "print((1280 - 42) / 612)")
# Page-space box "x0 y0 x1 y1" as window points.
win() { python3 -c "z = $Z; r = [$1, $2, $3, $4]; print(*(round(21 + r[0] * z), round(143 + r[1] * z), round(21 + r[2] * z), round(143 + r[3] * z)))"; }
# The last image box the app traced (page space).
traced() { grep -o "trace: image moved .*\[.*\]" "$W/app.log" | tail -1 | sed 's/.*\[\(.*\)\]/\1/; s/,/ /g'; }
"$CLI" pages corpus/attention.pdf -p 3 -o "$W/fig.pdf" >/dev/null
cp "$W/fig.pdf" "$W/doc.pdf"
read -r X0 Y0 X1 Y1 < <("$CLI" images "$W/doc.pdf" --json | python3 -I -c "import json, sys; print(*json.load(sys.stdin)['placements'][0]['bbox'])")
export READER_GPU=${READER_GPU:-0}
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app.log" 2>&1 & pid=$!
sleep 4
# Into the window (keys need its focus), then Markup: Select is its first tool.
click 640 40
click 1192 72
sleep 1
# The figure picked by a click, then dragged up and left by its body.
read -r a b c d < <(win $X0 $Y0 $X1 $Y1)
click $(( (a + c) / 2 )) $(( b + 100 ))
sleep 1
shot picked
drag $(( (a + c) / 2 )) $(( b + 100 )) $(( (a + c) / 2 - 300 )) $(( b + 100 - 120 ))
sleep 1.5
shot moved
read -r m0 m1 m2 m3 < <(traced)
python3 -c "import sys; sys.exit(not ($m0 < $X0 - 100 and $m1 < $Y0 - 30 and abs(($m2 - $m0) - ($X1 - $X0)) < 1))" \
  && ok "picked and moved: [$X0 $Y0] -> [$m0 $m1] ($OUT/picked.png, $OUT/moved.png)" || fail "move: [$X0 $Y0 $X1 $Y1] -> [$m0 $m1 $m2 $m3]"
# Shrunk by its top-right corner: the bottom-left stays, the shape is kept.
read -r a b c d < <(win $m0 $m1 $m2 $m3)
drag "$c" "$b" $(( c - 150 )) $(( b + 120 ))
sleep 1.5
shot resized
read -r r0 r1 r2 r3 < <(traced)
python3 -c "
import sys
w0, h0, w1, h1 = $m2 - $m0, $m3 - $m1, $r2 - $r0, $r3 - $r1
sys.exit(not (w1 < w0 - 30 and abs(w1 / h1 - w0 / h0) < 0.02 and abs($r0 - $m0) < 1 and abs($r3 - $m3) < 1))" \
  && ok "resized by a corner, the shape kept: [$m0 $m1 $m2 $m3] -> [$r0 $r1 $r2 $r3] ($OUT/resized.png)" || fail "resize: [$m0 $m1 $m2 $m3] -> [$r0 $r1 $r2 $r3]"
# Picked again by a click, removed with BackSpace, brought back with Ctrl+Z.
read -r a b c d < <(win $r0 $r1 $r2 $r3)
click $(( (a + c) / 2 )) $(( (b + d) / 2 ))
keys key BackSpace sleep 1.5
shot deleted
keys ctrl z sleep 1.5
shot undone
n=$(grep -c 'edit shown' "$W/app.log")
grep -q 'image removed from page 1: Drawn(0)' "$W/app.log" && [ "$n" -eq 4 ] && ok "removed with BackSpace and back with Ctrl+Z: $n edits ($OUT/deleted.png, $OUT/undone.png)" || fail "delete and undo ($n edits)"
keys ctrl s sleep 1.5
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'saved .*doc.pdf (incremental' "$W/app.log" && cmp -s -n "$(stat -c %s "$W/fig.pdf")" "$W/fig.pdf" "$W/doc.pdf" && ok "Ctrl+S saved an incremental update" || fail "save"
got=$("$CLI" images "$W/doc.pdf" --json | python3 -I -c "import json, sys; print(*[round(v) for v in json.load(sys.stdin)['placements'][0]['bbox']])")
want=$(python3 -c "print(*[round(v) for v in [$r0, $r1, $r2, $r3]])")
[ "$got" = "$want" ] && ok "the CLI reads it back where it was put: $got" || fail "CLI images: $got, not $want"
qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1)"
$HERE/stop.sh
cp "$W"/app.log "$OUT"/ 2>/dev/null; rm -rf "$W"
