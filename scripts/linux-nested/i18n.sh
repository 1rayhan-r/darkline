#!/bin/bash
# The interface in other languages in real Wayland windows, in a nested GNOME Shell (start.sh):
# the main window with the tools row, Settings, the Stamp dialog, the ≡ menu and the page's
# context menu, each its own launch in the language (READER_LANGUAGE) driven by a window script.
# Screenshots go to out/i18n/<lang>-<scene>.png.
#   scripts/linux-nested/i18n.sh [SCALE] [LANG...]      (default: 1.5 de ja ar hi)
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
shift || true
LANGS=${*:-de ja ar hi}
APP=${APP:-target/release/reader-desktop}
DOC=${DOC:-corpus/attention.pdf}
OUT=out/i18n; mkdir -p "$OUT"
ROOT=${NESTED_ROOT:-/tmp/reader-nested-i18n}
export NESTED_ROOT=$ROOT
$HERE/start.sh "$SCALE" >/dev/null || exit 1
. "$ROOT/env" || exit 1
# Everything below must reach the nested shell, not the desktop you're logged into.
if [ "${READER_NESTED:-}" != 1 ] || [ "$WAYLAND_DISPLAY" != nested-0 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
W=$(mktemp -d)
shot() { python3 -I $HERE/shot.py "$OUT/$1.png" >/dev/null && echo "$OUT/$1.png"; }
# The window script's clock starts with the window's first GPU frame, seconds after it shows.
cat > "$W/main.json" <<'EOF'
[{"t": 1.0, "type": "key", "name": "t", "cmd": true, "alt": true}]
EOF
cat > "$W/settings.json" <<'EOF'
[{"t": 1.0, "type": "key", "name": ",", "cmd": true}]
EOF
cat > "$W/dialog.json" <<'EOF'
[{"t": 1.0, "type": "key", "name": "t", "cmd": true, "alt": true},
 {"t": 2.0, "type": "click", "key": "tool-stamp"}]
EOF
cat > "$W/menu.json" <<'EOF'
[{"t": 1.0, "type": "click", "key": "app-menu"}]
EOF
cat > "$W/context.json" <<'EOF'
[{"t": 1.0, "type": "click", "button": "secondary", "x": 600, "y": 420}]
EOF
for lang in $LANGS; do
  for scene in main settings dialog menu context; do
    env RUNE_DIRS_ROOT="$W/dirs-$lang-$scene" READER_LANGUAGE="$lang" "$APP" --window-script "$W/$scene.json" "$DOC" > "$W/$lang-$scene.log" 2>&1 & pid=$!
    sleep ${WAIT:-9}
    shot "$lang-$scene"
    kill $pid 2>/dev/null; wait $pid 2>/dev/null
  done
done
$HERE/stop.sh
rm -rf "$W"
