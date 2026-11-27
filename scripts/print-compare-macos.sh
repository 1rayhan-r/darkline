#!/bin/sh
# Printing on macOS against Preview's print path (PDFKit's printOperation, scripts/pdfkit-print.swift,
# in a process of its own; Preview itself is left alone). Per FILE: the time from ⌘P to the print
# sheet attached to the window (a fresh process each time, so the panel loads cold as on a first
# ⌘P; median of 3), and the bytes the printer receives through CUPS from each (a temporary
# ippeveprinter queue).
#   scripts/print-compare-macos.sh [-r FIRST-LAST] FILE...
set -eu
cd "$(dirname "$0")/.."
RANGE=""
while getopts r: opt; do case $opt in r) RANGE=$OPTARG ;; *) exit 2 ;; esac; done
shift $((OPTIND - 1))
APP=target/release/reader-desktop HELPER=target/pdfkit-print
if [ ! -x "$HELPER" ] || [ scripts/pdfkit-print.swift -nt "$HELPER" ]; then swiftc -O scripts/pdfkit-print.swift -o "$HELPER"; fi
WORK=$(mktemp -d)
QUEUE=ReaderPrintCompare PORT=8633
mkdir -p "$WORK/spool"
ippeveprinter -p $PORT -k -d "$WORK/spool" -f application/pdf,image/pwg-raster,image/urf -r off "$QUEUE" >"$WORK/ippeve.log" 2>&1 &
IPPEVE=$!
trap 'lpadmin -x "$QUEUE" 2>/dev/null || true; kill $IPPEVE 2>/dev/null || true; rm -rf "$WORK"' EXIT
sleep 1
lpadmin -p "$QUEUE" -E -v ipp://localhost:$PORT/ipp/print -m everywhere
printf '[{"t": 1.5, "type": "key", "name": "p", "cmd": true}]\n' >"$WORK/cmdp.json"
P=READER
median() { sort -n | awk '{a[NR]=$1} END {print a[int((NR+1)/2)]}'; }
ours_sheet() {
  env RUNE_DIRS_ROOT="$WORK/state" ${P}_TRACE=1 "$APP" --window-script "$WORK/cmdp.json" "$1" >"$WORK/log" 2>&1 &
  pid=$!
  n=0; until grep -q 'print sheet attached' "$WORK/log" || [ $n -ge 600 ]; do sleep 0.1; n=$((n + 1)); done
  kill $pid 2>/dev/null || true; wait $pid 2>/dev/null || true
  a=$(sed -n 's/trace: *\([0-9.]*\) ms print asked/\1/p' "$WORK/log" | head -1)
  b=$(sed -n 's/trace: *\([0-9.]*\) ms print sheet attached.*/\1/p' "$WORK/log" | head -1)
  python3 -c "print('%.0f' % ($b - $a))"
}
# The bytes the printer received once the queue is empty again.
received() {
  n=0; until [ -z "$(lpstat -o "$QUEUE" 2>/dev/null)" ] && ls "$WORK"/spool/* >/dev/null 2>&1 || [ $n -ge 3000 ]; do sleep 0.2; n=$((n + 1)); done
  stat -f %z "$(ls "$WORK"/spool/* | head -1)" 2>/dev/null || echo "-"
}
ours_spool() {
  rm -f "$WORK"/spool/*
  env RUNE_DIRS_ROOT="$WORK/state" ${P}_TRACE=1 ${P}_PRINT_TO=printer:$QUEUE ${RANGE:+${P}_PRINT_RANGE=$RANGE} "$APP" --window-script "$WORK/cmdp.json" "$1" >"$WORK/log" 2>&1 &
  pid=$!
  n=0; until grep -q 'print handed off\|printing: ' "$WORK/log" || [ $n -ge 3000 ]; do sleep 0.2; n=$((n + 1)); done
  kill $pid 2>/dev/null || true; wait $pid 2>/dev/null || true
  received
}
pdfkit_spool() {
  rm -f "$WORK"/spool/*
  "$HELPER" spool "$1" "$QUEUE" ${RANGE:+$RANGE} >/dev/null
  received
}
printf '%-26s %16s %16s %14s %14s\n' file "ours ⌘P→sheet" "PDFKit →sheet" "ours spool" "PDFKit spool"
for f in "$@"; do
  o=$(for _ in 1 2 3; do ours_sheet "$f"; done | median)
  k=$(for _ in 1 2 3; do "$HELPER" sheet "$f"; done | median)
  so=$(ours_spool "$f")
  sk=$(pdfkit_spool "$f")
  printf '%-26s %13s ms %13s ms %14s %14s\n' "$(basename "$f" .pdf)" "$o" "$k" "$so" "$sk"
done
