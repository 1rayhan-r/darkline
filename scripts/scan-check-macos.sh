#!/bin/sh
# The ImageCaptureCore backend against the fake eSCL scanner, through the system's ICA: the
# integration tests in crates/scan/tests/it/ica.rs, which plain `cargo test` leaves out (they take
# seconds and need ICA and dns-sd). Run at merge time on a Mac; a test ICA can't open fails rather
# than skips.
#   scripts/scan-check-macos.sh [RUNS]
# RUNS (default 1) repeats them, for flakes; each run prints how many tests ran.
set -eu
cd "$(dirname "$0")/.."
[ "$(uname)" = Darwin ] || { echo "macOS only" >&2; exit 2; }
RUNS=${1:-1}
cargo build -q --release -p reader-scan --tests
i=1
while [ "$i" -le "$RUNS" ]; do
  OUT=$(READER_ICA_TESTS=1 READER_ICA_REQUIRED=1 cargo test -q --release -p reader-scan --test it ica:: 2>&1) || { echo "$OUT"; echo "run $i: failed" >&2; exit 1; }
  echo "run $i: $(echo "$OUT" | grep -o '[0-9]* passed' | tail -1)"
  i=$((i + 1))
done
