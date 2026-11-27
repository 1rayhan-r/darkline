#!/bin/bash
# Crop in a real Wayland window in a nested GNOME Shell (start.sh). The input is a window script
# (Rune replays it into the real window on the wall clock; the window then ignores the system's
# pointer, and the compositor's keys don't reach Rune's window here): Ctrl+K opens crop mode with
# the box fitted to what the page draws; a new box is dragged on the page, its corner pulled out
# and the box moved; the row's Crop button crops; Ctrl+S saves. The page's size read back by the
# CLI is the dragged box, the save incremental, and qpdf --check passes. Then the row's Page Size…
# opens its dialog, A4 is picked and Change Size puts page 1 on A4. Screenshots go to out/crop/.
#   scripts/linux-nested/crop.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/crop; mkdir -p "$OUT"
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
# wait_for LOG TEXT: until the app logs TEXT (60 s at most: the script's clock starts with the
# window's first GPU frame, seconds after its first page shows, and a busy machine slows the
# window's replay further).
wait_for() { for _ in $(seq 600); do grep -q "$2" "$1" && return 0; sleep 0.1; done; return 1; }
size() { "$CLI" info "$1" --json | python3 -c "import json,sys; p=json.load(sys.stdin)['pages'][0]; print('%.0f %.0f' % (p['width'], p['height']))"; }
# CPU tiles: GPU frames in the headless virtual monitor stall input (docs/linux.md).
export READER_GPU=${READER_GPU:-0}

# Points in the window (the page at its fitted 203%).
cat > "$W/crop.json" <<'EOF'
[{"t": 1.5, "type": "key", "name": "k", "cmd": true},
 {"t": 3.0, "type": "drag", "x": 200, "y": 188, "dx": 400, "dy": 247, "dur": 0.4},
 {"t": 4.0, "type": "drag", "x": 600, "y": 435, "dx": 200, "dy": 133, "dur": 0.4},
 {"t": 5.0, "type": "drag", "x": 466, "y": 368, "dx": 67, "dy": 33, "dur": 0.4},
 {"t": 6.5, "type": "click", "key": "crop-apply"},
 {"t": 7.5, "type": "key", "name": "s", "cmd": true}]
EOF
cp corpus/attention.pdf "$W/doc.pdf"
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" --window-script "$W/crop.json" "$W/doc.pdf" > "$W/app.log" 2>&1 & pid=$!
wait_for "$W/app.log" 'crop box fitted' && sleep 0.5 && shot fitted
grep -q 'crop box fitted on page 1: Some' "$W/app.log" && ok "Ctrl+K: crop mode, the box fitted to the page's content ($OUT/fitted.png)" || fail "crop mode"
wait_for "$W/app.log" 'after Some("move")' && sleep 1 && shot dragged
for how in new edges move; do
  line=$(grep -o "crop box on page 1: Some(.*after Some(\"$how\")" "$W/app.log" | tail -1)
  [ -n "$line" ] && ok "drag ($how): ${line#crop box on page 1: }" || fail "drag: $how"
done
wait_for "$W/app.log" 'saved .*doc.pdf' && sleep 0.3 && shot cropped
kill $pid 2>/dev/null; wait $pid 2>/dev/null
box=$(grep -o 'cropped 1 pages to \[[^]]*\]' "$W/app.log" | tail -1 | grep -o '\[.*\]')
[ -n "$box" ] && ok "the Crop button cropped page 1 to $box (points from the page's top-left; $OUT/cropped.png)" || fail "crop"
grep -q 'saved .*doc.pdf (incremental' "$W/app.log" && ok "Ctrl+S saved an incremental update" || fail "save: $(grep -i saved "$W/app.log" | tail -1)"
want=$(python3 -c "b=${box:-[0,0,0,0]}; print('%.0f %.0f' % (b[2]-b[0], b[3]-b[1]))")
got=$(size "$W/doc.pdf")
[ "$want" != "0 0" ] && [ "$want" = "$got" ] && ok "the saved page is the dragged box: $got points" || fail "saved page $got, dragged $want"
cmp -s -n "$(stat -c %s corpus/attention.pdf)" corpus/attention.pdf "$W/doc.pdf" && ok "the original bytes are kept" || fail "the original bytes changed"
qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1)"

# Page Size: the row's Page Size…, A4 (the dialog's second size, by its place: the segments have no
# keys of their own), Change Size, Ctrl+S.
cat > "$W/size.json" <<'EOF'
[{"t": 1.5, "type": "key", "name": "k", "cmd": true},
 {"t": 3.5, "type": "click", "key": "crop-size"},
 {"t": 5.0, "type": "click", "x": 513, "y": 349},
 {"t": 6.0, "type": "click", "key": "size-ok"},
 {"t": 7.0, "type": "key", "name": "s", "cmd": true}]
EOF
cp corpus/attention.pdf "$W/size.pdf"
env RUNE_DIRS_ROOT="$W/dirs2" READER_TRACE=1 "$APP" --window-script "$W/size.json" "$W/size.pdf" > "$W/app2.log" 2>&1 & pid=$!
wait_for "$W/app2.log" 'page size dialog open' && sleep 1.2 && shot size-dialog
wait_for "$W/app2.log" 'saved .*size.pdf' && sleep 0.3 && shot sized
grep -q 'resized 1 pages to 595 x 842 points (Scale)' "$W/app2.log" && ok "the dialog's A4 and Change Size: page 1 resized, scaled to fit" || fail "resize: $(grep -E 'resized|page size' "$W/app2.log")"
kill $pid 2>/dev/null; wait $pid 2>/dev/null
got=$(size "$W/size.pdf")
[ "$got" = "595 842" ] && ok "Page Size put page 1 on A4: $got points ($OUT/sized.png)" || fail "page size: $got"
grep -q 'saved .*size.pdf (incremental' "$W/app2.log" && ok "saved as an incremental update" || fail "save: $(grep -i saved "$W/app2.log" | tail -1)"
qpdf --check "$W/size.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/size.pdf" 2>&1 | tail -1)"

$HERE/stop.sh
cp "$W"/app*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
