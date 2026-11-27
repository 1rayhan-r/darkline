#!/bin/sh
# Screenshots of the app's own windows in the real macOS session, for what headless runs can't
# show: the traffic lights, full screen, an inactive window.
#   scripts/mac-window-snap.sh [-w SECONDS] [-f] [-b] OUT.png APP [FILE...]
# APP is a binary, or a .app bundle (opened through LaunchServices, as users start it).
#   -w  seconds to wait before capturing (default 2; full screen takes longer)
#   -f  open in full screen (READER_FULL_SCREEN=1)
#   -b  open behind the frontmost app, so the window is inactive (grey traffic lights; bundles)
#   -s DIR  keep the app's state in DIR between runs (session, GPU pipeline marker) instead of
#           a throwaway one
#   -o LOG  write the app's output there (a bare binary; add READER_TRACE=1 to the environment)
# It captures only the launched process's windows (screencapture -l, never the screen), sends no
# input, keeps the app's state in a throwaway RUNE_DIRS_ROOT, and quits the app afterwards.
# A second window of the process is written as OUT-1.png, and so on.
set -eu
cd "$(dirname "$0")/.."
WAIT=2 FULL=0 BACK=0 KEEP="" LOG=/dev/null
while getopts w:fbs:o: opt; do
  case $opt in
    w) WAIT=$OPTARG ;;
    f) FULL=1 ;;
    b) BACK=1 ;;
    s) KEEP=$OPTARG ;;
    o) LOG=$OPTARG ;;
    *) sed -n '2,12p' "$0"; exit 2 ;;
  esac
done
shift $((OPTIND - 1))
[ $# -ge 2 ] || { sed -n '2,12p' "$0"; exit 2; }
OUT=$1 APP=$2
shift 2
HELPER=target/mac-winid
if [ ! -x "$HELPER" ] || [ scripts/mac-winid.swift -nt "$HELPER" ]; then
  mkdir -p target
  swiftc -O scripts/mac-winid.swift -o "$HELPER"
fi
P=READER  # brand::ENV_PREFIX
if [ -n "$KEEP" ]; then mkdir -p "$KEEP"; STATE=$(cd "$KEEP" && pwd); else STATE=$(mktemp -d); fi
FULL_ENV=""
[ "$FULL" = 1 ] && FULL_ENV="${P}_FULL_SCREEN=1"
case "$APP" in
  *.app|*.app/)
    APP=$(cd "$APP" && pwd)
    set -- --env "RUNE_DIRS_ROOT=$STATE" ${FULL_ENV:+--env "$FULL_ENV"} --args "$@"
    if [ "$BACK" = 1 ]; then open -n -g -a "$APP" "$@"; else open -n -a "$APP" "$@"; fi
    pid=""
    n=0
    while [ -z "$pid" ] && [ $n -lt 50 ]; do
      pid=$(pgrep -n -f "$APP/Contents/MacOS/" || true)
      sleep 0.1
      n=$((n + 1))
    done
    [ -n "$pid" ] || { echo "the app didn't start" >&2; exit 1; }
    ;;
  *)
    [ "$BACK" = 1 ] && echo "-b needs a .app bundle (a bare binary comes to the front)" >&2
    env RUNE_DIRS_ROOT="$STATE" $FULL_ENV "$APP" "$@" >"$LOG" 2>&1 &
    pid=$!
    ;;
esac
sleep "$WAIT"
ids=$("$HELPER" "$pid" | awk '$2 == 0 { print $1 }')
i=0
for id in $ids; do
  f=$OUT
  [ $i -gt 0 ] && f="${OUT%.png}-$i.png"
  screencapture -x -o -l"$id" "$f"
  echo "$f"
  i=$((i + 1))
done
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true
[ -n "$KEEP" ] || rm -rf "$STATE"
[ $i -gt 0 ] || { echo "no window of pid $pid on screen" >&2; exit 1; }
