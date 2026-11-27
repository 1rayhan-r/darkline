#!/bin/bash
# GPU vs CPU fidelity sweep: one line of JSON per page.
B=target/release/examples/gpu_bench
C=corpus
E=/Users/kmdr/workspace/pdf-reader-engines/bench/engines/corpus
OUT=${1:-/tmp/gpu-fid-all.jsonl}
: > $OUT
run() { f=$1; p=$2; $B fidelity ${GPU_BENCH_FLAGS:-} --scale 2 --pages $p --out /tmp/gpu-fid-all "$f" 2>/dev/null >> $OUT || echo "{\"file\":\"$f\",\"error\":true}" >> $OUT; }
run $C/attention.pdf 1-15
run $C/f1040.pdf 1-2
run $C/udhr_chn.pdf 1-3
run $C/udhr_ar.pdf 1-3
run $C/scan_harryallen.pdf 1-3
run $C/progit.pdf 1,10,100
run $C/pdf32000_2008.pdf 1,50
run $C/pdf_reference_1-7.pdf 1,100
run $C/map_sf_north.pdf 1
run $C/bench/cad_dod_421-80-08_drawings.pdf 1-3
run $C/bench/cad_nps_floorplans.pdf 1-3
run $C/bench/map_nps_yosemite.pdf 1
run $C/bench/paper_gqa_2col.pdf 1-3
run $C/bench/photo_menu.pdf 1
run $C/bench/scan_300dpi_imageonly.pdf 1-2
run $C/bench/book_postgresql17_A4.pdf 1,100
for f in $C/bench/gen/*.pdf; do run $f 1; done
for f in $E/dl/pdfjs_*.pdf $E/form_irs_fw4.pdf; do run $f 1; done
