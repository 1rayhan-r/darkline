#!/bin/bash
# Never losing work, in real Wayland windows in a nested GNOME Shell (start.sh): edits journaled
# and the app killed (SIGKILL) mid-edit, the restore prompt on the next launch, Restore putting the
# edits back unsaved, Save, the "Saved" receipt; a file changed on disk since; and the app killed
# mid-save, over and over, never leaving a torn file (qpdf --check). Input comes from the app's
# own replay (--window-script), as in document.sh. Screenshots go to out/recovery/.
#   scripts/linux-nested/recovery.sh [SCALE] [KILLS]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
KILLS=${2:-30}
APP=${APP:-target/release/reader-desktop}
ID=$(sed -n 's/^pub const BUNDLE_ID: &str = "\(.*\)";/\1/p' apps/desktop/src/brand.rs)
OUT=out/recovery; mkdir -p "$OUT"
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
CORPUS=${CORPUS:-corpus}
$HERE/start.sh "$SCALE" >/dev/null || exit 1
. "$ROOT/env" || exit 1
if [ "${READER_NESTED:-}" != 1 ] || [ "$WAYLAND_DISPLAY" != nested-0 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
W=$(mktemp -d)
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; }
shot() { python3 -I $HERE/shot.py "$OUT/$1.png" >/dev/null; }
D="$W/dirs"; J="$D/data/$ID/recovery"; L="$D/logs/$ID/app.log"
# Rotate Right is Ctrl+Right on Linux (shortcuts.rs); keys here go through the app's own replay.
rot() { echo "{\"t\":$1,\"type\":\"key\",\"name\":\"Right\",\"cmd\":true}"; }
key() { echo "{\"t\":$1,\"type\":\"key\",\"name\":\"$2\",\"cmd\":true}"; }
cp "$CORPUS/attention.pdf" "$W/doc.pdf"
before=$(sha256sum < "$W/doc.pdf")

