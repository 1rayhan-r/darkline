#!/bin/bash
# scripts/exit-check.sh's windowed runs in real Wayland windows, in a nested GNOME Shell
# (start.sh), never on the desktop you're logged into.
#   scripts/linux-nested/exit.sh [RUNS]
set -u
cd "$(dirname "$0")/../.."
HERE=scripts/linux-nested
ROOT=${NESTED_ROOT:-/tmp/reader-nested}
$HERE/start.sh 1.5 >/dev/null || exit 1
. "$ROOT/env" || exit 1
if [ "${READER_NESTED:-}" != 1 ] || [ "$WAYLAND_DISPLAY" != nested-0 ] || [ "$XDG_RUNTIME_DIR" != "$ROOT/rt" ]; then
  echo "not inside the nested session; stopping" >&2
  exit 1
fi
scripts/exit-check.sh "${1:-20}" windowed
code=$?
$HERE/stop.sh
exit $code
