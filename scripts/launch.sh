#!/bin/sh
# Real launches of the desktop app, timed from the process's start to the first page on screen
# (docs/perf.md). Each run appends one JSON line of marks to a trace; the summary prints, per
# file and variant, the median and spread of every mark, and the load average the runs saw.
#   scripts/launch.sh [runs] [file.pdf ...]
#   VARIANTS="base:READER_NO_BOOT=1 new:" scripts/launch.sh 10 corpus/attention.pdf
# Variants run interleaved, round by round. MARKS="a b" limits the summary to those marks.
# Waits while /tmp/reader-bench.lock (or its old name, /tmp/ossuary-bench.lock) is held by someone
# else: a script that took the lock itself sets BENCH_LOCK_HOLDER to the PID it wrote there.
set -eu
cd "$(dirname "$0")/.."
RUNS=${1:-10}
shift || true
FILES=${*:-corpus/attention.pdf}
APP=${APP:-target/release/reader-desktop}
VARIANTS=${VARIANTS:-default:}
P=READER  # brand::ENV_PREFIX
TRACE=$(mktemp)
STATE=$(mktemp -d)
loadavg() { sysctl -n vm.loadavg 2>/dev/null || cut -d' ' -f1-3 /proc/loadavg; }
# Linux records a process's start in 10 ms ticks: pass the exec time instead (launch.rs).
EXEC=
if [ "$(uname)" = Linux ]; then
  EXEC="$STATE/exec-timed"
  printf '#!/usr/bin/python3 -I\nimport os, sys, time\nos.environ["%s_EXEC_TIME"] = repr(time.time())\nos.execv(sys.argv[1], sys.argv[1:])\n' "$P" > "$EXEC"
  chmod +x "$EXEC"
fi
held_by_other() {
  for l in /tmp/reader-bench.lock /tmp/ossuary-bench.lock; do
    [ -e "$l" ] || continue
    pid=$(sed -n 's/.*"pid": *\([0-9]*\).*/\1/p' "$l")
    [ -n "${BENCH_LOCK_HOLDER:-}" ] && [ "$pid" = "$BENCH_LOCK_HOLDER" ] && continue
    return 0
  done
  return 1
}
while held_by_other; do sleep 5; done
echo "load before: $(loadavg)"
i=0
while [ $i -lt "$RUNS" ]; do
  for f in $FILES; do
    for v in $VARIANTS; do
      label=${v%%:*}
      extra=${v#*:}
      env RUNE_DIRS_ROOT="$STATE" ${P}_LAUNCH_TRACE="$TRACE" ${P}_LAUNCH_EXIT=1 ${P}_LAUNCH_LABEL="$label" $extra ${EXTRA_ENV:-} $EXEC "$APP" "$f" >/dev/null 2>&1 &
      pid=$!
      n=0
      while kill -0 $pid 2>/dev/null && [ $n -lt 50 ]; do sleep 0.1; n=$((n + 1)); done
      kill $pid 2>/dev/null || true
      wait $pid 2>/dev/null || true
    done
  done
  i=$((i + 1))
done
echo "load after: $(loadavg)"
python3 -I - "$TRACE" "${MARKS:-}" <<'EOF'
import json, sys, statistics
runs = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
only = sys.argv[2].split()
groups = {}
for r in runs:
    groups.setdefault((r["file"], r.get("label", "")), []).append(r["marks"])
for (f, label), ms in groups.items():
    print(f"== {f} [{label}]: {len(ms)} runs")
    names = []
    for m in ms:
        for n in m:
            if n not in names and (not only or n in only):
                names.append(n)
    rows = []
    for n in names:
        v = [m[n] / 1000 for m in ms if n in m]
        rows.append((statistics.median(v), n, min(v), max(v), len(v)))
    for med, n, lo, hi, k in sorted(rows):
        print(f"  {med:8.2f} ms  {n:34s} min {lo:7.2f}  max {hi:7.2f}  n={k}")
EOF
rm -rf "$STATE" "$TRACE"