# 1. Two edits, journaled a second later; then the app is killed.
echo "{\"events\":[$(rot 1.5),$(rot 2.0),{\"t\":30,\"type\":\"move\",\"x\":500,\"y\":400}]}" > "$W/edit.json"
env RUNE_DIRS_ROOT="$D" "$APP" --window-script "$W/edit.json" "$W/doc.pdf" > "$W/run1.log" 2>&1 & pid=$!
sleep 4.5
kill -9 $pid; wait $pid 2>/dev/null
[ "$(sha256sum < "$W/doc.pdf")" = "$before" ] && ok "killed mid-edit: the file is untouched" || fail "the file changed without a save"
ls "$J"/*.journal > /dev/null 2>&1 && ok "the unsaved edits are journaled ($(ls "$J"))" || fail "no journal in $J"

# 2. The next launch asks.
env RUNE_DIRS_ROOT="$D" "$APP" "$W/doc.pdf" > "$W/run2.log" 2>&1 & pid=$!
sleep 4
shot prompt
kill $pid; wait $pid 2>/dev/null
grep -q 'unsaved changes found for .*doc.pdf: 2 edit(s), Same' "$L" && ok "the restore prompt offers the 2 edits ($OUT/prompt.png)" || fail "no prompt: $(grep -c 'unsaved changes' "$L")"

# 3. Restore, then Save: the edits come back unsaved, the save writes them, the journal goes.
echo "{\"events\":[{\"t\":3.0,\"type\":\"tap\",\"key\":\"restore-0\"},$(key 5.5 s),{\"t\":30,\"type\":\"move\",\"x\":500,\"y\":400}]}" > "$W/restore.json"
env RUNE_DIRS_ROOT="$D" "$APP" --window-script "$W/restore.json" "$W/doc.pdf" > "$W/run3.log" 2>&1 & pid=$!
sleep 4.8
shot restored
[ "$(sha256sum < "$W/doc.pdf")" = "$before" ] && ok "restored, unsaved: the file is still untouched" || fail "restoring wrote the file"
sleep 2.5
shot saved
kill $pid; wait $pid 2>/dev/null
grep -q 'restored 2 of 2 unsaved change(s)' "$L" && ok "Restore replayed the 2 edits ($OUT/restored.png)" || fail "restore: $(grep 'restored' "$L")"
[ "$(sha256sum < "$W/doc.pdf")" != "$before" ] && qpdf --check "$W/doc.pdf" > /dev/null && ok "saved: the file has the edits and checks ($OUT/saved.png shows the receipt)" || fail "save after restore"
[ -z "$(ls "$J" 2>/dev/null | grep journal)" ] && ok "saving deleted the journal" || fail "journals left: $(ls "$J")"

# 4. A file changed on disk since: said so, not applied.
echo "{\"events\":[$(rot 1.5),{\"t\":30,\"type\":\"move\",\"x\":500,\"y\":400}]}" > "$W/edit1.json"
env RUNE_DIRS_ROOT="$D" "$APP" --window-script "$W/edit1.json" "$W/doc.pdf" > "$W/run4.log" 2>&1 & pid=$!
sleep 4; kill -9 $pid; wait $pid 2>/dev/null
qpdf --linearize "$W/doc.pdf" "$W/lin.pdf" && mv "$W/lin.pdf" "$W/doc.pdf"
env RUNE_DIRS_ROOT="$D" "$APP" "$W/doc.pdf" > "$W/run5.log" 2>&1 & pid=$!
sleep 4
shot changed
kill $pid; wait $pid 2>/dev/null
grep -q 'unsaved changes found for .*doc.pdf: 1 edit(s), Changed' "$L" && ok "a file changed since is said so, with Restore Anyway ($OUT/changed.png)" || fail "changed file not noticed"
rm -f "$J"/*.journal

# 5. Killed mid-save, again and again: the file is always the old one or the new one.
cp "$CORPUS/progit.pdf" "$W/big.pdf"
bad=0; states=""
for i in $(seq 1 "$KILLS"); do
  old=$(sha256sum < "$W/big.pdf")
  echo "{\"events\":[$(rot 1.2),$(key 1.4 s),{\"t\":30,\"type\":\"move\",\"x\":500,\"y\":400}]}" > "$W/save.json"
  env RUNE_DIRS_ROOT="$W/dirs-save" "$APP" --window-script "$W/save.json" "$W/big.pdf" > "$W/save.log" 2>&1 & pid=$!
  sleep "$(python3 -c "import random; print(round(random.uniform(1.35, 1.8), 3))")"
  kill -9 $pid; wait $pid 2>/dev/null
  if ! qpdf --check "$W/big.pdf" > "$W/q.txt" 2>&1; then bad=$((bad + 1)); echo "torn after kill $i: $(tail -2 "$W/q.txt")"; cp "$W/big.pdf" "$OUT/torn-$i.pdf"; fi
  [ "$(sha256sum < "$W/big.pdf")" = "$old" ] && states="$states old" || states="$states new"
done
temps=$(ls -a "$W" | grep -c '\.tmp$')
[ $bad = 0 ] && ok "killed mid-save $KILLS times: every time a whole file (old:$(echo $states | tr ' ' '\n' | grep -c old) new:$(echo $states | tr ' ' '\n' | grep -c new)), $temps temporary file(s) left" || fail "$bad torn files of $KILLS"
# 6. A partial restore, with the sidebar closed: five rotations journaled (two on page 1, three
# on page 15), the file cut to 9 pages, Restore Anyway. A dialog says 2 of 5 came back and that
# page 15 no longer exists, in English and in German; the engine's words go to the log only.
D6="$W/dirs6"; L6="$D6/logs/$ID/app.log"
cp "$CORPUS/attention.pdf" "$W/cut.pdf"
echo "{\"events\":[$(rot 1.5),$(rot 1.8),{\"t\":2.2,\"type\":\"key\",\"name\":\"End\"},$(rot 2.8),$(rot 3.1),$(rot 3.4),{\"t\":30,\"type\":\"move\",\"x\":500,\"y\":400}]}" > "$W/five.json"
env RUNE_DIRS_ROOT="$D6" "$APP" --window-script "$W/five.json" "$W/cut.pdf" > "$W/run6.log" 2>&1 & pid=$!
sleep 5.5; kill -9 $pid; wait $pid 2>/dev/null
qpdf "$W/cut.pdf" --pages "$W/cut.pdf" 1-9 -- "$W/nine.pdf" && mv "$W/nine.pdf" "$W/cut.pdf"
cp -a "$D6" "$W/dirs6-saved"; cp "$W/cut.pdf" "$W/cut-saved.pdf"
echo '{"events":[{"t":3.0,"type":"tap","key":"restore-0"},{"t":30,"type":"move","x":500,"y":400}]}' > "$W/anyway.json"
for lang in en de; do
  rm -rf "$D6"; cp -a "$W/dirs6-saved" "$D6"; cp "$W/cut-saved.pdf" "$W/cut.pdf"
  env RUNE_DIRS_ROOT="$D6" READER_LANGUAGE=$lang "$APP" --window-script "$W/anyway.json" "$W/cut.pdf" > "$W/run6-$lang.log" 2>&1 & pid=$!
  sleep 5.5
  shot "partial-$lang"
  kill $pid; wait $pid 2>/dev/null
  grep -q 'restored 2 of 5 unsaved change(s)' "$L6" && grep -q "change 3 of 5 doesn't apply: page_out_of_range" "$L6" && ok "partial restore ($lang): 2 of 5, the engine's reason in the log only ($OUT/partial-$lang.png)" || fail "partial restore ($lang): $(grep -i 'restor' "$L6" | tail -2)"
done

$HERE/stop.sh
cp "$W"/run*.log "$L" "$OUT"/ 2>/dev/null; rm -rf "$W"
