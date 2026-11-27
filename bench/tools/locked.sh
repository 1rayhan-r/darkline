#!/bin/sh
# Run a command holding the shared benchmark lock: an flock on /tmp/reader-bench.lock through
# lockf(1), kept (-k: the file is never removed, other agents' measurements share it). Inside, the
# file holds our PID and BENCH_LOCK_HOLDER names it, so scripts that check the file know the
# holder is us. Waits up to LOCK_WAIT seconds (default 4 h) for the lock.
#   bench/tools/locked.sh WHAT COMMAND ARGS...
set -eu
what=$1; shift
exec lockf -k -t "${LOCK_WAIT:-14400}" /tmp/reader-bench.lock /bin/sh -c '
  printf "{\"pid\": %s, \"started\": \"%s\", \"what\": \"%s\"}\n" "$$" "$(date +%Y-%m-%dT%H:%M:%S)" "$0" > /tmp/reader-bench.lock
  BENCH_LOCK_HOLDER=$$ exec "$@"' "$what" "$@"
