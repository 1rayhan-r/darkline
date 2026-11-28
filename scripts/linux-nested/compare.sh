#!/bin/bash
# Compare in real Wayland windows in a nested GNOME Shell (start.sh): two versions compared from a
# tab's right-click (Compare with Current Tab); F7 through the changes (a word, a deleted page),
# the Changes list, the change map's card; the PDF reference with a page inserted (the old pane
# holds while the new one shows it); a drawing with a room moved (both places outlined).
# Fixtures: OLD/NEW pairs in $FIX (progit, ref, plan; see docs/decisions.md "Compare UI").
# The CPU path unless READER_GPU is set (GPU pages aren't clipped in nested GNOME yet).
# Screenshots go to out/compare/.
#   FIX=/tmp/cmp scripts/linux-nested/compare.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
FIX=${FIX:-/tmp/cmp}
OUT=out/compare; mkdir -p "$OUT"
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
$HERE/start.sh "$SCALE" >/dev/null || exit 1
. "$ROOT/env" || exit 1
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
m() { local x=$1 y=$2; shift 2; python3 -I $HERE/mouse.py "$SCALE" at "$(px "$x")" "$(px "$y" 32)" "$@" >/dev/null; }
# compare NAME: open the pair (new last, so it's current), compare from the old tab's menu.
compare() {
  env RUNE_DIRS_ROOT="$W/dirs-$1" READER_GPU=${READER_GPU:-0} READER_TRACE=1 "$APP" "$FIX/$1-old.pdf" "$FIX/$1-new.pdf" > "$W/$1.log" 2>&1 & pid=$!
  sleep 4
  # The tab menu's Compare with Current Tab, its fifth item (133 pt below the press).
  m 150 18 right sleep 0.6 rel "$(px 95)" "$(px 133)" click sleep 2
}
compare progit
grep -q "compare: 4 changes" "$W/progit.log" && ok "progit: 4 changes (a word, a page deleted, a page moved, a line stamped)" || fail "progit: $(grep -o 'compare: .*' "$W/progit.log")"
m 900 400 click key F7 sleep 1
shot progit-word
m 900 400 key F7 sleep 1
shot progit-deleted-page
# The change map's card: the pointer on the first change's tick, held.
m 1265 188 sleep 0.2
m 1266 188 sleep 1
shot progit-card
kill $pid; wait $pid 2>/dev/null
compare ref
grep -q "compare: 1 changes" "$W/ref.log" && ok "the reference with a page inserted: 1 change" || fail "ref: $(grep -o 'compare: .*' "$W/ref.log")"
m 900 400 click key F7 sleep 1.5
shot ref-inserted
kill $pid; wait $pid 2>/dev/null
compare plan
grep -q "compare: 2 changes" "$W/plan.log" && ok "the plan with a room moved: its two places" || fail "plan: $(grep -o 'compare: .*' "$W/plan.log")"
m 900 400 click key F7 sleep 1
shot plan-moved
kill $pid; wait $pid 2>/dev/null
$HERE/stop.sh >/dev/null 2>&1
rm -rf "$W"
exit $fails
