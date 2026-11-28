#!/bin/sh
# The app's export, headless (Rune's scripted runs): File ▸ Export ▸ Markdown… from
# the ≡ menu opens its sheet (snapshot), Export… asks where (the scripted save dialog), the file
# and its images are written; Text… the same; Edit ▸ Copy as Markdown copies the selection
# (READER_TRACE prints it). Off macOS (the ≡ menu is the app's own; macOS's menu bar is native).
#   scripts/export-check.sh            # builds the release app; snapshots in out/export/
set -u
cd "$(dirname "$0")/.."
[ -n "${APP:-}" ] || cargo build -q --release -p reader-desktop || exit 1
APP=${APP:-target/release/reader-desktop}
# Windows: Git Bash, or WSL running the .exe.
win() { case "$(uname)" in MINGW* | MSYS*) true ;; *) [[ $APP == *.exe ]] ;; esac; }
OUT=out/export; mkdir -p "$OUT"
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
cp corpus/attention.pdf "$W/attention.pdf"
fails=0
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; fails=$((fails + 1)); }
# ≡ ▸ File ▸ Export ▸ (the submenu's first item is Markdown…, the second Text…). Windows' ≡
# menu is native: the script picks the item by its id (its command's index, menu::popup).
menu() { # item
  if win; then printf '{"t":1.0,"type":"tap","key":"app-menu"},{"t":1.9,"type":"menu-pick","id":"%s"}' "${1#popup-item-}"
  else printf '{"t":1.0,"type":"tap","key":"app-menu"},{"t":1.3,"type":"tap","key":"popup-sub-0"},{"t":1.6,"type":"tap","key":"popup-sub-0-12"},{"t":1.9,"type":"tap","key":"%s"}' "$1"; fi
}
# The sheet, as drawn.
echo "{\"events\":[$(menu popup-item-12)]}" > "$W/sheet.json"
RUNE_DIRS_ROOT="$W/d1" timeout 30 "$APP" --script "$W/sheet.json" --snap "$OUT/sheet-markdown.png" --at 2.6 "$W/attention.pdf" > "$W/1.log" 2>&1
[ -s "$OUT/sheet-markdown.png" ] && ok "the Markdown sheet ($OUT/sheet-markdown.png)" || fail "the Markdown sheet: $(tail -2 "$W/1.log")"
# Markdown, with images beside it.
echo "{\"events\":[$(menu popup-item-12),{\"t\":2.4,\"type\":\"tap\",\"key\":\"export-ok\"},{\"t\":2.8,\"type\":\"file-dialog\",\"path\":\"$W/out/attention.md\"}]}" > "$W/md.json"
mkdir -p "$W/out"
RUNE_DIRS_ROOT="$W/d2" READER_TRACE=1 timeout 30 "$APP" --script "$W/md.json" --snap "$W/after.png" --at 6 "$W/attention.pdf" > "$W/2.log" 2>&1
if grep -q '^# Attention Is All You Need' "$W/out/attention.md" 2>/dev/null && [ -n "$(ls "$W/out/attention_images" 2>/dev/null)" ]; then
  ok "Markdown written: $(wc -l < "$W/out/attention.md") lines, $(ls "$W/out/attention_images" | wc -l) images ($(grep -o 'exported.*ms' "$W/2.log"))"
else
  fail "Markdown: $(grep -E 'exported|rune-script-error' "$W/2.log" | tail -2)"
fi
# Text, paragraphs.
echo "{\"events\":[$(menu popup-item-13),{\"t\":2.4,\"type\":\"tap\",\"key\":\"export-ok\"},{\"t\":2.8,\"type\":\"file-dialog\",\"path\":\"$W/out/attention.txt\"}]}" > "$W/txt.json"
RUNE_DIRS_ROOT="$W/d3" READER_TRACE=1 timeout 30 "$APP" --script "$W/txt.json" --snap "$OUT/after-text.png" --at 6 "$W/attention.pdf" > "$W/3.log" 2>&1
if grep -q '^1 Introduction$' "$W/out/attention.txt" 2>/dev/null && ! grep -q '^#' "$W/out/attention.txt"; then
  ok "Text written: $(wc -l < "$W/out/attention.txt") lines"
else
  fail "Text: $(grep -E 'exported|rune-script-error' "$W/3.log" | tail -2)"
fi
# Copy as Markdown: Select All, then the chord (Ctrl+Shift+C off macOS; "cmd" is the primary
# modifier). The trace shows the first 160 characters: a paragraph joined on one line (Copy
# keeps the page's line breaks).
echo '{"events":[{"t":1.0,"type":"key","name":"a","cmd":true},{"t":1.5,"type":"key","name":"c","cmd":true,"shift":true}]}' > "$W/copy.json"
RUNE_DIRS_ROOT="$W/d4" READER_TRACE=1 timeout 30 "$APP" --script "$W/copy.json" --snap "$W/copy.png" --at 4 "$W/attention.pdf" > "$W/4.log" 2>&1
if grep 'copied' "$W/4.log" | grep -q 'permission to reproduce the tables' && ! grep 'copied' "$W/4.log" | grep -q 'permission to\\n'; then
  ok "Copy as Markdown: $(grep -o 'copied [0-9]* chars' "$W/4.log")"
else
  fail "Copy as Markdown: $(grep -E 'copied|rune-script-error' "$W/4.log" | tail -2 | cut -c1-200)"
fi
cp "$W"/*.log "$OUT"/ 2>/dev/null
[ "$fails" = 0 ]
