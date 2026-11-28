#!/bin/bash
# Export in real Wayland windows in a nested GNOME Shell (start.sh): the ≡ menu's File ▸ Export
# submenu, the Markdown sheet, Export… bringing up the portal's save dialog, and Copy as Markdown
# (Ctrl+A, Ctrl+Shift+C). Input is the app's own replay (--window-script); the writing itself is
# checked headless (scripts/export-check.sh). Screenshots go to out/export-nested/.
#   NESTED_ROOT=/tmp/reader-nested-export scripts/linux-nested/export.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
OUT=out/export-nested; mkdir -p "$OUT"
export NESTED_ROOT=${NESTED_ROOT:-/tmp/reader-nested-export}
ROOT=$NESTED_ROOT
$HERE/start.sh "$SCALE" >/dev/null || exit 1
. "$ROOT/env" || exit 1
if [ "${READER_NESTED:-}" != 1 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
W=$(mktemp -d)
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; }
shot() { python3 -I $HERE/shot.py "$OUT/$1.png" >/dev/null; }
cp corpus/attention.pdf "$W/attention.pdf"
cat > "$W/menu.json" <<'EOF'
{"events":[
 {"t":1.5,"type":"tap","key":"app-menu"},{"t":2.0,"type":"tap","key":"popup-sub-0"},{"t":2.5,"type":"tap","key":"popup-sub-0-12"},
 {"t":5.0,"type":"tap","key":"popup-item-12"},
 {"t":7.5,"type":"tap","key":"export-ok"},
 {"t":11.0,"type":"move","x":500,"y":400}]}
EOF
env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 timeout 13 "$APP" --window-script "$W/menu.json" "$W/attention.pdf" > "$W/app.log" 2>&1 &
sleep 4
shot submenu
sleep 2.5
shot sheet
sleep 3.5
shot save-dialog
wait
grep -q 'rune-script-error' "$W/app.log" && fail "menu: $(grep rune-script-error "$W/app.log")" || ok "File ▸ Export ▸ Markdown…, its sheet, Export… ($OUT/submenu.png, sheet.png, save-dialog.png)"
cat > "$W/copy.json" <<'EOF'
{"events":[{"t":1.5,"type":"click","x":600,"y":500},{"t":2.0,"type":"key","name":"a","cmd":true},{"t":2.5,"type":"key","name":"c","cmd":true,"shift":true},{"t":5.0,"type":"move","x":500,"y":400}]}
EOF
env RUNE_DIRS_ROOT="$W/dirs2" READER_TRACE=1 timeout 7 "$APP" --window-script "$W/copy.json" "$W/attention.pdf" > "$W/app2.log" 2>&1
grep 'copied' "$W/app2.log" | grep -q 'permission to reproduce the tables' && ok "Copy as Markdown: $(grep -o 'copied [0-9]* chars' "$W/app2.log")" || fail "Copy as Markdown: $(grep -E 'copied|rune-script-error' "$W/app2.log" | head -2 | cut -c1-160)"
$HERE/stop.sh
cp "$W"/app*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
