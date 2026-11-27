#!/bin/bash
# Outline editing in a real Wayland window in a nested GNOME Shell (start.sh): a bookmark dragged
# to a new place through the compositor (as a person's pointer would), one renamed in place (a
# double-click, then typing), one added for the view with the shortcut and named, the file saved
# and its outline read back. Keys the compositor sends don't reach Rune's window here, so the
# typing and shortcuts come from the app's replay (--window-script), in a second run. Screenshots
# go to out/outline/; each check prints ok or FAIL.
#   scripts/linux-nested/outline.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/outline; mkdir -p "$OUT"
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
cp corpus/attention.pdf "$W/doc.pdf"
export READER_GPU=${READER_GPU:-0}

# 1. Through the compositor, as a person's pointer: the sidebar and its Outline tab, then "Introduction" (the first
# row, 138 points down) dragged past the middle of the row below it. (A run with a replay script
# takes no real input, so this one has none.)
env RUNE_DIRS_ROOT="$W/dirs1" READER_TRACE=1 "$APP" "$W/doc.pdf" > "$W/drag.log" 2>&1 & pid=$!
sleep 4
click() { python3 -I $HERE/pointer.py "$SCALE" "$(px "$1")" "$(px "$2" 32)" "$(px "$1")" "$(px "$2" 32)" >/dev/null; }
click 20 72    # the sidebar (the toolbar's button)
sleep 1
click 190 71   # its Outline tab
sleep 1
shot before
python3 -I $HERE/pointer.py "$SCALE" "$(px 100)" "$(px 138 32)" "$(px 100)" "$(px 174 32)" >/dev/null
sleep 1
shot dragged
kill $pid 2>/dev/null; wait $pid 2>/dev/null
grep -q 'outline set: 22 entries, \["Background", "Introduction", "Model Architecture"' "$W/drag.log" && ok "a bookmark dragged below the next ($OUT/before.png, $OUT/dragged.png)" || fail "drag to reorder: $(grep 'outline set' "$W/drag.log" | head -1)"

# 2. In place, from the app's replay: the first row renamed (a double-click, typing, Return), a
# bookmark for the view added (Ctrl+D) and named as it's made, the file saved (Ctrl+S).
cat > "$W/script.json" <<'EOF'
{"events":[
 {"t":1.0,"type":"key","name":"3","cmd":true,"alt":true},
 {"t":3.0,"type":"double-click","key":"o0"},
 {"t":4.0,"type":"type","text":"Related work"},
 {"t":5.0,"type":"key","name":"Enter"},
 {"t":6.0,"type":"key","name":"d","cmd":true},
 {"t":7.0,"type":"type","text":"My mark"},
 {"t":8.0,"type":"key","name":"Enter"},
 {"t":9.0,"type":"key","name":"s","cmd":true},
 {"t":11.0,"type":"move","x":600,"y":400}]}
EOF
env RUNE_DIRS_ROOT="$W/dirs2" READER_TRACE=1 timeout 13 "$APP" --window-script "$W/script.json" "$W/doc.pdf" > "$W/app.log" 2>&1 & pid=$!
t0=$(date +%s.%N)
# at T: sleep until T seconds after the app started (its script's clock).
at() { sleep "$(python3 -c "print(max(0, $1 - ($(date +%s.%N) - $t0)))")"; }
at 4.6
shot renaming
at 5.6
shot renamed
grep -q 'outline set: 22 entries, \["Related work", "Background"' "$W/app.log" && ok "renamed in place ($OUT/renaming.png, $OUT/renamed.png)" || fail "rename: $(grep 'outline set' "$W/app.log" | head -1)"
at 7.6
shot adding
at 8.6
shot added
wait $pid
# The view is at "Related work" (the rename's double-click went there): the bookmark goes first,
# titled with the heading in view until it's named.
grep -q 'outline set: 23 entries, \["My mark", "Related work", "Background"' "$W/app.log" && ok "a bookmark added for the view and named ($OUT/adding.png, $OUT/added.png)" || fail "add: $(grep 'outline set' "$W/app.log" | tail -2)"
got=$("$CLI" outline get "$W/doc.pdf" | python3 -c "import json,sys; d=json.load(sys.stdin); print(d['count'], [e['title'] for e in d['entries'][:3]])")
size=$(stat -c %s corpus/attention.pdf)
cmp -s -n "$size" corpus/attention.pdf "$W/doc.pdf" && inc=appended || inc=rewritten
[ "$got" = "23 ['My mark', 'Related work', 'Background']" ] && qpdf --check "$W/doc.pdf" >/dev/null 2>&1 && ok "saved ($inc): the file's outline reads back, qpdf --check passes" || fail "saved file: $got, $inc, qpdf: $(qpdf --check "$W/doc.pdf" 2>&1 | tail -1)"
# 3. A file without an outline: its Outline tab offers to make one; Generate shows the outline
# made from the headings for review, Use puts it in, and the file is saved.
echo '[]' > "$W/none.json"
"$CLI" outline set corpus/attention.pdf --from "$W/none.json" -o "$W/bare.pdf" >/dev/null
cat > "$W/gen.json" <<'EOF'
{"events":[
 {"t":1.0,"type":"key","name":"3","cmd":true,"alt":true},
 {"t":2.5,"type":"tap","key":"outline-generate"},
 {"t":5.0,"type":"tap","key":"outline-use"},
 {"t":6.5,"type":"key","name":"s","cmd":true},
 {"t":8.0,"type":"move","x":600,"y":400}]}
EOF
env RUNE_DIRS_ROOT="$W/dirs3" READER_TRACE=1 timeout 10 "$APP" --window-script "$W/gen.json" "$W/bare.pdf" > "$W/gen.log" 2>&1 & pid=$!
t0=$(date +%s.%N)
at 2.2
shot empty
at 4.5
shot generated
wait $pid
n=$("$CLI" outline get "$W/bare.pdf" | python3 -c "import json,sys; d=json.load(sys.stdin); print(d['count'], d['entries'][0]['title'])")
grep -q 'outline set: 25 entries, \["1 Introduction"' "$W/gen.log" && [ "$n" = "25 1 Introduction" ] && ok "an outline generated, reviewed and used, then saved ($OUT/empty.png, $OUT/generated.png)" || fail "generate: $n, $(grep -E 'outline set|rune-script-error' "$W/gen.log" | head -2)"
$HERE/stop.sh
cp "$W"/*.log "$OUT"/ 2>/dev/null; rm -rf "$W"
