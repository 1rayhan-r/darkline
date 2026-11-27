#!/bin/bash
# GPU start-up runs (macOS): how many pipeline builds start, time to the first GPU page, CPU time.
#   [MODE=window|snap] [CACHE=cold|warm] cold-launch.sh N FILE [BINARY]
# cold: this app's Metal shader cache moved aside (put back on exit) and a fresh app folder (no
# saved pipeline cache) per run. warm: both kept, after one priming run. window: a real window for
# 3 s; snap: a headless snapshot. Kills only the processes it starts.
set -u
N=$1; FILE=$2; BIN=${3:-target/release/reader-desktop}
MODE=${MODE:-window}; CACHE=${CACHE:-cold}
MC="$(getconf DARWIN_USER_CACHE_DIR)dev.kommander.derringer"
ASIDE="$MC.aside-gpu-$$"
WARMDIR=$(mktemp -d)
restore() { if [ "$CACHE" = cold ]; then rm -rf "$MC"; [ -e "$ASIDE" ] && mv "$ASIDE" "$MC"; fi; rm -rf "$WARMDIR"; }
trap restore EXIT
[ "$CACHE" = cold ] && [ -e "$MC" ] && mv "$MC" "$ASIDE"
one() { # prints the run's log path
  local D L=$(mktemp)
  if [ "$CACHE" = cold ]; then rm -rf "$MC"; D=$(mktemp -d); else D=$WARMDIR; fi
  if [ "$MODE" = snap ]; then
    /usr/bin/time -l env RUNE_DIRS_ROOT=$D READER_TRACE=1 "$BIN" --snap "$L.png" --size 1180x860 --scale 2 "$FILE" > $L 2>&1
  else
    /usr/bin/time -l env RUNE_DIRS_ROOT=$D READER_TRACE=1 "$BIN" "$FILE" > $L 2>&1 &
    local t=$! app=""
    for _ in $(seq 1 30); do app=$(pgrep -P $t); [ -n "$app" ] && break; sleep 0.01; done
    sleep 3; [ -n "$app" ] && kill $app 2>/dev/null; wait $t 2>/dev/null
  fi
  [ "$CACHE" = cold ] && rm -rf $D
  rm -f "$L.png"; echo $L
}
[ "$CACHE" = warm ] && rm -f "$(one)"
for i in $(seq 1 $N); do
  L=$(one)
  starts=$(grep -c "pipeline build starts" $L); built=$(grep "pipelines built" $L | grep -oE "in [0-9]+ ms( \([a-z]+ cache\))?" | tr '\n' ' ')
  page=$(grep -m1 "gpu: [0-9]* page" $L | awk '{print $2}')
  frame=$(grep -oE "first frame [0-9.]+ ms" $L | head -1)
  cpu=$(grep -E " real .* user .* sys" $L | awk '{print $3"+"$5" s cpu"}')
  echo "$MODE $CACHE run $i: builds started $starts, built: $built| first GPU page ${page:--} ms ${frame:+| rune $frame }| $cpu"
  rm -f $L
done
