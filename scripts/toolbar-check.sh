#!/bin/bash
# Pages must never draw over the toolbar: the app's own window recorded frame by frame
# (scripts/mac-window-record.swift, that window only) while a --window-script scrolls a copy of a
# PDF fast, then every frame's toolbar band checked against the frame before the first scroll
# (scripts/toolbar-check.py). GPU pages drawn past the page area's clip (7d52733) covered it white
# within a second of scrolling; headless snapshots can't show it. Exit 1 if any frame has page ink
# over the toolbar.
#   scripts/toolbar-check.sh APP [FILE.pdf] [ENV=VAL ...]   (default corpus/progit.pdf)
set -u
cd "$(dirname "$0")/.."
APP=$1; shift
PDF=corpus/progit.pdf
case "${1:-}" in *.pdf) PDF=$1; shift ;; esac
OUT=out/toolbar
mkdir -p target
[ -x target/mac-winid ] && [ target/mac-winid -nt scripts/mac-winid.swift ] || swiftc -O scripts/mac-winid.swift -o target/mac-winid
[ -x target/mac-window-record ] && [ target/mac-window-record -nt scripts/mac-window-record.swift ] || swiftc -O scripts/mac-window-record.swift -o target/mac-window-record
rm -rf "$OUT"; mkdir -p "$OUT"
S=$(mktemp -d); cp "$PDF" "$S/doc.pdf"
env RUNE_DIRS_ROOT="$S" READER_TRACE=1 "$@" "$APP" --window-script scripts/flicker/scroll.json "$S/doc.pdf" > "$OUT/app.log" 2>&1 &
pid=$!
id=""
for _ in $(seq 40); do id=$(target/mac-winid $pid 2>/dev/null | awk '$2 == 0 { print $1; exit }'); [ -n "$id" ] && break; sleep 0.05; done
[ -n "$id" ] || { echo "no window of pid $pid" >&2; kill $pid; exit 1; }
target/mac-window-record "$id" 6.5 "$OUT" > /dev/null
kill $pid 2>/dev/null; wait $pid 2>/dev/null
rm -rf "$S"
python3 -I scripts/toolbar-check.py "$OUT"
