#!/bin/sh
# Printing on macOS without paper. Each FILE is printed through the app's own print path (⌘P in
# its real window, the NSPrintOperation the panel would run, without the panel: READER_PRINT_TO)
# to a temporary IPP Everywhere printer (ippeveprinter, through CUPS), and the PDF the printer
# received (the file itself when it prints as it is, else our job) is compared with our own
# render of the same pages (`print`), page by page at 144 dpi.
#   scripts/print-check-macos.sh [-r FIRST-LAST] [-P PAPER] FILE...
# -r prints those pages (the panel's Pages field). -P sets the panel's Paper Size by PrintCore's
# name (na-letter, the default; iso-a4): without it the job takes macOS's default paper size, not
# the queue's. Needs the user in _lpadmin (no root). The
# queue and the printer are removed afterwards; input goes only to the app's own window.
set -eu
cd "$(dirname "$0")/.."
RANGE="" PAPER=na-letter
while getopts r:P: opt; do
  case $opt in
    r) RANGE=$OPTARG ;;
    P) PAPER=$OPTARG ;;
    *) sed -n '2,11p' "$0"; exit 2 ;;
  esac
done
shift $((OPTIND - 1))
[ $# -ge 1 ] || { sed -n '2,11p' "$0"; exit 2; }
APP=target/release/reader-desktop CLI=target/release/$(sed -n 's/^name = "\(.*\)"/\1/p' apps/cli/Cargo.toml | tail -1)
[ -x "$APP" ] && [ -x "$CLI" ] || { echo "build first: cargo build --release -p reader-desktop -p reader-cli" >&2; exit 1; }
OUT=out/print-check
mkdir -p "$OUT"
WORK=$(mktemp -d)
QUEUE=ReaderPrintCheck PORT=8632
ippeveprinter -p $PORT -k -d "$WORK/spool" -f application/pdf,image/pwg-raster,image/urf -r off -2 "$QUEUE" >"$WORK/ippeve.log" 2>&1 &
IPPEVE=$!
cleanup() {
  lpadmin -x "$QUEUE" 2>/dev/null || true
  kill $IPPEVE 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT
mkdir -p "$WORK/spool"
sleep 1
lpadmin -p "$QUEUE" -E -v ipp://localhost:$PORT/ipp/print -m everywhere
printf '[{"t": 1.5, "type": "key", "name": "p", "cmd": true}]\n' >"$WORK/cmdp.json"
P=READER  # brand::ENV_PREFIX
printf '%-28s %6s %10s %10s %s\n' file pages job printer "differs (share of pixels, worst page)"
for f in "$@"; do
  name=$(basename "$f" .pdf)
  rm -f "$WORK"/spool/*
  log="$WORK/$name.log"
  env RUNE_DIRS_ROOT="$WORK/state" ${P}_TRACE=1 ${P}_PRINT_TO=printer:$QUEUE ${P}_PRINT_OPTIONS=paper=$PAPER ${RANGE:+${P}_PRINT_RANGE=$RANGE} \
    "$APP" --window-script "$WORK/cmdp.json" "$f" >"$log" 2>&1 &
  pid=$!
  n=0
  # Until the job is handed off (or failed) and the operation is over.
  until { grep -q 'print handed off\|printing: ' "$log" && grep -q 'print operation done' "$log"; } || [ $n -ge 600 ]; do sleep 0.2; n=$((n + 1)); done
  kill $pid 2>/dev/null || true
  wait $pid 2>/dev/null || true
  n=0
  until [ -z "$(lpstat -o "$QUEUE" 2>/dev/null)" ] && ls "$WORK"/spool/*.pdf >/dev/null 2>&1 || [ $n -ge 300 ]; do sleep 0.2; n=$((n + 1)); done
  got=$(ls "$WORK"/spool/*.pdf 2>/dev/null | head -1)
  if [ -z "$got" ]; then
    echo "$name: the printer received nothing ($(grep '^print:' "$log" || echo 'see the log'))"
    cp "$log" "$OUT/$name.log"
    continue
  fi
  cp "$got" "$OUT/$name-received.pdf"
  # Our own job laid out as the app's was: on its paper and margins when it laid pages out on
  # them (pages larger than the paper), else at the pages' own size.
  laid=$(grep -m1 'print laid out on' "$log" || true)
  sheet=""
  [ -n "$laid" ] && sheet="--paper $(echo "$laid" | sed 's/.* on \([0-9.]*x[0-9.]*\) pt.*/\1/') --margins $(echo "$laid" | sed 's/.*margins \[\([^]]*\)\].*/\1/' | tr -d ' ')"
  "$CLI" print "$f" ${RANGE:+-p $RANGE} $sheet -o "$OUT/$name-ours.pdf" -q >/dev/null
  diff=$("$CLI" diff "$OUT/$name-ours.pdf" "$OUT/$name-received.pdf" --dpi 144 --threshold 48 --schema 1 --json -q 2>/dev/null \
    | python3 -c 'import json,sys; d=json.load(sys.stdin); assert d["schema"] == "reader.diff/1", d["schema"]; p=d["pages"]; w=max(p, key=lambda x: x["changed_ratio"]); print(len(p), "%.4f" % w["changed_ratio"], "page", w["page_a"], "size differs" if any(x.get("size_differs") for x in p) else "")' || echo "? diff failed")
  printf '%-28s %6s %10s %10s %s\n' "$name" "${diff%% *}" "$(stat -f %z "$OUT/$name-ours.pdf")" "$(stat -f %z "$got")" "${diff#* }"
done
