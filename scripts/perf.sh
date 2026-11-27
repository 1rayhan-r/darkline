#!/bin/sh
# Measure what docs/perf.md reports. Needs a release build (cargo build --release) and the
# corpus (scripts/fetch-corpus.sh). The windowed runs open a real window for ~2 s each.
#   scripts/perf.sh [runs]
set -eu
cd "$(dirname "$0")/.."
RUNS=${1:-5}
APP=target/release/reader-desktop
CLI=target/release/$(awk '/^\[\[bin\]\]/{b=1} b && /^name/{gsub(/"/,"",$3); print $3; exit}' apps/cli/Cargo.toml)
# brand::env_var's prefix: NAME from apps/desktop/src/brand.rs, upper-cased.
ENVP=$(sed -n 's/^pub const NAME: &str = "\(.*\)";/\1/p' apps/desktop/src/brand.rs | tr '[:lower:]' '[:upper:]')
STATE=$(mktemp -d)
# Linux records a process's start in 10 ms ticks: the app reads its exec time from the launcher
# instead (apps/desktop/src/launch.rs).
EXEC=
if [ "$(uname)" = Linux ]; then
  EXEC="$STATE/exec-timed"
  printf '#!/usr/bin/python3 -I\nimport os, sys, time\nos.environ["%s_EXEC_TIME"] = repr(time.time())\nos.execv(sys.argv[1], sys.argv[1:])\n' "$ENVP" > "$EXEC"
  chmod +x "$EXEC"
fi
median() { sort -n | awk '{a[NR]=$1} END {if (NR==0) print "-"; else print a[int((NR+1)/2)]}'; }

echo "== open to first page (windowed, $RUNS runs, median ms)"
echo "file | open | first page after open | process age at first page"
for f in attention progit pdf_reference_1-7 scan_harryallen bench/scan_300dpi_imageonly map_sf_north bench/map_nps_yosemite bench/cad_dod_421-80-08_drawings; do
  : > "$STATE/o"; : > "$STATE/f"; : > "$STATE/a"
  i=0
  while [ $i -lt "$RUNS" ]; do
    env RUNE_DIRS_ROOT="$STATE/dirs" ${ENVP}_TRACE=1 $EXEC "$APP" "corpus/$f.pdf" > "$STATE/log" 2>&1 &
    pid=$!
    sleep 2
    kill $pid 2>/dev/null || true
    wait $pid 2>/dev/null || true
    grep -o 'opened .* in [0-9.]* ms' "$STATE/log" | sed 's/.* in \([0-9.]*\) ms/\1/' >> "$STATE/o" || true
    grep -o 'first page visible [0-9.]*' "$STATE/log" | awk '{print $4}' >> "$STATE/f" || true
    grep -o 'process age [0-9.]*' "$STATE/log" | awk '{print $3}' >> "$STATE/a" || true
    i=$((i + 1))
  done
  echo "$f | $(median < "$STATE/o") | $(median < "$STATE/f") | $(median < "$STATE/a")"
done

echo "== tiles at 8x: direct vs display list (core example)"
cargo build -q --release -p reader-core --example tile_bench
for f in "corpus/map_sf_north.pdf 0 8" "corpus/bench/map_nps_yosemite.pdf 0 8" "corpus/bench/cad_dod_421-80-08_drawings.pdf 3 8" "corpus/scan_harryallen.pdf 3 6" "corpus/attention.pdf 0 8"; do
  echo "$f"; target/release/examples/tile_bench $f | grep -E 'direct|display list|differing'
done

echo "== CLI cold start (ms, median of $RUNS)"
for c in "info corpus/attention.pdf --json" "info corpus/pdf_reference_1-7.pdf --json" "text corpus/pdf_reference_1-7.pdf -p 1-50 --json" "search corpus/pdf_reference_1-7.pdf cross-reference --json" "render corpus/map_sf_north.pdf --scale 1 -o $STATE/m.png --json"; do
  : > "$STATE/t"
  i=0
  while [ $i -lt "$RUNS" ]; do
    s=$(perl -MTime::HiRes=time -e 'print time')
    $CLI $c > /dev/null
    e=$(perl -MTime::HiRes=time -e 'print time')
    echo "$s $e" | awk '{printf "%.1f\n", ($2-$1)*1000}' >> "$STATE/t"
    i=$((i + 1))
  done
  echo "ossuary $c: $(median < "$STATE/t")"
done

echo "== scroll (headless, 1310-page file, 4200 pt/s for 2 s at 120 Hz)"
TIMEV=-l
[ "$(uname)" = Linux ] && TIMEV=-v
env ${ENVP}_BENCH=1 /usr/bin/time $TIMEV "$APP" --script scripts/scroll-bench.json --frames 260 --fps 120 --size 1180x860 --scale 2 corpus/pdf_reference_1-7.pdf 2>&1 \
  | grep -iE 'frame cpu|over budget|maximum resident|peak memory'

echo "== memory at rest (windowed, physical footprint)"
for f in attention pdf_reference_1-7 map_sf_north; do
  [ -f "corpus/$f.pdf" ] || continue
  env RUNE_DIRS_ROOT="$STATE/dirs" "$APP" "corpus/$f.pdf" > /dev/null 2>&1 &
  pid=$!
  sleep 3
  if [ "$(uname)" = Linux ]; then
    echo "$f: $(grep -E '^(Rss|Pss):' /proc/$pid/smaps_rollup 2>/dev/null | tr -s ' ' | tr '\n' ' ')"
  else
    echo "$f: $(vmmap --summary $pid 2>/dev/null | grep -E '^Physical footprint' | tr -s ' ' | tr '\n' ' ')"
  fi
  kill $pid 2>/dev/null || true
  wait $pid 2>/dev/null || true
done
rm -rf "$STATE"
