#!/bin/sh
# Saving onto a full disk (docs/decisions.md, "Never losing work"), macOS: a 20 MB disk image
# (hdiutil, no root) holding a PDF, the rest filled. The CLI's in-place edits (an incremental
# update and a rewrite) and the app's Save must fail with a clear error and leave the file as it
# was, with no temporary file left; the app's edits stay journaled (its data folder is elsewhere),
# and a journal that can't be written either is logged, not fatal. Then, with room again, the
# save goes through. Screenshots go to out/diskfull/.
#   scripts/diskfull.sh
set -u
cd "$(dirname "$0")/.."
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
APP=${APP:-target/release/reader-desktop}
ID=$(sed -n 's/^pub const BUNDLE_ID: &str = "\(.*\)";/\1/p' apps/desktop/src/brand.rs)
OUT=out/diskfull; mkdir -p "$OUT"
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; }
W=$(mktemp -d)
hdiutil create -size 20m -fs HFS+ -volname readerfull "$W/full.dmg" > /dev/null || exit 1
MNT=$(hdiutil attach -nobrowse -noverify "$W/full.dmg" | awk -F'\t' '/readerfull/ {print $NF}')
[ -d "$MNT" ] || { echo "no volume"; exit 1; }
trap 'hdiutil detach -force "$MNT" > /dev/null 2>&1; rm -rf "$W"' EXIT
cp corpus/attention.pdf "$MNT/doc.pdf"
before=$(shasum -a 256 < "$MNT/doc.pdf")
dd if=/dev/zero of="$MNT/fill" bs=65536 2> /dev/null
echo "free on the volume: $(df -k "$MNT" | awk 'NR == 2 {print $4}') KiB"
unchanged() { [ "$(shasum -a 256 < "$MNT/doc.pdf")" = "$before" ] && [ -z "$(ls -a "$MNT" | grep '\.tmp$')" ]; }

# The CLI: an update, then a rewrite.
out=$("$CLI" rotate -d 90 -p 1 --in-place "$MNT/doc.pdf" 2>&1); code=$?
[ $code -ne 0 ] && unchanged && ok "CLI incremental onto a full disk: refused ($code: $(echo "$out" | head -1)), the file as it was" || fail "CLI incremental: $code $out"
out=$("$CLI" rotate -d 90 -p 1 --rewrite --in-place "$MNT/doc.pdf" 2>&1); code=$?
[ $code -ne 0 ] && unchanged && ok "CLI rewrite onto a full disk: refused ($code: $(echo "$out" | head -1)), the file as it was" || fail "CLI rewrite: $code $out"

# The app: rotate, then Save. The error shows, the file stays, the edit stays journaled.
D="$W/dirs"
echo '{"events":[{"t":1.5,"type":"key","name":"r","cmd":true},{"t":3.0,"type":"key","name":"s","cmd":true},{"t":30,"type":"move","x":500,"y":400}]}' > "$W/save.json"
scripts/mac-window-snap.sh -w 5 -s "$D" "$OUT/save-refused.png" "$APP" --window-script "$W/save.json" "$MNT/doc.pdf" > /dev/null
L="$D/logs/$ID/app.log"
grep -q "can't save .*doc.pdf" "$L" && ok "the app says the save failed: $(grep -o "can't save .*" "$L" | head -1 | cut -c1-120) ($OUT/save-refused.png)" || fail "no save error in the log"
unchanged && ok "the app's failed save left the file as it was" || fail "the file changed"
ls "$D/data/$ID/recovery/"*.journal > /dev/null 2>&1 && ok "the unsaved edit stays journaled" || fail "no journal"

# Its journal on the full disk too: logged, the app goes on.
echo '{"events":[{"t":1.5,"type":"key","name":"r","cmd":true},{"t":30,"type":"move","x":500,"y":400}]}' > "$W/edit.json"
scripts/mac-window-snap.sh -w 4 -s "$MNT/dirs" "$OUT/journal-refused.png" "$APP" --window-script "$W/edit.json" "$MNT/doc.pdf" > /dev/null 2>&1
grep -q "can't keep the unsaved changes" "$MNT/dirs/logs/$ID/app.log" 2> /dev/null && ok "a journal that can't be written is logged" || echo "note  the journal folder's log couldn't be written either (the disk is full)"

# Room again: the save goes through.
rm -f "$MNT/fill"
out=$("$CLI" rotate -d 90 -p 1 --in-place "$MNT/doc.pdf" 2>&1); code=$?
[ $code -eq 0 ] && [ "$(shasum -a 256 < "$MNT/doc.pdf")" != "$before" ] && qpdf --check "$MNT/doc.pdf" > /dev/null && ok "with room again the save goes through and checks" || fail "save after freeing: $code $out"
