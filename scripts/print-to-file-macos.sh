#!/bin/bash
# Print to a file on macOS, RUNS (10) times in a row: READER_PRINT_TO=path.pdf runs the print
# operation the panel's "Save as PDF" runs (a save job our hand-off cancels and replaces), from
# Cmd+P in a real window. Each run passes when the file is there 3 s after the operation ended,
# never vanished in between (polled every 10 ms: AppKit removes its cancelled save job's file when
# the operation ends, which once took ours with it), has the document's page count and passes
# qpdf --check (when qpdf is there). Hold /tmp/reader-bench.lock while it runs on a shared Mac.
#   scripts/print-to-file-macos.sh [RUNS] [FILE.pdf]
set -u
cd "$(dirname "$0")/.."
RUNS=${1:-10}
DOC=${2:-corpus/attention.pdf}
APP=${APP:-target/release/reader-desktop}
CLI=${CLI:-target/release/$(sed -n 's/^name = "\(.*\)"$/\1/p' apps/cli/Cargo.toml | tail -1)}
P=READER  # brand::ENV_PREFIX
want=$("$CLI" info "$DOC" --json | python3 -c 'import json,sys; print(json.load(sys.stdin)["page_count"])') || exit 1
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
printf '[{"t": 1.0, "type": "key", "name": "p", "cmd": true}]\n' > "$W/cmdp.json"
failed=0
for i in $(seq "$RUNS"); do
  R="$W/$i"; mkdir -p "$R"
  out="$R/out.pdf"
  env RUNE_DIRS_ROOT="$R/state" ${P}_TRACE=1 ${P}_PRINT_TO="$out" "$APP" --window-script "$W/cmdp.json" "$DOC" > "$R/log" 2>&1 &
  pid=$!
  # Until the operation is over and the job handed off (or failed), 60 s at most, watching the
  # file; then 3 s more.
  seen=0 vanished=0 n=0
  until grep -q 'print operation done' "$R/log" && grep -qi "print handed off\|can't print" "$R/log"; do
    [ -e "$out" ] && seen=1
    [ $seen = 1 ] && [ ! -e "$out" ] && vanished=1
    n=$((n + 1)); [ $n -ge 6000 ] && break
    sleep 0.01
  done
  for _ in $(seq 300); do
    [ -e "$out" ] && seen=1
    [ $seen = 1 ] && [ ! -e "$out" ] && vanished=1
    sleep 0.01
  done
  kill $pid 2>/dev/null; wait $pid 2>/dev/null
  pages=$("$CLI" info "$out" --json 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin)["page_count"])' 2>/dev/null)
  qpdf_ok=1
  command -v qpdf >/dev/null && [ -e "$out" ] && { qpdf --check "$out" >/dev/null 2>&1 || qpdf_ok=0; }
  if [ -e "$out" ] && [ $vanished = 0 ] && [ "$pages" = "$want" ] && [ $qpdf_ok = 1 ]; then
    echo "ok    run $i: $out kept, $pages pages"
  else
    echo "FAIL  run $i: there: $([ -e "$out" ] && echo yes || echo no), vanished: $vanished, pages: ${pages:-none} (want $want), qpdf: $qpdf_ok"
    failed=$((failed + 1))
  fi
done
echo "$((RUNS - failed)) of $RUNS runs kept the file"
[ $failed = 0 ]
