#!/bin/bash
# Markup checks in real Wayland windows in a nested GNOME Shell (start.sh): the Markup button and
# its row, a highlight dragged over text, a rectangle, ink, an arrow and a note drawn, the
# rectangle picked and moved, then Save from the question closing asks, the annotations read back
# by the CLI and qpdf --check. Pointer input only (keys the compositor sends don't reach Rune's
# window here; the shortcuts are checked headless). Screenshots go to out/markup/.
#   scripts/linux-nested/markup.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/markup; mkdir -p "$OUT"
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
# CPU tiles: GPU frames in the headless virtual monitor stall input (docs/linux.md).
export READER_GPU=${READER_GPU:-0}
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app.log" 2>&1 & pid=$!
sleep 4
# The Markup button (before Find), then the tools in its row.
click 1222 72
sleep 1
shot row
click 58 112; drag 300 330 900 470
click 208 112; drag 300 560 700 700
click 178 112; drag 800 560 1000 660
click 238 112; drag 1000 300 1150 420
click 148 112; click 1150 200
sleep 1
shot note
# A press outside the note's editor closes it; then Select, and the rectangle, picked by its
# left edge, moves.
click 28 112
click 28 112
drag 300 630 360 650
sleep 2
shot annotated
n=$(grep -c 'edit shown' "$W/app.log")
[ "$n" -ge 6 ] && ok "highlight, rectangle, ink, arrow and note drawn, the rectangle moved: $n edits ($OUT/annotated.png)" || fail "drawing ($n edits)"
# Closing asks about the changes; Save saves and closes.
python3 -I $HERE/rd.py alt F4 >/dev/null 2>&1
sleep 2
click 806 422
for _ in $(seq 100); do kill -0 $pid 2>/dev/null || break; sleep 0.1; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'saved .*doc.pdf (incremental' "$W/app.log" && ok "saved as an incremental update" || fail "save"
types=$("$CLI" annotations "$W/doc.pdf" -p 1 --no-raw --json | python3 -c "import json,sys; print(' '.join(sorted(a['subtype'] for a in json.load(sys.stdin)['annotations'])))")
[ "$types" = "Highlight Ink Line Square Text" ] && ok "the CLI reads back: $types" || fail "annotations read back: $types"
qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1)"
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app2.log" 2>&1 & pid=$!
sleep 4
shot reopened
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'first page visible' "$W/app2.log" && ok "the saved file reopens with its annotations ($OUT/reopened.png)" || fail "reopen"

# Redaction: the Redact tool marks an area over the text, Apply Redactions asks (a danger button),
# the result is checked by extracting the text again; Save rewrites the file, checked again.
cp corpus/attention.pdf "$W/red.pdf"
env RUNE_DIRS_ROOT="$W/dirs3" READER_TRACE=1 "$APP" "$W/red.pdf" > "$W/app3.log" 2>&1 & pid=$!
sleep 4
click 1222 72
click 298 112
drag 200 320 1100 520
sleep 1
shot redact-marked
click 591 112
sleep 1
shot redact-confirm
click 777 442
sleep 2
shot redacted
grep -q 'redacted 1 areas: .*glyphs_removed: [1-9]' "$W/app3.log" && ok "marked, confirmed and applied, the text gone on re-extraction ($OUT/redacted.png)" || fail "redaction"
python3 -I $HERE/rd.py alt F4 >/dev/null 2>&1
sleep 2
click 806 422
for _ in $(seq 100); do kill -0 $pid 2>/dev/null || break; sleep 0.1; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'saved .*red.pdf (rewrite' "$W/app3.log" && qpdf --check "$W/red.pdf" >/dev/null 2>&1 && ok "saved as a checked rewrite; qpdf --check" || fail "redacted save"

$HERE/stop.sh
cp "$W"/app*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
