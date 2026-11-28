#!/bin/bash
# Printing through the desktop portal in real Wayland windows in a nested GNOME Shell (start.sh):
# Ctrl+P in the app's window (its own --window-script), GNOME's print dialog parented to it, the
# test printer picked and Print pressed there, and the job through CUPS to a temporary IPP
# Everywhere printer (ippeveprinter). What the printer received is compared with our own render
# of the same job on the same paper (`print --paper`), and the job's attributes are checked: no
# page-ranges or scaling go along, since we apply those once. Two jobs: all pages, then pages 2-3
# typed into the dialog. Screenshots go to out/print/.
#   scripts/linux-nested/print.sh [SCALE] FILE
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
SCALE=${1:-1.5}
FILE=${2:-corpus/form_irs_fw4.pdf}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
OUT=out/print; mkdir -p "$OUT"
# Its own session root, so another nested check starting meanwhile doesn't stop this one.
export NESTED_ROOT=${NESTED_ROOT:-/tmp/reader-nested-print}
ROOT=$NESTED_ROOT
W=$(mktemp -d)
QUEUE=ReaderPrintCheck PORT=8632
mkdir -p "$W/spool"
ippeveprinter -vvv -p $PORT -k -d "$W/spool" -f application/pdf,image/pwg-raster -r off -2 "$QUEUE" > "$W/ippeve.log" 2>&1 &
IPPEVE=$!
cleanup() {
  lpadmin -x "$QUEUE" 2>/dev/null
  kill $IPPEVE 2>/dev/null
  $HERE/stop.sh 2>/dev/null
  rm -rf "$W"
}
trap cleanup EXIT
sleep 1
lpadmin -p "$QUEUE" -E -v ipp://localhost:$PORT/ipp/print -m everywhere || exit 1
$HERE/start.sh "$SCALE" >/dev/null || exit 1
. "$ROOT/env" || exit 1
# Everything below must reach the nested shell, not the desktop you're logged into.
if [ "${READER_NESTED:-}" != 1 ] || [ "$WAYLAND_DISPLAY" != nested-0 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; }
shot() { python3 -I $HERE/shot.py "$OUT/$1.png" >/dev/null; }
# A click in device pixels of the 1920x1200 virtual monitor (the dialog sits over the maximised window).
click() { python3 -I $HERE/pointer.py "$SCALE" "$1" "$2" "$1" "$2" >/dev/null; }
printf '[{"t": 2.0, "type": "key", "name": "p", "cmd": true}]\n' > "$W/ctrlp.json"

# job NAME [PAGES]: print FILE through the dialog (PAGES typed into its Pages field) and check it.
job() {
  local name=$1 pages=${2:-}
  rm -f "$W"/spool/*
  : > "$W/ippeve.log"
  env RUNE_DIRS_ROOT="$W/dirs" READER_TRACE=1 "$APP" --window-script "$W/ctrlp.json" "$FILE" > "$W/app.log" 2>&1 & pid=$!
  for _ in $(seq 100); do grep -q 'print dialog opening' "$W/app.log" && break; sleep 0.1; done
  sleep 3
  shot "$name-dialog"
  grep -q 'print portal parent "wayland:' "$W/app.log" && ok "$name: the dialog's parent is the window, exported with xdg-foreign" || fail "$name: parent: $(grep -o 'parent "[^"]*"' "$W/app.log")"
  click 640 512
  if [ -n "$pages" ]; then
    # The Pages field takes focus with its radio button (the dialog's width varies by printer).
    click 536 958
    sleep 0.5
    python3 -I $HERE/rd.py ctrl a sleep 0.2 type "$pages" >/dev/null
  fi
  sleep 1
  shot "$name-chosen"
  click 1364 281
  for _ in $(seq 200); do grep -q 'print job of' "$W/app.log" && break; sleep 0.1; done
  for _ in $(seq 300); do ls "$W"/spool/*.pdf >/dev/null 2>&1 && [ -z "$(lpstat -o "$QUEUE" 2>/dev/null)" ] && break; sleep 0.2; done
  sleep 1
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  cp "$W/app.log" "$OUT/$name-app.log"; cp "$W/ippeve.log" "$OUT/$name-ippeve.log"
  local got; got=$(ls "$W"/spool/*.pdf 2>/dev/null | head -1)
  [ -n "$got" ] && ok "$name: the printer received $(stat -c %s "$got") bytes" || { fail "$name: the printer received nothing ($(grep '^print:' "$W/app.log"))"; return; }
  cp "$got" "$OUT/$name-received.pdf"
  local line paper margins
  line=$(grep -m1 'print job of' "$W/app.log")
  echo "      $line" | sed 's/trace: *[0-9.]* ms //'
  paper=$(echo "$line" | sed 's/.* on \([0-9.]*x[0-9.]*\) pt.*/\1/')
  margins=$(echo "$line" | sed 's/.*margins \[\([^]]*\)\].*/\1/' | tr -d ' ')
  # The pages the dialog reported (GTK's 0-based ranges), 1-based for the CLI.
  local asked
  asked=$(sed -n 's/.*"page-ranges": OwnedValue(Str("\([^"]*\)")).*/\1/p' "$W/app.log" | head -1 | python3 -c 'import sys; print(",".join("-".join(str(int(x) + 1) for x in r.split("-")) for r in sys.stdin.read().strip().split(",") if r))')
  if [ -n "$pages" ]; then
    [ "$asked" = "$pages" ] && ok "$name: the dialog reported pages $asked" || fail "$name: typed $pages, the dialog reported '$asked'"
  fi
  "$CLI" print "$FILE" ${asked:+-p "$asked"} --paper "$paper" --margins "$margins" -o "$OUT/$name-ours.pdf" -q > /dev/null
  "$CLI" diff "$OUT/$name-ours.pdf" "$OUT/$name-received.pdf" --dpi 144 --threshold 48 --schema 1 --json -q > "$W/diff.json"
  set -- $(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); assert d["schema"] == "reader.diff/1", d["schema"]; p=d["pages"]; print(d["page_count_b"], "%.4f" % max(x["changed_ratio"] for x in p), any(x.get("size_differs") for x in p) or d["page_count_a"] != d["page_count_b"])' "$W/diff.json")
  [ "$3" = False ] && python3 -c "import sys; sys.exit(0 if $2 < 0.003 else 1)" && ok "$name: the received pages match ours: $1 pages, at most $2 of a page's pixels differ" || fail "$name: pages differ: $*"
  echo "      job attributes: $(grep -aoE '(page-ranges|print-scaling|number-up|copies|sides|media|fit-to-page|page-set|output-bin)[^,]*' "$W/ippeve.log" | sort -u | tr '\n' ' ')"
  grep -aq page-ranges "$W/ippeve.log" && fail "$name: page-ranges went to the printer too" || ok "$name: no page-ranges sent along (applied once, by us)"
  local asked opening
  asked=$(sed -n 's/trace: *\([0-9.]*\) ms print asked/\1/p' "$W/app.log" | head -1)
  opening=$(sed -n 's/trace: *\([0-9.]*\) ms print dialog opening/\1/p' "$W/app.log" | head -1)
  echo "      Ctrl+P to the portal request: $(python3 -c "print('%.1f ms' % ($opening - $asked))")"
}

job all
job range 2-3
