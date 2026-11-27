#!/bin/bash
# Form checks in real Wayland windows in a nested GNOME Shell (start.sh): the IRS W-4's fields
# washed, a check box clicked on and another clicked on and off again, the first name typed,
# Tab to the last name, typed, and left by a click beside it, then Save from the question closing asks, the values
# read back by the CLI's forms, the update appended to the original bytes, qpdf --check, and the
# file reopened. Typing and Tab through mouse.py (the window clicked into first); the choice
# menus are checked headless. Screenshots go to out/forms/.
#   scripts/linux-nested/forms.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/forms; mkdir -p "$OUT"
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
[ -f corpus/form_irs_fw4.pdf ] || { echo "corpus/form_irs_fw4.pdf missing" >&2; exit 1; }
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
# click X Y in points of the maximised window (the top bar is 32 points).
click() { python3 -I $HERE/pointer.py "$SCALE" "$(px "$1")" "$(px "$2" 32)" "$(px "$1")" "$(px "$2" 32)" >/dev/null; }
keys() { python3 -I $HERE/mouse.py "$SCALE" "$@" >/dev/null; }
cp corpus/form_irs_fw4.pdf "$W/w4.pdf"
export READER_GPU=${READER_GPU:-0}
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/w4.pdf" > "$W/app.log" 2>&1 & pid=$!
sleep 4
shot fields
# The page fits the width (zoom (1280 - 40) / 612): Step 1(c)'s second and third boxes, then
# the first name.
click 262 457
click 262 480
click 262 480
click 392 309
sleep 1
keys type "Jane Q." key Tab type "Public"
sleep 1
shot typing
click 700 640
sleep 2
shot filled
n=$(grep -c 'edit shown' "$W/app.log")
[ "$n" -eq 5 ] && ok "check boxes clicked on, on and off; first name typed, Tab, last name typed: $n edits ($OUT/filled.png)" || fail "filling ($n edits)"
python3 -I $HERE/rd.py alt F4 >/dev/null 2>&1
sleep 2
click 806 422
for _ in $(seq 100); do kill -0 $pid 2>/dev/null || break; sleep 0.1; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'saved .*w4.pdf (incremental' "$W/app.log" && cmp -s -n "$(stat -c %s corpus/form_irs_fw4.pdf)" corpus/form_irs_fw4.pdf "$W/w4.pdf" && ok "saved as an incremental update" || fail "save"
vals=$("$CLI" forms "$W/w4.pdf" --json | python3 -c "import json,sys; print(' '.join(str(f.get('value')) for f in json.load(sys.stdin)['fields'] if f['type'] == 'checkbox'))")
[ "$vals" = "Off 2 Off Off Off" ] && ok "the CLI reads back the check boxes: $vals" || fail "values read back: $vals"
names=$("$CLI" forms "$W/w4.pdf" --json | python3 -c "import json,sys; f=json.load(sys.stdin)['fields']; print(f[0].get('value'), f[1].get('value'))")
[ "$names" = "Jane Q. Public" ] && ok "and the names typed: $names" || fail "names read back: $names"
qpdf --check "$W/w4.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/w4.pdf" 2>&1 | tail -1)"
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/w4.pdf" > "$W/app2.log" 2>&1 & pid=$!
sleep 4
shot reopened
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'form: 48 fields' "$W/app2.log" && ok "the saved file reopens with its values ($OUT/reopened.png)" || fail "reopen"
$HERE/stop.sh
cp "$W"/app*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
