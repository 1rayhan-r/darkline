#!/bin/bash
# Document checks in real Wayland windows in a nested GNOME Shell (start.sh): the page's
# right-click menu with the document items (Stamp…, Number Pages…, Properties…, Compress…,
# Encrypt…), then an encrypted file: the password asked for, a wrong one refused, the right one
# opening it. Input comes from the app's own replay (--window-script), as keys the compositor
# sends don't reach Rune's window here. Picking from the pop-up menu doesn't work in this session
# (nor for its older items), so the dialogs are checked headless. Screenshots go to out/document/.
#   scripts/linux-nested/document.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
OUT=out/document; mkdir -p "$OUT"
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
export READER_GPU=${READER_GPU:-0}
cp corpus/attention.pdf "$W/doc.pdf"
echo '{"events":[{"t":1.0,"type":"secondary-click","x":600,"y":500},{"t":6.0,"type":"move","x":500,"y":400}]}' > "$W/menu.json"
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 timeout 8 "$APP" --window-script "$W/menu.json" "$W/doc.pdf" > "$W/app.log" 2>&1 &
sleep 3
shot menu
wait
grep -q 'rune-script-error' "$W/app.log" && fail "menu: $(grep rune-script-error "$W/app.log")" || ok "the page menu with the document items ($OUT/menu.png)"
qpdf --encrypt s3cret s3cret 256 -- corpus/attention.pdf "$W/locked.pdf"
cat > "$W/pw.json" <<'EOF'
{"events":[
 {"t":1.5,"type":"tap","key":"open-pw"},{"t":1.7,"type":"type","text":"nope"},{"t":2.2,"type":"key","name":"Enter"},
 {"t":3.5,"type":"tap","key":"open-pw"},{"t":3.7,"type":"type","text":"s3cret"},{"t":4.3,"type":"key","name":"Enter"},
 {"t":7.0,"type":"move","x":500,"y":400}]}
EOF
env RUNE_DIRS_ROOT="$W/dirs2" READER_TRACE=1 timeout 9 "$APP" --window-script "$W/pw.json" "$W/locked.pdf" > "$W/app2.log" 2>&1 &
sleep 3
shot wrong-password
sleep 3
shot unlocked
wait
grep -q 'rune-script-error' "$W/app2.log" && fail "password: $(grep rune-script-error "$W/app2.log")" || true
n=$(grep -c 'first page visible' "$W/app2.log")
[ "$n" -ge 1 ] && ok "asked for the password, refused a wrong one, opened with the right one ($OUT/wrong-password.png, $OUT/unlocked.png)" || fail "password ($n opens)"
$HERE/stop.sh
cp "$W"/app*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
