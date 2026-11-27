#!/bin/sh
# Run bench/run.py on the dedicated bench machine (macbook-m4): no Xcode, so a standalone Python
# and Node from ~/bench (see docs/benchmarks.md, "Reference machine"), the build's commit from the
# packed COMMIT files, and PDFium where the engine harness was built to find it.
#   ~/bench.noindex/ossuary/bench/tools/benchhost.sh --suite readers ...
set -eu
cd "$(dirname "$0")/../.."
export PATH="$HOME/bench/python/bin:$HOME/bench/node/bin:$PATH"
export BENCH_GIT_SHA="$(cat target/perf/COMMIT)" BENCH_GIT_BRANCH=bench
[ -x target/perf-gpu/reader-desktop ] && export BENCH_GPU_APP="$PWD/target/perf-gpu/reader-desktop"
V=/tmp/obench/eng/bench/engines/vendor
[ -d $V/pdfium-mac-arm64 ] || { mkdir -p $V && cp -R pdfium/pdfium-mac-arm64 $V/; }
exec python3 bench/run.py "$@"
