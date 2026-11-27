#!/bin/bash
# Editing checks in real Wayland windows in a nested GNOME Shell (start.sh): the page sidebar's
# thumbnails, a page dragged to a new place, a PDF dragged in from another app, the unsaved-changes question,
# saving, and the saved file reopened. Input goes through the compositor (rd.py, pointer.py), as a
# person's would. Screenshots go to out/edit/; each check prints ok or FAIL.
#   scripts/linux-nested/edit.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/edit; mkdir -p "$OUT"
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
# click X Y: a press and release at a point of the (maximised) window, in points.
click() { python3 -I $HERE/pointer.py "$SCALE" "$(px "$1")" "$(px "$2" 32)" "$(px "$1")" "$(px "$2" 32)" >/dev/null; }
px() { python3 -c "print($1 * $SCALE + ${2:-0} * $SCALE)"; }
cp corpus/progit.pdf "$W/doc.pdf"
# GPU frames in the headless virtual monitor miss the renderer's 2 s watchdog and stall input:
# CPU tiles here (READER_GPU=1 to try them anyway).
export READER_GPU=${READER_GPU:-0}
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app.log" 2>&1 & pid=$!
sleep 4
# Sidebar on (the toolbar's button), then page 1 dragged below page 2. (Keys the compositor sends
# don't reach Rune's window here, nor do its presses pick from rune-kit's pop-up menus; the
# shortcuts and the page menu are checked headless.)
click 20 72
sleep 2
python3 -I $HERE/pointer.py "$SCALE" "$(px 130)" "$(px 222 32)" "$(px 130)" "$(px 520 32)" >/dev/null
sleep 2
shot pages
grep -q 'edit shown: 501 pages in .*, 501 kept' "$W/app.log" && ok "a page dragged to another place ($OUT/pages.png)" || fail "drag to reorder"

# A PDF dragged from a GTK window onto the sidebar's second thumbnail goes in after it.
python3 -I $HERE/dragsrc.py "$PWD/corpus/f1040.pdf" > "$W/src.log" 2>&1 & src=$!
sleep 2
shot before-drop
read -r X0 Y0 < <(python3 -I -c "
from PIL import Image
im = Image.open('$OUT/before-drop.png').convert('RGB'); w, h = im.size; px = im.load()
pts = [(x, y) for y in range(0, h, 4) for x in range(0, w, 4) if px[x, y] == (255, 0, 255)]
xs = [p[0] for p in pts] or [w / 2]; ys = [p[1] for p in pts] or [h / 2]
print((min(xs) + max(xs)) / 2, (min(ys) + max(ys)) / 2)")
python3 -I $HERE/pointer.py "$SCALE" "$X0" "$Y0" "$(px 130)" "$(px 418 32)" >/dev/null
kill $src 2>/dev/null
sleep 3
shot dropped
grep -q 'edit shown: 503 pages' "$W/app.log" && ok "a PDF dropped on the sidebar is inserted ($OUT/dropped.png)" || fail "drop to insert"

# Closing the window asks about the unsaved changes; Save saves and closes.
python3 -I $HERE/rd.py alt F4 >/dev/null 2>&1
sleep 2
shot closing
click 806 422
for _ in $(seq 100); do kill -0 $pid 2>/dev/null || break; sleep 0.1; done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'saved .*doc.pdf' "$W/app.log" && ok "closing asks, and Save saves ($OUT/closing.png)" || fail "unsaved-changes question"
pages=$("$CLI" info "$W/doc.pdf" --no-analysis --no-structure --json | python3 -c "import json,sys; print(json.load(sys.stdin)['page_count'])")
qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && [ "$pages" = 503 ] && ok "the saved file passes qpdf --check, $pages pages" || fail "saved file ($pages pages, qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1))"

# The saved file reopened (its sidebar remembered) shows the edits.
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/app2.log" 2>&1 & pid=$!
sleep 5
shot reopened
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'first page visible' "$W/app2.log" && ok "the saved file reopens ($OUT/reopened.png)" || fail "reopen"

$HERE/stop.sh
cp "$W"/app*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
