#!/bin/bash
# Desktop checks on Linux in a nested GNOME Shell (start.sh): crisp rendering at a fractional
# scale, copy to the Wayland clipboard, the portal file dialog, drag and drop, session restore.
# Screenshots go to out/linux/; each check prints ok or FAIL.
#   scripts/linux-nested/check.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
P=$(sed -n 's/^pub const NAME: &str = "\(.*\)";/\1/p' apps/desktop/src/brand.rs | tr '[:lower:]' '[:upper:]')
ID=$(sed -n 's/^pub const BUNDLE_ID: &str = "\(.*\)";/\1/p' apps/desktop/src/brand.rs)
APP=${APP:-target/release/reader-desktop}
OUT=out/linux; mkdir -p "$OUT"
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
# run NAME SECONDS ARGS...: the app in the background with a trace in $W/NAME.log
run() { name=$1; secs=$2; shift 2; env RUNE_DIRS_ROOT="$W/dirs-$name" ${P}_TRACE=1 "$APP" "$@" > "$W/$name.log" 2>&1 & pid=$!; sleep "$secs"; }
stop() { kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null; }

# 1. Rendering at the fractional scale: the page's tiles are rendered at zoom x scale.
run render 3 corpus/attention.pdf
python3 -I $HERE/shot.py "$OUT/render.png" >/dev/null
stop
grep -q 'first page visible' "$W/render.log" && ok "renders at scale $SCALE ($OUT/render.png)" || fail "render"

# 2. Copy: drag across the title, Ctrl+C, read the Wayland clipboard from another client.
echo '{"events":[{"t":0.8,"type":"drag","x":330,"y":420,"dx":420,"dy":30,"dur":0.3},{"t":5.0,"type":"key","name":"c","cmd":true}]}' > "$W/copy.json"
run copy 7 --window-script "$W/copy.json" corpus/attention.pdf
got=$(python3 -I $HERE/paste.py | tail -1 | sed "s/^'\(.*\)'$/\1/")
stop
copied=$(sed -n 's/.*copied [0-9]* chars: "\(.*\)"$/\1/p' "$W/copy.log")
[ -n "$copied" ] && [ "$got" = "$copied" ] && ok "copy reaches the clipboard: $got" || fail "copy (app: $copied, clipboard: $got)"

# 3. Portal file dialog: Ctrl+O, type a path, Enter twice; the file opens in a tab.
echo '{"events":[{"t":0.8,"type":"key","name":"o","cmd":true}]}' > "$W/open.json"
run dialog 4 --window-script "$W/open.json" corpus/f1040.pdf
python3 -I $HERE/shot.py "$OUT/dialog.png" >/dev/null
python3 -I $HERE/rd.py ctrl l sleep 0.5 type "$PWD/corpus/attention.pdf" sleep 0.3 key Return sleep 0.8 key Return sleep 3 >/dev/null 2>&1
stop
grep -q 'opened attention.pdf' "$W/dialog.log" && ok "portal dialog opens files ($OUT/dialog.png)" || fail "portal dialog"

# 4. Drag and drop from a GTK window.
run dnd 3 corpus/f1040.pdf
python3 -I $HERE/dragsrc.py "$PWD/corpus/attention.pdf" > "$W/src.log" 2>&1 & src=$!
sleep 2
python3 -I $HERE/shot.py "$W/before.png" >/dev/null
read -r X0 Y0 X1 Y1 < <(python3 -I -c "
from PIL import Image
im = Image.open('$W/before.png').convert('RGB'); w, h = im.size; px = im.load()
pts = [(x, y) for y in range(0, h, 4) for x in range(0, w, 4) if px[x, y] == (255, 0, 255)]
xs = [p[0] for p in pts] or [w / 2]; ys = [p[1] for p in pts] or [h / 2]
print((min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2, w * 0.2, h * 0.75)")
python3 -I $HERE/pointer.py "$SCALE" "$X0" "$Y0" "$X1" "$Y1" >/dev/null
sleep 1.5
python3 -I $HERE/shot.py "$OUT/dnd.png" >/dev/null
kill $src 2>/dev/null; stop
grep -q 'opened attention.pdf' "$W/dnd.log" && ok "drag and drop opens files ($OUT/dnd.png)" || fail "drag and drop"

# 5. Session restore in XDG_STATE_HOME: open two files, close the window, launch without files.
S=$W/xdg; mkdir -p "$S"
env XDG_STATE_HOME="$S" ${P}_TRACE=1 "$APP" corpus/progit.pdf corpus/attention.pdf > "$W/s1.log" 2>&1 & pid=$!
sleep 4; python3 -I $HERE/rd.py alt F4 >/dev/null 2>&1
for _ in $(seq 50); do kill -0 $pid 2>/dev/null || break; sleep 0.1; done; stop
env XDG_STATE_HOME="$S" ${P}_TRACE=1 "$APP" > "$W/s2.log" 2>&1 & pid=$!
sleep 4; python3 -I $HERE/shot.py "$OUT/session.png" >/dev/null; stop
[ -f "$S/$ID/session.json" ] && grep -q 'opened progit.pdf' "$W/s2.log" && grep -q 'opened attention.pdf' "$W/s2.log" \
  && ok "session restored from \$XDG_STATE_HOME/$ID/session.json ($OUT/session.png)" || fail "session restore"

$HERE/stop.sh
rm -rf "$W"
