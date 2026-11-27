#!/bin/bash
# Every frame of the app's own window recorded while a --window-script edits a copy of a PDF,
# then checked for frames where the page goes blank or blurred (scripts/flicker-check.py). For
# what headless runs can't show: they wait for every render. Input goes only into our window (the
# app replays the script); the capture is that window only (scripts/mac-window-record.swift).
#   scripts/flicker-check.sh APP SCRIPT.json SECONDS FILE.pdf [ENV=VAL ...]
# The scenarios are in scripts/flicker/ (an 1180x860 window: the app's default size). Frames that
# were flagged are kept in out/flicker/<script>/; exit 1 if any.
set -u
cd "$(dirname "$0")/.."
APP=$1 SC=$2 SECS=$3 PDF=$4; shift 4
OUT=out/flicker/$(basename "$SC" .json)
mkdir -p target
[ -x target/mac-winid ] && [ target/mac-winid -nt scripts/mac-winid.swift ] || swiftc -O scripts/mac-winid.swift -o target/mac-winid
[ -x target/mac-window-record ] && [ target/mac-window-record -nt scripts/mac-window-record.swift ] || swiftc -O scripts/mac-window-record.swift -o target/mac-window-record
rm -rf "$OUT"; mkdir -p "$OUT"
S=$(mktemp -d); cp "$PDF" "$S/doc.pdf"
env RUNE_DIRS_ROOT="$S" READER_TRACE=1 "$@" "$APP" --window-script "$SC" "$S/doc.pdf" > "$OUT/app.log" 2>&1 &
pid=$!
id=""
for _ in $(seq 40); do id=$(target/mac-winid $pid 2>/dev/null | awk '$2 == 0 { print $1; exit }'); [ -n "$id" ] && break; sleep 0.05; done
[ -n "$id" ] || { echo "no window of pid $pid" >&2; kill $pid; exit 1; }
target/mac-window-record "$id" "$SECS" "$OUT" > /dev/null
kill $pid 2>/dev/null; wait $pid 2>/dev/null
rm -rf "$S"
python3 -I scripts/flicker-check.py "$OUT"
