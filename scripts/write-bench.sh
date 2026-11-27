#!/bin/sh
# Peak memory and wall time of the writing commands, against qpdf doing the same work.
#
#   scripts/write-bench.sh [BINARY] > table.md     # default: builds the perf profile
#
# Files: corpus/pdf_reference_1-7.pdf (1310 pages), corpus/bench/book_postgresql17_A4.pdf
# (3120 pages), corpus/big/scan_1gb.pdf (1 GB, 1920 scanned pages; make it with
# `qpdf --empty --pages <48 copies of scan_300dpi_imageonly.pdf> -- scan_1gb.pdf`).
# The binary's name is read from apps/cli/Cargo.toml (AGENTS.md).
set -e
cd "$(dirname "$0")/.."
NAME=$(awk '/\[\[bin\]\]/{f=1} f&&/^name/{gsub(/[" ]/,"",$0); split($0,a,"="); print a[2]; exit}' apps/cli/Cargo.toml)
if [ -n "$1" ]; then B=$1; else cargo build -q -j 16 -p reader-cli --profile perf; B=$PWD/target/perf/$NAME; fi
Q=${QPDF:-$HOME/.local/bin/qpdf}
T=${TMPDIR:-/tmp}/write-bench.$$
mkdir -p "$T"
trap 'rm -rf "$T"' EXIT
C=$PWD/corpus

# m LABEL TOOL command...: one run after a warm-up; prints "| label | tool | seconds | MB |".
m() {
  label=$1; tool=$2; shift 2
  "$@" >/dev/null 2>&1 || true
  rm -f "$T"/out* 2>/dev/null || true
  /usr/bin/time -f "%e %M" -o "$T/time" "$@" >/dev/null 2>"$T/err" || { echo "| $label | $tool | failed: $(head -c 120 "$T/err" | tr '\n|' '  ') | |"; return; }
  set -- $(tail -1 "$T/time")
  echo "| $label | $tool | $1 s | $(( $2 / 1024 )) MB |"
  rm -f "$T"/out* 2>/dev/null || true
}

echo "| Operation | Tool | Wall | Peak RSS |"
echo "|---|---|---:|---:|"
for f in pdf_reference_1-7.pdf bench/book_postgresql17_A4.pdf big/scan_1gb.pdf; do
  F=$C/$f
  [ -f "$F" ] || continue
  n=$(basename "$f" .pdf)
  cp "$F" "$T/inplace.pdf"
  m "$n: split every 100 pages" ours "$B" split "$F" --every 100 -o "$T/out-{n}.pdf" -q
  m "$n: split every 100 pages" qpdf "$Q" --split-pages=100 "$F" "$T/out-%d.pdf"
  m "$n: pages, reversed" ours "$B" pages "$F" --reverse -o "$T/out.pdf" -q
  m "$n: pages, reversed" qpdf "$Q" "$F" --pages . z-1 -- "$T/out.pdf"
  m "$n: merge with itself" ours "$B" merge "$F" "$F" -o "$T/out.pdf" -q
  m "$n: merge with itself" qpdf "$Q" --empty --pages "$F" "$F" -- "$T/out.pdf"
  m "$n: rotate all pages" ours "$B" rotate "$F" -o "$T/out.pdf" -q
  m "$n: rotate all pages" qpdf "$Q" "$F" --rotate=+90 "$T/out.pdf"
  m "$n: rotate page 1, in place" ours "$B" rotate "$T/inplace.pdf" -p 1 --in-place -q
  m "$n: crop all pages" ours "$B" crop "$F" --margins 20 -o "$T/out.pdf" -q
  m "$n: metadata set title" ours "$B" metadata set "$F" --title T -o "$T/out.pdf" -q
  m "$n: stamp all pages" ours "$B" stamp "$F" -t DRAFT -o "$T/out.pdf" -q
  m "$n: number --bates" ours "$B" number "$F" --bates X- -o "$T/out.pdf" -q
  m "$n: compress (lossless)" ours "$B" compress "$F" -o "$T/out.pdf" -q --force
  m "$n: compress (lossless)" qpdf "$Q" --recompress-flate --compression-level=9 --object-streams=generate "$F" "$T/out.pdf"
  m "$n: encrypt AES-256" ours "$B" encrypt "$F" --user-password u -o "$T/out.pdf" -q
  m "$n: encrypt AES-256" qpdf "$Q" --encrypt u u 256 -- "$F" "$T/out.pdf"
  "$B" encrypt "$F" --user-password u -o "$T/enc.pdf" -q 2>/dev/null || "$Q" --encrypt u u 256 -- "$F" "$T/enc.pdf"
  m "$n: decrypt" ours "$B" decrypt "$T/enc.pdf" --password u -o "$T/out.pdf" -q
  m "$n: decrypt" qpdf "$Q" --password=u --decrypt "$T/enc.pdf" "$T/out.pdf"
  m "$n: redact one word on page 3" ours "$B" redact "$F" -p 3 --text the -o "$T/out.pdf" -q --allow-incomplete
  m "$n: linearize" ours "$B" optimize "$F" --linearize -o "$T/out.pdf" -q
  m "$n: linearize" qpdf "$Q" --linearize "$F" "$T/out.pdf"
  rm -f "$T/inplace.pdf" "$T/enc.pdf"
done
