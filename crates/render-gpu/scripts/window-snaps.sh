#!/bin/bash
# Real-window snapshots of the desktop app over time (macOS, needs Screen Recording).
#   window-snaps.sh OUTDIR GPU(0|1) "MS MS ..." FILE [--window-script S.json]
# Captures our own window only (screencapture -l with its id) at each delay after launch,
# then closes it. Window id from /tmp/oss-real/winid (layer-0 window of the pid).
set -u
OUT=$1; GPU=$2; DELAYS=$3; FILE=$4; shift 4
mkdir -p "$OUT"
# DIRS=<dir> keeps the app's config, state and caches across runs (else a fresh folder).
S=${DIRS:-$(mktemp -d)}
env RUNE_DIRS_ROOT=$S OSSUARY_GPU=$GPU OSSUARY_TRACE=1 target/release/reader-desktop "$@" "$FILE" > "$OUT/log_gpu$GPU.txt" 2>&1 &
pid=$!
t0=$(perl -MTime::HiRes=time -e 'printf "%.3f", time')
id=""
for i in $(seq 1 200); do
  id=$(/tmp/oss-real/winid $pid 2>/dev/null | awk '$2 == 0 { print $1; exit }')
  [ -n "$id" ] && break
  sleep 0.01
done
for d in $DELAYS; do
  now=$(perl -MTime::HiRes=time -e 'printf "%.3f", time')
  wait_s=$(echo "$t0 $d $now" | awk '{w=$1+$2/1000-$3; if (w<0) w=0; print w}')
  sleep $wait_s
  screencapture -x -o -l$id "$OUT/gpu${GPU}_${d}ms.png"
done
kill $pid 2>/dev/null; wait $pid 2>/dev/null
[ -z "${DIRS:-}" ] && rm -rf "$S"
echo "window $id, shots: $(ls $OUT | grep -c "gpu${GPU}_")"
