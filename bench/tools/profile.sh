#!/bin/sh
# Record a Time Profiler trace of a command with xctrace and print its hottest functions.
#   bench/tools/profile.sh OUT.trace [--thread NAME] -- COMMAND ARGS...
# Then: bench/tools/xctrace_top.py OUT.trace [--thread main] [--top 30] [--from MS --to MS]
set -eu
out=$1; shift
filter=""
if [ "${1:-}" = "--thread" ]; then filter="--thread $2"; shift 2; fi
[ "$1" = "--" ] && shift
rm -rf "$out"
xcrun xctrace record --quiet --template 'Time Profiler' --output "$out" --target-stdout - --launch -- "$@" >/dev/null 2>&1 || true
python3 "$(dirname "$0")/xctrace_top.py" "$out" $filter
