#!/bin/sh
# Stop the nested GNOME Shell started by start.sh, and wait until it has gone.
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
for f in shellpid buspid; do
  [ -f "$ROOT/$f" ] || continue
  pid=$(cat "$ROOT/$f")
  kill "$pid" 2>/dev/null || continue
  for _ in $(seq 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
done
true
