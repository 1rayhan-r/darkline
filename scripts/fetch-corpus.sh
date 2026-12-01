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

# Everyday documents (the benchmarks' fidelity set), each with its licence: what
# crates/export/tests/it/furniture.rs reads beside the files above.
mkdir -p corpus/fidelity
fetch fidelity/invoice-aws.pdf https://raw.githubusercontent.com/invoice-x/invoice2data/master/tests/compare/AmazonWebServices.pdf # MIT
fetch fidelity/invoice-coolblue-nl.pdf https://raw.githubusercontent.com/invoice-x/invoice2data/master/tests/compare/coolblue1.pdf # MIT
fetch fidelity/invoice-de-rabatte.pdf https://raw.githubusercontent.com/ZUGFeRD/corpus/master/XML-Rechnung/FX/EN16931_Rabatte.pdf # Apache-2.0
fetch fidelity/utility-statement-de.pdf https://raw.githubusercontent.com/ZUGFeRD/corpus/master/XML-Rechnung/FX/EN16931_Betriebskostenabrechnung.pdf # Apache-2.0
fetch fidelity/bank-statement-1.pdf https://raw.githubusercontent.com/bankstatemently/bank-statement-parsing-benchmark/main/datasets/basic/bsb-002/bsb-002-statement.pdf # MIT
fetch fidelity/bank-statement-2.pdf https://raw.githubusercontent.com/bankstatemently/bank-statement-parsing-benchmark/main/datasets/basic/bsb-004/bsb-004-statement.pdf # MIT
fetch fidelity/cv.pdf https://raw.githubusercontent.com/posquit0/Awesome-CV/master/examples/resume.pdf # LPPL-1.3c
fetch fidelity/letter.pdf https://raw.githubusercontent.com/posquit0/Awesome-CV/master/examples/coverletter.pdf # LPPL-1.3c
fetch fidelity/paper-plos.pdf 'https://journals.plos.org/plosone/article/file?id=10.1371%2Fjournal.pone.0311493&type=printable' # CC BY 4.0
fetch fidelity/slides-nasa.pdf 'https://ntrs.nasa.gov/api/citations/20250000528/downloads/Webinar%20presentation_Jan%2023%202025_Final.pdf' # public domain
fetch fidelity/form-w9.pdf https://www.irs.gov/pub/irs-pdf/fw9.pdf # public domain
fetch fidelity/magazine-fullcircle.pdf https://dl.fullcirclemagazine.org/issue231_en.pdf # CC BY-SA 3.0
fetch fidelity/law-de-grundgesetz.pdf https://www.gesetze-im-internet.de/gg/GG.pdf # public domain (UrhG section 5)
fetch fidelity/wikipedia-ar-cairo.pdf 'https://ar.wikipedia.org/api/rest_v1/page/pdf/%D8%A7%D9%84%D9%82%D8%A7%D9%87%D8%B1%D8%A9' # CC BY-SA 4.0
fetch fidelity/report-census.pdf https://www2.census.gov/library/publications/2024/demo/p60-282.pdf # public domain
