#!/bin/bash
# Settings' Language picked in a real window (nested GNOME, start.sh): English, then Deutsch from
# its menu; captures out/i18n/live-menu.png and live-after.png show the window in German, no restart.
#   scripts/linux-nested/i18n-live.sh
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
export NESTED_ROOT=/tmp/reader-nested-i18n
$HERE/start.sh 1.5 >/dev/null || exit 1
. "$NESTED_ROOT/env" || exit 1
[ "${READER_NESTED:-}" = 1 ] && [ "$WAYLAND_DISPLAY" = nested-0 ] || { echo "not nested"; exit 1; }
mkdir -p out/i18n
W=$(mktemp -d)
cat > "$W/live.json" <<'EOF'
[{"t": 1.0, "type": "key", "name": ",", "cmd": true},
 {"t": 2.0, "type": "click", "key": "language"},
 {"t": 3.0, "type": "click", "key": "popup-item-de"},
 {"t": 4.0, "type": "click", "key": "app-menu"}]
EOF
env RUNE_DIRS_ROOT="$W/dirs" READER_LANGUAGE= READER_TRACE=1 LANG=en_US.UTF-8 target/release/reader-desktop --window-script "$W/live.json" corpus/attention.pdf > "$W/app.log" 2>&1 & pid=$!
sleep 13; python3 -I $HERE/shot.py out/i18n/live-menu.png >/dev/null && echo out/i18n/live-menu.png
sleep 2; python3 -I $HERE/shot.py out/i18n/live-after.png >/dev/null && echo out/i18n/live-after.png
kill $pid; wait $pid 2>/dev/null
grep -E 'interface language|no element' "$W/app.log" | head -5
$HERE/stop.sh; rm -rf "$W"
