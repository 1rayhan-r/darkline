#!/bin/bash
# Signature checks in real Wayland windows in a nested GNOME Shell (start.sh): the markup row's
# Sign button opens New Signature (no signatures kept yet), two strokes drawn on its pad, Save
# Signature, a click on the page places it, a drag moves it; Save from the question closing asks,
# the stamp read back by the CLI, the update appended to the original bytes, qpdf --check; then a
# second launch finds the signature kept. Pointer input (pointer.py), as markup.sh. Screenshots
# go to out/sign/.
#   scripts/linux-nested/sign.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/sign; mkdir -p "$OUT"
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
cp corpus/attention.pdf "$W/doc.pdf"
export READER_GPU=${READER_GPU:-0}
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app.log" 2>&1 & pid=$!
sleep 4
# Markup, then Sign: the pad is at (416, 326), 448 x 160 points.
click 1192 72
click 268 112
sleep 1
drag 450 430 620 380
drag 470 445 800 425
sleep 1
shot drawn
click 805 550
sleep 1
click 640 620
sleep 2
shot placed
drag 640 620 640 470
sleep 2
shot moved
n=$(grep -c 'edit shown' "$W/app.log")
[ "$n" -eq 2 ] && ok "drawn, kept, placed and moved: $n edits ($OUT/placed.png, $OUT/moved.png)" || fail "signing ($n edits)"
ls "$W"/dirs/data/*/signatures/*.json >/dev/null 2>&1 && ok "kept in the app's data folder" || fail "not kept"
python3 -I $HERE/rd.py alt F4 >/dev/null 2>&1
sleep 2
click 806 422
for _ in $(seq 100); do kill -0 $pid 2>/dev/null || break; sleep 0.1; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'saved .*doc.pdf (incremental' "$W/app.log" && cmp -s -n "$(stat -c %s corpus/attention.pdf)" corpus/attention.pdf "$W/doc.pdf" && ok "saved as an incremental update" || fail "save"
types=$("$CLI" annotations "$W/doc.pdf" -p 1 --no-raw --json | python3 -c "import json,sys; print(' '.join(a['subtype'] + ('+appearance' if a.get('appearance') else '') for a in json.load(sys.stdin)['annotations']))")
[ "$types" = "Stamp+appearance" ] && ok "the CLI reads back: $types" || fail "annotations read back: $types"
qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1)"
# Again: the Sign button now opens the kept signatures (markup mode is back with the session).
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app2.log" 2>&1 & pid=$!
sleep 4
click 268 112
sleep 1
shot kept
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q '1 saved signatures read' "$W/app2.log" && ok "the next launch finds it kept ($OUT/kept.png)" || fail "kept signature not found"
$HERE/stop.sh
cp "$W"/app*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
