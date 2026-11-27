#!/bin/sh
# Pack what the bench machine needs (it has no compiler, git or credentials): the harness, the
# release binaries, the other engines and the corpus, as two tarballs in OUT.
#   bench/tools/pack.sh OUT [GPU_WORKTREE]
# On the bench machine: mkdir -p ~/bench.noindex/reader && tar -xf app.tar -C ~/bench.noindex/reader
# && tar -xf corpus.tar -C ~/bench.noindex/reader, then BENCH_GIT_SHA=... python3 bench/run.py ...
set -eu
cd "$(dirname "$0")/../.."
OUT=$1; GPU=${2:-}
P=$OUT/stage; rm -rf $P; mkdir -p $P/target/perf $P/target/perf-gpu $P/target/bench-tools $P/apps/desktop/src $P/apps/cli $P/crates/render-gpu
rsync -a --exclude 'corpus/files' bench $P/
cp apps/desktop/src/brand.rs $P/apps/desktop/src/; cp apps/cli/Cargo.toml $P/apps/cli/
cli=$(awk '/^\[\[bin\]\]/{b=1} b && /^name/{gsub(/"/,"",$3); print $3; exit}' apps/cli/Cargo.toml)
cp target/perf/reader-desktop target/perf/$cli target/perf/reader-bench $P/target/perf/
for t in launch observe pdfkit engbench engbench-mupdf; do cp -L target/bench-tools/$t $P/target/bench-tools/; done
rsync -aL target/bench-tools/pdfjs/node_modules $P/target/bench-tools/pdfjs/
if [ -n "$GPU" ]; then
  cp $GPU/target/perf/reader-desktop $P/target/perf-gpu/
  mkdir -p $P/crates/render-gpu && rsync -a $GPU/crates/render-gpu/scripts $P/crates/render-gpu/
  mkdir -p $P/target/release-gpu/examples && cp $GPU/target/release/examples/gpu_bench $P/target/release-gpu/examples/ 2>/dev/null || true
  rsync -a $GPU/crates/render-gpu/scripts $P/crates/render-gpu/
  git -C $GPU rev-parse HEAD > $P/target/perf-gpu/COMMIT
fi
git rev-parse HEAD > $P/target/perf/COMMIT
# PDFium's library at the path the engine harness was built with.
pdfium=$(otool -L target/bench-tools/engbench 2>/dev/null | awk '/pdfium/{print $1}' | head -1)
mkdir -p $P/pdfium; cp -R /tmp/obench/eng/bench/engines/vendor/pdfium-mac-arm64 $P/pdfium/ 2>/dev/null || true
tar -cf $OUT/app.tar -C $P .
# The corpus: the default documents (dereferenced) and the heavy corpus.
[ -n "${NO_CORPUS:-}" ] || tar -chf $OUT/corpus.tar corpus bench/corpus/files
ls -la $OUT/*.tar 2>/dev/null
