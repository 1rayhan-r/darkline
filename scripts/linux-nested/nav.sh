#!/bin/bash
# Back and Forward in real Wayland windows in a nested GNOME Shell (start.sh): two jumps in the
# paper (Go to Page 2 from the page number, then a citation link on page 2 to the references),
# then Alt+Left and mouse button 4 back, mouse button 5 and Alt+Right forward; every place comes
# back within a point (the app's trace, checked as the headless scripts do); then a link to the
# web shows its address and goes to the desktop portal. Pointer and keys through mouse.py.
# Screenshots go to out/nav/.
#   scripts/linux-nested/nav.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
OUT=out/nav; mkdir -p "$OUT"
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
# m X Y OPS...: the pointer to (X, Y) in points of the maximised window (the top bar is 32
# points), then mouse.py's ops there.
m() { local x=$1 y=$2; shift 2; python3 -I $HERE/mouse.py "$SCALE" at "$(px "$x")" "$(px "$y" 32)" "$@" >/dev/null; }
export READER_GPU=${READER_GPU:-0}
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" corpus/attention.pdf > "$W/app.log" 2>&1 & pid=$!
sleep 4
# Go to Page from the page number in the toolbar, then 2.
m 54 72 click sleep 0.5 type 2 key Return sleep 1
# The page fits the width: zoom (1280 - 42) / 612, its left at 21; page 2's top at 104. The first
# citation on it ([326, 99, 338, 108]) links to the references on page 11.
read -r LX LY < <(python3 -c "z = (1280 - 42) / 612; print(round(21 + 332 * z), round(104 + 103.5 * z))")
m "$LX" "$LY" sleep 0.5
shot link
m "$LX" "$LY" click sleep 1.5
shot followed
grep -q 'link to page 11' "$W/app.log" && ok "the citation link followed to page 11 ($OUT/link.png, $OUT/followed.png)" || fail "link"
m 900 500 alt Left sleep 1
shot back-key
m 900 500 back sleep 1
shot back-button
m 900 500 forward sleep 1
m 900 500 alt Right sleep 1
shot forward
# A link to the web on page 11 ([163, 127, 238, 138]): its address in a pill while the pointer is
# over it, and a click hands it to the desktop portal's OpenURI (watched on the nested session's
# own bus; whatever opens it opens in the nested session).
dbus-monitor --session "interface='org.freedesktop.portal.OpenURI'" > "$W/bus.log" 2>&1 & mon=$!
m 54 72 click sleep 0.5 type 11 key Return sleep 1
read -r UX UY < <(python3 -c "z = (1280 - 42) / 612; print(round(21 + 200 * z), round(104 + 132.5 * z))")
m "$UX" "$UY" sleep 1
shot web-link
m "$UX" "$UY" click sleep 2
kill $mon 2>/dev/null
grep -q 'link opens http://arxiv.org/abs/1610.02357' "$W/app.log" && grep -q 'member=OpenURI' "$W/bus.log" && grep -q 'arxiv.org/abs/1610.02357' "$W/bus.log"   && ok "a web link: its address in a pill, and the click handed to the portal's OpenURI ($OUT/web-link.png)" || fail "web link: $(grep -c OpenURI "$W/bus.log") portal calls"
kill $pid 2>/dev/null; wait $pid 2>/dev/null
r=$(python3 -I scripts/nav-check.py "$W/app.log" | tail -1)
[ "$r" = "pushes 3 backs 2 forwards 2 all within 1 pt" ] && ok "Alt+Left, mouse button 4, mouse button 5, Alt+Right: $r ($OUT/back-key.png, $OUT/back-button.png, $OUT/forward.png)" || fail "back and forward: $r"
$HERE/stop.sh
cp "$W"/app.log "$OUT"/ 2>/dev/null; rm -rf "$W"
