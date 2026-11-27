#!/bin/bash
# Text editing checks in real Wayland windows in a nested GNOME Shell (start.sh): the markup row's
# Edit Text tool on the paper's title (a Times subset embedded by pdfTeX): " ñ" typed shows that
# the subset lacks "ñ" and Esc leaves the line as it was; End, "ed", Return changes it; BackSpace
# twice, "s", Return again; Ctrl+S saves. The CLI reads the title back, the original bytes are
# kept (an update), qpdf --check. Keys through mouse.py (the window clicked into first).
# Screenshots go to out/text/.
#   scripts/linux-nested/text.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/text; mkdir -p "$OUT"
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
# click X Y in points of the maximised window (the top bar is 32 points); keys ... as mouse.py.
click() { python3 -I $HERE/pointer.py "$SCALE" "$(px "$1")" "$(px "$2" 32)" "$(px "$1")" "$(px "$2" 32)" >/dev/null; }
keys() { python3 -I $HERE/mouse.py "$SCALE" "$@" >/dev/null; }
cp corpus/attention.pdf "$W/doc.pdf"
export READER_GPU=${READER_GPU:-0}
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app.log" 2>&1 & pid=$!
sleep 4
# Into the window (keys need its focus), Markup, Edit Text, then the title's last word: the page
# fits the width (zoom (1280 - 42) / 612), the title is at (211..400, 150..166) on it.
click 640 600
click 1192 72
click 343 112
click 760 463
keys key End type " ñ"
sleep 1
shot lacking
keys key Escape
sleep 1
click 760 463
keys key End type ed key Return
sleep 1
shot changed
click 760 463
keys key End key BackSpace key BackSpace type s key Return
sleep 1
shot again
keys ctrl s
sleep 2
n=$(grep -c 'edit shown' "$W/app.log")
[ "$n" -eq 2 ] && ok "typed, cancelled with Esc, changed twice (End, BackSpace, Return): $n edits ($OUT/lacking.png, $OUT/changed.png)" || fail "editing ($n edits)"
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'saved .*doc.pdf (incremental' "$W/app.log" && cmp -s -n "$(stat -c %s corpus/attention.pdf)" corpus/attention.pdf "$W/doc.pdf" && ok "Ctrl+S saved an incremental update" || fail "save"
title=$("$CLI" text "$W/doc.pdf" -p 1 | grep -m1 "Attention")
[ "$title" = "Attention Is All You Needs" ] && ok "the CLI reads back: $title" || fail "read back: $title"
qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && ok "qpdf --check" || fail "qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1)"
$HERE/stop.sh
cp "$W"/app*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
