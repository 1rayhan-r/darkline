#!/bin/sh
# Download the test corpus into corpus/ (gitignored): freely published PDFs, each with its source
# below. corpus/bench/ and corpus/heavy/ come from the engine-bench worktree. Safe to re-run.
set -eu
cd "$(dirname "$0")/.."
mkdir -p corpus
fetch() {
  [ -s "corpus/$1" ] && return 0
  echo "fetching $1"
  curl -fsSL -A 'Mozilla/5.0' -o "corpus/$1.part" "$2" && mv "corpus/$1.part" "corpus/$1"
}
fetch attention.pdf https://arxiv.org/pdf/1706.03762v7
fetch pdf_reference_1-7.pdf https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.7old.pdf
fetch pdf32000_2008.pdf https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf
fetch progit.pdf https://github.com/progit/progit2/releases/download/2.1.449/progit.pdf
fetch scan_harryallen.pdf https://archive.org/download/harryallenunions00bart/harryallenunions00bart.pdf
fetch map_sf_north.pdf https://prd-tnm.s3.amazonaws.com/StagedProducts/Maps/USTopo/PDF/CA/CA_San_Francisco_North_20211230_TM_geo.pdf
fetch f1040.pdf https://www.irs.gov/pub/irs-pdf/f1040.pdf
fetch udhr_chn.pdf https://www.ohchr.org/sites/default/files/UDHR/Documents/UDHR_Translations/chn.pdf
fetch udhr_ar.pdf https://www.un.org/ar/udhrbook/pdf/udhr_booklet_ar_web.pdf
