#!/bin/sh
# The SANE backend against SANE's own test backend: the integration tests in
# crates/scan/tests/it/sane.rs, which plain `cargo test` leaves out: under heavy load SANE's test
# backend can hang (its thread helper cancels a reader thread asynchronously, and a cancel landing
# while the reader holds glibc's malloc free-list lock leaves it held, so the next page's reader
# blocks in malloc for ever; 3 in 5000 runs at four times as many busy threads as cores). Each case
# kills a child stuck for a minute and fails saying so. A case SANE isn't installed for fails rather
# than skips.
#   scripts/scan-check-sane.sh [RUNS]
# RUNS (default 1) repeats them, for flakes; each run prints how many tests ran.
set -eu
cd "$(dirname "$0")/.."
[ "$(uname)" = Linux ] || { echo "Linux only" >&2; exit 2; }
RUNS=${1:-1}
cargo build -q --release -p reader-scan --tests
i=1
while [ "$i" -le "$RUNS" ]; do
  OUT=$(READER_SANE_TESTS=1 READER_SANE_REQUIRED=1 cargo test -q --release -p reader-scan --test it sane:: 2>&1) || { echo "$OUT"; echo "run $i: failed" >&2; exit 1; }
  echo "run $i: $(echo "$OUT" | grep -o '[0-9]* passed' | tail -1)"
  i=$((i + 1))
done
