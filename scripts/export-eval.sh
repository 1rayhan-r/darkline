#!/bin/sh
# The export evaluation (docs/export.md): our Markdown and text against ground truth on a fixed
# set, with the targets. Not a test: it fetches sources and takes a minute.
#
#   scripts/export-eval.sh                 # builds the perf profile, scores ours
#   OTHERS=dir scripts/export-eval.sh      # also scores other tools' outputs: dir/<tool>/<doc>.md|txt
#   EVAL_PYTHON=venv/bin/python OTHERS=dir scripts/export-eval.sh --run-others
#                                          # first runs pdftotext, PyMuPDF4LLM (legacy mode) and
#                                          # Docling into dir, those that are installed
#
# Ground truth, fetched once into target/export-eval/gt (skipped when offline):
#   attention.pdf          arXiv 1706.03762v7 source (LaTeX)
#   bench/paper_gqa_2col   arXiv 2305.13245v3 source (LaTeX)
#   progit.pdf p. 30-49    progit2 tag 2.1.449 (AsciiDoc)
#   pdf32000 p. 20-39      its own outline; scripts/export-eval/pdf32000-tables.json (hand-labelled cells)
#   bench/gen/text_udhr_*  bench/gen/ground_truth.json
# The binary's name is read from apps/cli/Cargo.toml (AGENTS.md: the name is spelled there only).
set -e
cd "$(dirname "$0")/.."
ROOT=$PWD
NAME=$(awk '/\[\[bin\]\]/{f=1} f&&/^name/{gsub(/[" ]/,"",$0); split($0,a,"="); print a[2]; exit}' apps/cli/Cargo.toml)
C=${CORPUS:-$ROOT/corpus}
OUT=${OUT:-$ROOT/target/export-eval}
GT=$OUT/gt
mkdir -p "$OUT/derringer" "$OUT/derringer-txt" "$GT"
cargo build -q -j 16 -p reader-cli --profile perf
B=$ROOT/target/perf/$NAME

# Ground truth (each download in its own folder; the scorer only reads it as text).
fetch() { # dir url
  [ -d "$GT/$1" ] && return 0
  mkdir -p "$GT/$1.tmp" && curl -sfL -A 'Mozilla/5.0' -o "$GT/$1.tmp/src.tar.gz" "$2" && tar xzf "$GT/$1.tmp/src.tar.gz" -C "$GT/$1.tmp" && mv "$GT/$1.tmp" "$GT/$1" || { rm -rf "$GT/$1.tmp"; echo "offline? no $1" >&2; }
}
fetch attention_src https://arxiv.org/e-print/1706.03762v7
fetch gqa_src https://arxiv.org/e-print/2305.13245v3
[ -d "$GT/progit2" ] || git clone -q --depth 1 --branch 2.1.449 https://github.com/progit/progit2.git "$GT/progit2" 2>/dev/null || echo "offline? no progit2" >&2
[ -f "$C/pdf32000_2008.pdf" ] && "$B" outline "$C/pdf32000_2008.pdf" --json > "$GT/pdf32000_outline.json"

# The set: name, file, pages.
SET="attention attention.pdf all
paper_gqa_2col bench/paper_gqa_2col.pdf all
progit_p30-49 progit.pdf 30-49
pdf32000_p20-39 pdf32000_2008.pdf 20-39
udhr_chn udhr_chn.pdf all
f1040 f1040.pdf all
text_udhr_eng bench/gen/text_udhr_eng.pdf all
text_udhr_arb bench/gen/text_udhr_arb.pdf all
text_udhr_heb bench/gen/text_udhr_heb.pdf all
text_udhr_cmn_hans bench/gen/text_udhr_cmn_hans.pdf all
text_udhr_jpn bench/gen/text_udhr_jpn.pdf all
text_udhr_kor bench/gen/text_udhr_kor.pdf all"

now() { python3 -c 'import time; print(time.time())'; }
: > "$OUT/timings.tsv"
echo "$SET" | while read -r doc file pages; do
  [ -f "$C/$file" ] || { echo "skip $doc (no $C/$file)" >&2; continue; }
  # Best of three, whole process (as the other tools are timed).
  best=
  for _ in 1 2 3; do
    t0=$(now)
    "$B" export "$C/$file" -p "$pages" --to md -o "$OUT/derringer/$doc.md" --images none 2>/dev/null
    t=$(python3 -c "print($(now)-$t0)")
    best=$(python3 -c "print(min(float('$t'), float('${best:-1e9}')))")
  done
  "$B" export "$C/$file" -p "$pages" --to txt -o "$OUT/derringer-txt/$doc.txt" 2>/dev/null
  "$B" export "$C/$file" -p "$pages" --to md --images none --json > "$OUT/derringer/$doc.json"
  printf '%s\t%s\t%s\t%s\n' derringer "$doc" "$pages" "$best" >> "$OUT/timings.tsv"
done

# Speed on whole documents: pages a second matter on long files.
: > "$OUT/speed.tsv"
for file in pdf_reference_1-7.pdf pdf32000_2008.pdf progit.pdf attention.pdf; do
  [ -f "$C/$file" ] || continue
  n=$("$B" info "$C/$file" --json --no-analysis --no-structure | python3 -c 'import json,sys; print(json.load(sys.stdin)["page_count"])')
  best=
  for _ in 1 2 3; do
    t0=$(now)
    "$B" export "$C/$file" --to md -o "$OUT/speed.md" --images none 2>/dev/null
    t=$(python3 -c "print($(now)-$t0)")
    best=$(python3 -c "print(min(float('$t'), float('${best:-1e9}')))")
  done
  printf '%s	%s	%s
' "$file" "$n" "$best" >> "$OUT/speed.tsv"
done
rm -f "$OUT/speed.md"

if [ "$1" = "--run-others" ] && [ -n "$OTHERS" ]; then
  PY=${EVAL_PYTHON:-python3}
  mkdir -p "$OTHERS"
  echo "$SET" | while read -r doc file pages; do
    [ -f "$C/$file" ] || continue
    if command -v pdftotext >/dev/null; then
      mkdir -p "$OTHERS/pdftotext"
      if [ "$pages" = all ]; then r=""; else r="-f ${pages%-*} -l ${pages#*-}"; fi
      t0=$(now)
      # shellcheck disable=SC2086 # $r is two flags or none.
      pdftotext $r "$C/$file" "$OTHERS/pdftotext/$doc.txt"
      printf '%s\t%s\t%s\t%s\n' pdftotext "$doc" "$pages" "$(python3 -c "print($(now)-$t0)")" >> "$OUT/timings.tsv"
    fi
    "$PY" -I scripts/export-eval/others.py "$C/$file" "$pages" "$doc" "$OTHERS" "$OUT/timings.tsv" || true
  done
fi

python3 -I scripts/export-eval/score.py "$OUT" "$GT" "$C" "${OTHERS:-}"
