#!/bin/bash
# The outline sidebar's folding and filter in a real Wayland window in a nested GNOME Shell
# (start.sh), on pdf_reference: a disclosure arrow clicked through the compositor (as a person's
# pointer would) folds and unfolds an entry; then, from the app's replay (keys the compositor
# sends don't reach Rune's window here), Option-click unfolds everything below an entry, Left and
# Right fold and unfold the picked one, Cmd-F opens the filter, typing narrows the list, Return
# goes to the first match, Esc clears it. Screenshots go to out/outline-view/; each check prints
# ok or FAIL. FRAMES=1 keeps each run's frame timings (READER_FRAMES) there too.
#   scripts/linux-nested/outline-view.sh [SCALE]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
APP=${APP:-target/release/reader-desktop}
OUT=out/outline-view; mkdir -p "$OUT"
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
click() { python3 -I $HERE/pointer.py "$SCALE" "$(px "$1")" "$(px "$2" 32)" "$(px "$1")" "$(px "$2" 32)" >/dev/null; }
export READER_GPU=${READER_GPU:-0}
DOC=corpus/pdf_reference_1-7.pdf
# Rows are 28 points apart from 138 points down; "1 Introduction" is the fifth, its arrow 24 in.
ROW4=$((138 + 4 * 28))

# 1. Through the compositor: the sidebar, its Outline tab, then the arrow of "1 Introduction"
# twice (unfolded, folded again).
env RUNE_DIRS_ROOT="$W/dirs1" READER_TRACE=1 "$APP" "$DOC" > "$W/arrows.log" 2>&1 & pid=$!
sleep 4
click 20 72
sleep 1
click 190 71
sleep 1
shot folded
click 24 $ROW4
sleep 1
shot unfolded
click 24 $ROW4
sleep 1
kill $pid 2>/dev/null; wait $pid 2>/dev/null
n=$(sed -n 's/.*outline fold: \([0-9]*\) rows listed.*/\1/p' "$W/arrows.log" | tr '\n' ' ')
set -- $n
[ $# = 2 ] && [ "$1" -gt "$2" ] && ok "an arrow unfolds an entry and folds it again: $2 -> $1 -> $2 rows ($OUT/folded.png, $OUT/unfolded.png)" || fail "arrows: $n"

# 2. From the replay: Option-click on the arrow, Left and Right on the picked entry, Cmd-F, typing,
# Return, Esc.
cat > "$W/script.json" <<EOF
{"events":[
 {"t":1.0,"type":"key","name":"3","cmd":true,"alt":true},
 {"t":2.0,"hold":"alt"},
 {"t":2.2,"type":"click","x":24,"y":$ROW4},
 {"t":2.5,"hold":""},
 {"t":3.5,"type":"click","x":120,"y":$ROW4},
 {"t":4.0,"type":"key","name":"ArrowLeft"},
 {"t":4.6,"type":"key","name":"ArrowRight"},
 {"t":5.5,"type":"key","name":"f","cmd":true},
 {"t":6.0,"type":"type","text":"strea","every":0.08},
 {"t":7.5,"type":"key","name":"Enter"},
 {"t":8.5,"type":"key","name":"Escape"},
 {"t":10.0,"type":"move","x":600,"y":400}]}
EOF
env RUNE_DIRS_ROOT="$W/dirs2" READER_TRACE=1 READER_FRAMES="$W/frames.jsonl" timeout 12 "$APP" --window-script "$W/script.json" "$DOC" > "$W/keys.log" 2>&1 & pid=$!
t0=$(date +%s.%N)
at() { sleep "$(python3 -c "print(max(0, $1 - ($(date +%s.%N) - $t0)))")"; }
at 3.2
shot option-click
at 7.2
shot filtered
at 8.2
shot jumped
at 9.2
shot cleared
wait $pid
grep -q 'script-error' "$W/keys.log" && fail "replay: $(grep script-error "$W/keys.log" | head -1)"
all=$(sed -n 's/.*outline fold all below: \([0-9]*\) rows.*/\1/p' "$W/keys.log" | head -1)
lr=$(grep -oE 'outline (fold|unfold): [0-9]+ rows' "$W/keys.log" | tr '\n' ',')
[ -n "$all" ] && ok "Option-click unfolds everything below an entry: $all rows ($OUT/option-click.png)" || fail "Option-click"
case "$lr" in "outline fold: "*",outline unfold: "*",") ok "Left folds and Right unfolds the picked entry: $lr" ;; *) fail "Left and Right: $lr" ;; esac
f=$(grep -o 'outline filter "strea": [0-9]* rows in [0-9.]* ms' "$W/keys.log")
worst=$(sed -n 's/.*outline filter ".*": [0-9]* rows in \([0-9.]*\) ms/\1/p' "$W/keys.log" | sort -n | tail -1)
[ -n "$f" ] && ok "Cmd-F filters as it's typed: $f; slowest keystroke $worst ms ($OUT/filtered.png)" || fail "filter: $(grep 'outline filter' "$W/keys.log" | tail -1)"
# The first match is "3.2.7 Stream Objects" on page 60: the session the app saved has the tab there.
page=$(python3 -c "import json,glob; print([t['page'] + 1 for f in glob.glob('$W/dirs2/**/session.json', recursive=True) for t in json.load(open(f))['tabs']][0])" 2>/dev/null)
[ "$page" = 60 ] && ok "Return goes to the first match, page 60 ($OUT/jumped.png)" || fail "Return: page $page"
before=$(sed -n 's/.*outline unfold: \([0-9]*\) rows.*/\1/p' "$W/keys.log" | tail -1)
grep -q "outline filter cleared: $before rows" "$W/keys.log" && ok "Esc clears the filter, back to the folding ($OUT/cleared.png)" || fail "Esc: $(grep 'filter cleared' "$W/keys.log")"
cp "$W"/*.log "$OUT"/ 2>/dev/null
[ -n "${FRAMES:-}" ] && cp "$W/frames.jsonl" "$OUT/" 2>/dev/null
$HERE/stop.sh
rm -rf "$W"
