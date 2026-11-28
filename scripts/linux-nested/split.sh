#!/bin/bash
# Split View in real Wayland windows in a nested GNOME Shell (start.sh): two documents split from
# the chooser (Shift+Alt+N, Return), synced from the divider's button; a wheel over the focused
# pane and one over the other move both by the locked offset; Alt and the wheel move one alone and
# lock the new offset; the same document split against itself; a narrow window shows one pane.
# Checked from the app's trace ("split pane ... leads"); screenshots go to out/split/.
#   scripts/linux-nested/split.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
OUT=out/split; mkdir -p "$OUT"
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
$HERE/start.sh "$SCALE" >/dev/null || exit 1
. "$ROOT/env" || exit 1
# Everything below must reach the nested shell, not the desktop you're logged into.
if [ "${READER_NESTED:-}" != 1 ] || [ "$WAYLAND_DISPLAY" != nested-0 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
W=$(mktemp -d)
fails=0
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; fails=$((fails + 1)); }
shot() { python3 -I $HERE/shot.py "$OUT/$1.png" >/dev/null; }
px() { python3 -c "print($1 * $SCALE + ${2:-0} * $SCALE)"; }
# m X Y OPS...: the pointer to (X, Y) in points of the maximised window (the top bar is 32
# points), then mouse.py's ops there.
m() { local x=$1 y=$2; shift 2; python3 -I $HERE/mouse.py "$SCALE" at "$(px "$x")" "$(px "$y" 32)" "$@" >/dev/null; }
leads() { grep -c "split pane $1 at" "$W/app.log"; }
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" corpus/attention.pdf corpus/pdf32000_2008.pdf > "$W/app.log" 2>&1 & pid=$!
sleep 4
# Split: the chooser in the right pane; Return picks the other tab.
m 640 400 click chord shift+alt n sleep 1
shot chooser
m 640 400 key Return sleep 1.5
shot split
# The sync button sits on the divider, halfway down the canvas (canvas 8..1272 x 92..760).
m 640 426 click sleep 0.5
m 950 400 wheel 12 sleep 1
a=$(leads 1)
m 330 400 wheel 6 sleep 1
b=$(leads 0)
shot synced
[ "$a" -gt 0 ] && [ "$b" -gt 0 ] && ok "synced: the focused pane led $a steps, the other (unfocused) $b ($OUT/synced.png)" || fail "sync: right led $a, left $b"
last=$(grep "split pane" "$W/app.log" | tail -1)
# Alt and the wheel: the right pane alone, then locked at the new offset.
m 950 400 altwheel 6 sleep 0.5
m 950 400 wheel 3 sleep 1
shot adjusted
after=$(grep "split pane" "$W/app.log" | tail -1)
python3 -I - "$last" "$after" <<'PY' && ok "Alt and the wheel moved one pane, the offset locked anew ($OUT/adjusted.png)" || fail "alt adjust: $last / $after"
import re, sys
f = lambda s: [float(x) for x in re.findall(r'pane (\d) at (-?[\d.]+) leads, the other to (-?[\d.]+)', s)[0]]
a, b = f(sys.argv[1]), f(sys.argv[2])
# The offset right less left, before (the left pane led) and after (the right one led).
off = lambda p: (p[2] - p[1]) if p[0] == 0 else (p[1] - p[2])
print(f"offset before {off(a):.3f}, after {off(b):.3f}")
sys.exit(0 if abs(off(b) - off(a)) > 0.2 else 1)
PY
# Ctrl+W closes the focused pane; the other takes the canvas.
m 950 400 click ctrl w sleep 1
grep -q "tab closed, 1 open" "$W/app.log" && ok "Ctrl+W closed the focused pane's tab, one left" || fail "close pane"
# The same document split against itself: the chooser's only row is This Document.
m 640 400 click chord shift+alt n sleep 1 key Return sleep 1.5
m 950 400 wheel 15 sleep 1
shot same
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q '"split"' "$W/dirs/state/"*/session.json && ok "the split is in the saved session" || fail "session"
# A narrow window: the focused pane alone, with its 1 of 2.
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" --size 540x640 > "$W/app2.log" 2>&1 & pid=$!
sleep 4
shot narrow
kill $pid 2>/dev/null; wait $pid 2>/dev/null
$HERE/stop.sh >/dev/null 2>&1
cp "$W/app.log" "$OUT/app.log"
rm -rf "$W"
exit $fails
