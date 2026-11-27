#!/bin/sh
# Time every CLI command on the corpus (docs/cli.md, "Speed"). Needs hyperfine and corpus/.
#
#   scripts/cli-bench.sh            # builds the perf profile, prints a Markdown table
#
# The binary's name is read from apps/cli/Cargo.toml (AGENTS.md: the name is spelled there only).
set -e
cd "$(dirname "$0")/.."
NAME=$(awk '/\[\[bin\]\]/{f=1} f&&/^name/{gsub(/[" ]/,"",$0); split($0,a,"="); print a[2]; exit}' apps/cli/Cargo.toml)
cargo build -q -j 16 -p reader-cli --profile perf
B=$PWD/target/perf/$NAME
C=$PWD/corpus
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
REF=$C/pdf_reference_1-7.pdf
BOOK=$C/bench/book_postgresql17_A4.pdf
MAP=$C/map_sf_north.pdf
SCAN=$C/bench/scan_300dpi_imageonly.pdf
ATT=$C/attention.pdf
"$B" stamp "$ATT" -t X -p 1 -o "$T/att2.pdf" -q
"$B" split "$REF" --every 500 -o "$T/ref-{n}.pdf" -q

hf() { # runs name command...
  runs=$1; shift
  name=$1; shift
  hyperfine -N -i -w 1 -r "$runs" --output=null --export-json "$T/r.json" "$*" >/dev/null 2>&1 || { echo "| $name | failed |"; return; }
  python3 -c "import json,sys;r=json.load(open(sys.argv[1]))['results'][0];print('| %s | %.1f ms | %.1f |' % (sys.argv[2], r['mean']*1000, r['stddev']*1000))" "$T/r.json" "$name"
}

echo "| Command | Mean | σ (ms) |"
echo "|---|---:|---:|"
hf 50 "--version" "$B" --version
hf 50 "info f1040.pdf --no-analysis --no-structure" "$B" info "$C/f1040.pdf" --no-analysis --no-structure --json
hf 50 "info f1040.pdf (2 pages, full)" "$B" info "$C/f1040.pdf" --json
hf 20 "info attention.pdf (15 pages, full)" "$B" info "$ATT" --json
hf 5 "info pdf_reference (1310 pages, full)" "$B" info "$REF" --json
hf 10 "info pdf_reference --no-analysis" "$B" info "$REF" --no-analysis --json
hf 3 "text pdf_reference (1310 pages)" "$B" text "$REF"
hf 3 "text book_postgresql (3120 pages)" "$B" text "$BOOK"
hf 3 "text pdf_reference --format markdown" "$B" text "$REF" --format markdown
hf 3 "text pdf_reference --layout" "$B" text "$REF" --layout
hf 3 "words pdf_reference --json" "$B" words "$REF" --json
hf 3 "search pdf_reference 'cross-reference'" "$B" search "$REF" cross-reference --json
hf 3 "grep -i 'xref' over 3 files (4,100 pages)" "$B" grep -i xref "$REF" "$BOOK" "$ATT"
hf 5 "fonts pdf_reference" "$B" fonts "$REF" --json
hf 3 "images pdf_reference (placements)" "$B" images "$REF" --json
hf 5 "images --no-placements pdf_reference" "$B" images "$REF" --no-placements --json
hf 5 "annotations pdf_reference" "$B" annotations "$REF" --json
hf 5 "links pdf_reference" "$B" links "$REF" --json
hf 10 "outline pdf_reference" "$B" outline "$REF" --json
hf 10 "forms f1040" "$B" forms "$C/f1040.pdf" --json
hf 10 "layers map_sf_north" "$B" layers "$MAP" --json
hf 5 "render map_sf_north p1 at 2x (PNG)" "$B" render "$MAP" -p 1 -o "$T/m.png"
hf 5 "render attention, 15 pages at 2x" "$B" render "$ATT" -o "$T/a-{page}.png"
hf 3 "render pdf_reference contact sheet (1310 thumbs)" "$B" render "$REF" --sheet "$T/s.jpg" --thumbnail 96 --columns 40
hf 3 "ocr scan p1 (PP-OCR / Vision)" "$B" ocr "$SCAN" -p 1 --json
hf 5 "diff attention vs stamped" "$B" diff "$ATT" "$T/att2.pdf" --json
hf 3 "textdiff pdf_reference vs itself" "$B" textdiff "$REF" "$REF" --json
hf 3 "split pdf_reference --every 1 (1310 files)" "$B" split "$REF" --every 1 -o "$T/p-{n}.pdf" -q
hf 3 "split pdf_reference --every 100" "$B" split "$REF" --every 100 -o "$T/q-{n}.pdf" -q
hf 3 "merge 3 parts back (1310 pages)" "$B" merge "$T/ref-1.pdf" "$T/ref-2.pdf" "$T/ref-3.pdf" -o "$T/m.pdf" -q
hf 3 "pages pdf_reference --reverse" "$B" pages "$REF" --reverse -o "$T/r.pdf" -q
hf 3 "rotate pdf_reference all pages" "$B" rotate "$REF" -o "$T/r2.pdf" -q
hf 3 "compress pdf_reference (lossless)" "$B" compress "$REF" -o "$T/c.pdf" -q --force
hf 3 "compress scan --images (150 dpi, q75)" "$B" compress "$SCAN" --images -o "$T/c2.pdf" -q --force
hf 3 "encrypt pdf_reference (AES-256)" "$B" encrypt "$REF" --user-password x -o "$T/e.pdf" -q
hf 3 "stamp pdf_reference all pages" "$B" stamp "$REF" -t DRAFT --diagonal -o "$T/st.pdf" -q
hf 3 "number pdf_reference --bates" "$B" number "$REF" --bates X- -o "$T/n.pdf" -q
hf 3 "redact pdf_reference --text PDF (all pages)" "$B" redact "$REF" --text PDF -o "$T/red.pdf" -q --allow-incomplete
hf 3 "metadata set pdf_reference" "$B" metadata set "$REF" --title T -o "$T/md.pdf" -q
python3 - "$B" "$C/f1040.pdf" "$T" <<'EOF'
import json, subprocess, sys, time
b, f, t = sys.argv[1], sys.argv[2], sys.argv[3]
jobs = "".join(json.dumps({"id": i, "args": ["info", f, "--no-analysis"]}) + "\n" for i in range(200))
t0 = time.time(); subprocess.run([b, "batch"], input=jobs.encode(), stdout=subprocess.DEVNULL, check=True); batch = time.time() - t0
t0 = time.time()
for i in range(200):
    subprocess.run([b, "info", f, "--no-analysis", "--json"], stdout=subprocess.DEVNULL, check=True)
procs = time.time() - t0
print("| batch: 200 x info f1040 in one process | %.1f ms | |" % (batch * 1000))
print("| the same as 200 processes | %.1f ms | |" % (procs * 1000))
EOF
