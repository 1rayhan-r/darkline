#!/bin/sh
# Compare with other Linux PDF readers on the heaviest files (docs/perf.md, "Linux").
#   scripts/compare-linux.sh [runs] [file.pdf ...]
# Engines, one process per run, first page at 144 dpi to PNG: this app's CLI (hayro), Poppler
# (pdftoppm; pdftocairo, the cairo path Evince and zathura draw through), MuPDF (mutool) and
# PDFium ($PDFIUM_BENCH: the engine-bench binary, built from the engine-bench branch).
# Apps, real windows on the current Wayland session (scripts/settle.py): this app, Evince and
# zathura. Point EVINCE, ZATHURA, MUTOOL at binaries to include them; missing ones are skipped.
# Every run starts a new process with warm file caches; medians in ms.
set -eu
cd "$(dirname "$0")/.."
RUNS=${1:-5}
shift || true
FILES=${*:-corpus/map_sf_north.pdf corpus/bench/map_nps_yosemite.pdf corpus/bench/cad_dod_421-80-08_drawings.pdf corpus/bench/scan_300dpi_imageonly.pdf corpus/pdf_reference_1-7.pdf corpus/bench/book_postgresql17_A4.pdf}
CLI=target/release/$(awk '/^\[\[bin\]\]/{b=1} b && /^name/{gsub(/"/,"",$3); print $3; exit}' apps/cli/Cargo.toml)
APP=target/release/reader-desktop
OUT=$(mktemp -d)
have() { [ -n "$1" ] && command -v "${1%% *}" >/dev/null 2>&1; }

# time_ms CMD...: wall time of one run in ms.
time_ms() { python3 -I -c 'import subprocess,sys,time; t=time.perf_counter(); r=subprocess.run(sys.argv[1:],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL); print(f"{(time.perf_counter()-t)*1000:.1f}" if r.returncode==0 else "fail")' "$@"; }
median() { sort -n | awk '{a[NR]=$1} END {if (NR==0) print "-"; else print a[int((NR+1)/2)]}'; }
engine() { # label cmd... ; prints the median of RUNS
  label=$1; shift
  : > "$OUT/t"
  i=0; while [ $i -lt "$RUNS" ]; do time_ms "$@" >> "$OUT/t"; i=$((i + 1)); done
  printf ' | %s' "$(grep -v fail "$OUT/t" | median)"
}

echo "== engines: open + first page at 144 dpi to PNG, one process (median of $RUNS, ms)"
printf 'file | this app (hayro) | Poppler pdftoppm | Poppler pdftocairo | MuPDF mutool | PDFium\n'
[ "${APPS_ONLY:-0}" = 1 ] && FILES_ENGINES= || FILES_ENGINES=$FILES
for f in $FILES_ENGINES; do
  [ -f "$f" ] || continue
  printf '%s' "$(basename "$f")"
  engine app "$CLI" render "$f" -p 1 --dpi 144 -o "$OUT/a.png"
  if have pdftoppm; then engine poppler pdftoppm -r 144 -f 1 -l 1 -png "$f" "$OUT/p"; else printf ' | -'; fi
  if have pdftocairo; then engine cairo pdftocairo -r 144 -f 1 -l 1 -png "$f" "$OUT/c"; else printf ' | -'; fi
  if have "${MUTOOL:-}"; then engine mupdf $MUTOOL draw -q -r 144 -o "$OUT/m.png" "$f" 1; else printf ' | -'; fi
  if have "${PDFIUM_BENCH:-}"; then engine pdfium $PDFIUM_BENCH render pdfium "$f" --pages 0 --scales 2; else printf ' | -'; fi
  echo
done

echo "== apps: exec to first frame / to the first view fully drawn (median of $RUNS, ms)"
app() { # label cmd...
  label=$1; shift
  : > "$OUT/s"
  i=0; while [ $i -lt "$RUNS" ]; do scripts/settle.py --timeout 20 -- "$@" >> "$OUT/s"; i=$((i + 1)); done
  first=$(python3 -I -c 'import json,sys; [print(json.loads(l)["first_ms"]) for l in open(sys.argv[1]) if json.loads(l)["first_ms"] is not None]' "$OUT/s" | median)
  settled=$(python3 -I -c 'import json,sys; [print(json.loads(l)["settled_ms"]) for l in open(sys.argv[1]) if json.loads(l)["settled_ms"] is not None]' "$OUT/s" | median)
  printf ' | %s / %s' "$first" "$settled"
}
printf 'file | this app | Evince | zathura\n'
for f in $FILES; do
  [ -f "$f" ] || continue
  printf '%s' "$(basename "$f")"
  RUNE_DIRS_ROOT="$OUT/dirs" app app "$APP" "$f"
  if have "${EVINCE:-}"; then app evince $EVINCE "$f"; else printf ' | -'; fi
  if have "${ZATHURA:-}"; then app zathura $ZATHURA "$f"; else printf ' | -'; fi
  echo
done
rm -rf "$OUT"
