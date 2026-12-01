#!/bin/sh
# Download the test corpus into corpus/ (gitignored): freely published PDFs, each with its source
# and the sha256 of the copy the tests were tuned on. corpus/bench/ and corpus/heavy/ come from the
# engine-bench worktree. Safe to re-run.
set -eu
cd "$(dirname "$0")/.."
mkdir -p corpus
sha() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1
}
failed=""
# fetch NAME SHA256 URL... : the first of the URLs, then the Wayback Machine's copy of the first,
# whose file has that sha256. One that can't be fetched is reported and the rest still are; the
# script fails at the end. Sites refuse some
# clients (ohchr.org answers 403 to Linux and Windows) and replace a file at its URL (the IRS's
# forms each year): the archive's copy is the one the tests were tuned on.
fetch() {
  name=$1
  want=$2
  shift 2
  [ -s "corpus/$name" ] && return 0
  echo "fetching $name"
  for url in "$@" "https://web.archive.org/web/2026id_/$1"; do
    if curl -fsSL -A 'Mozilla/5.0' -o "corpus/$name.part" "$url" && [ "$(sha "corpus/$name.part")" = "$want" ]; then
      mv "corpus/$name.part" "corpus/$name"
      return 0
    fi
  done
  rm -f "corpus/$name.part"
  echo "corpus fetch failed: $name" >&2
  failed="$failed $name"
}
# fetch_ref NAME SHA256 REF: a file kept in this repository under REF (outside its branches, so no
# clone carries it), by git's own access: a private repository's release assets need a token the
# gates don't have. For a copy no URL gives again.
fetch_ref() {
  name=$1
  want=$2
  [ -s "corpus/$name" ] && return 0
  echo "fetching $name"
  if git fetch -q origin "$3" 2>/dev/null && git cat-file blob "FETCH_HEAD:$(basename "$name")" > "corpus/$name.part" && [ "$(sha "corpus/$name.part")" = "$want" ]; then
    mv "corpus/$name.part" "corpus/$name"
    return 0
  fi
  rm -f "corpus/$name.part"
  echo "corpus fetch failed: $name" >&2
  failed="$failed $name"
}
fetch attention.pdf bdfaa68d8984f0dc02beaca527b76f207d99b666d31d1da728ee0728182df697 https://arxiv.org/pdf/1706.03762v7
fetch pdf_reference_1-7.pdf 4aa598e7e2cc88867565fae793db38c140a10ca2b5551dccdb45e2124282ce29 https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.7old.pdf
fetch pdf32000_2008.pdf 9de0ca9e8570d6209e8bd48a355be8eb6ec376acfc3fc3ae97cd8730351417ff https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf
fetch progit.pdf 763ecf202d5cc71895597012d5f5aa2cdd8c147485c3eed87bd299a8ddb11ceb https://github.com/progit/progit2/releases/download/2.1.449/progit.pdf
fetch scan_harryallen.pdf 1cebd92faa0075a3b8ad7a4481f52d0b4077f40ee7518ccbfa4ce69736a29fd0 https://archive.org/download/harryallenunions00bart/harryallenunions00bart.pdf
fetch map_sf_north.pdf 46d26fdd22bdafd9c47b312a94b7bff0c8b288048bacc88c01fea1806ab2a61f https://prd-tnm.s3.amazonaws.com/StagedProducts/Maps/USTopo/PDF/CA/CA_San_Francisco_North_20211230_TM_geo.pdf
fetch f1040.pdf 3d31c226df0d189ced80e039d01cf0f8820c1019681a0f0ca6264de277b7e982 https://www.irs.gov/pub/irs-pdf/f1040.pdf
fetch udhr_chn.pdf 8d54d0e45705b445b83ffec11b04d6c64f5a4da22f02fd6110f4d60d32cb2f7e https://www.ohchr.org/sites/default/files/UDHR/Documents/UDHR_Translations/chn.pdf https://web.archive.org/web/20250523113917id_/https://www.ohchr.org/sites/default/files/UDHR/Documents/UDHR_Translations/chn.pdf
fetch udhr_ar.pdf 00e30b84e5274d0be631edb5fe588754046ca1ac00cf7105eff7f7a7a336caa9 https://www.un.org/ar/udhrbook/pdf/udhr_booklet_ar_web.pdf

# Everyday documents (the benchmarks' fidelity set), each with its licence: what
# crates/export/tests/it/furniture.rs reads beside the files above.
mkdir -p corpus/fidelity
fetch fidelity/invoice-aws.pdf 2e21d50f59a97b8c3778b238d14c9d7d15f74b8d021f819f1d2ede1f5412f81b https://raw.githubusercontent.com/invoice-x/invoice2data/master/tests/compare/AmazonWebServices.pdf # MIT
fetch fidelity/invoice-coolblue-nl.pdf 3932539b71338f0c73d6ade499a2a00cd2f9056c60f5a87b1ef623af095e1607 https://raw.githubusercontent.com/invoice-x/invoice2data/master/tests/compare/coolblue1.pdf # MIT
fetch fidelity/invoice-de-rabatte.pdf cb71ee7de391c4cecd01a799da0ecb3bac74450e627cfecb8127e933fb87edee https://raw.githubusercontent.com/ZUGFeRD/corpus/master/XML-Rechnung/FX/EN16931_Rabatte.pdf # Apache-2.0
fetch fidelity/utility-statement-de.pdf 172abe29f3caad5bb2c51650dff823c858b7879b4d17e4a3afb5cb8e989b1fd8 https://raw.githubusercontent.com/ZUGFeRD/corpus/master/XML-Rechnung/FX/EN16931_Betriebskostenabrechnung.pdf # Apache-2.0
fetch fidelity/bank-statement-1.pdf 3700a073ac1262173cbabbd5667cd3a59e04cf0b14e3a865ae25ce21089ab97d https://raw.githubusercontent.com/bankstatemently/bank-statement-parsing-benchmark/main/datasets/basic/bsb-002/bsb-002-statement.pdf # MIT
fetch fidelity/bank-statement-2.pdf 67a5b862696fc06e675db53867be6fcc71a4ecc13998193e8b45e2cd63371051 https://raw.githubusercontent.com/bankstatemently/bank-statement-parsing-benchmark/main/datasets/basic/bsb-004/bsb-004-statement.pdf # MIT
fetch fidelity/cv.pdf 7e0493f8e79345bf2ec4bf07a3fba8c8c448c6a1fb7521f08c5b69b59a4ac5b5 https://raw.githubusercontent.com/posquit0/Awesome-CV/master/examples/resume.pdf # LPPL-1.3c
fetch fidelity/letter.pdf 9207fd4b49146e9494f4270c3cd32cb3bfa74db66f709ff8c9bce1566859cedd https://raw.githubusercontent.com/posquit0/Awesome-CV/master/examples/coverletter.pdf # LPPL-1.3c
fetch fidelity/paper-plos.pdf 4d9769e0367defbe0a65ce183e2340299e53a899af3e3f2a734c654834504e10 'https://journals.plos.org/plosone/article/file?id=10.1371%2Fjournal.pone.0311493&type=printable' # CC BY 4.0
fetch fidelity/slides-nasa.pdf 49198f08788bdc6800d85eaf50f54919e432f5a06d3ff48dd826d953d8f33939 'https://ntrs.nasa.gov/api/citations/20250000528/downloads/Webinar%20presentation_Jan%2023%202025_Final.pdf' # public domain
fetch fidelity/form-w9.pdf 2d420cbb4123dcf1fb82595b2359cfbb5d81f00b9df9d359fcc7af361d093f53 https://www.irs.gov/pub/irs-pdf/fw9.pdf # public domain
fetch fidelity/magazine-fullcircle.pdf ef7f65d4b0210f1425ef36bc2572af7f6b0ccbd721db9d2a3521c0e5369d2988 https://dl.fullcirclemagazine.org/issue231_en.pdf # CC BY-SA 3.0
fetch fidelity/law-de-grundgesetz.pdf bf6bda4ee99a3f3d260455cadb7941eaaee9dae4518e37f98de4887f18f1ebe2 https://www.gesetze-im-internet.de/gg/GG.pdf # public domain (UrhG section 5)
# Arabic Wikipedia's القاهرة, CC BY-SA 4.0 (its authors and source in the ref's README.md): the REST
# API renders it anew on each request, so the copy the tests were tuned on is kept in the repository.
fetch_ref fidelity/wikipedia-ar-cairo.pdf 5ae1a8b956a88af090df5fbbbbe14d1f5de9bca77e6bd371b74e4a5523374655 refs/corpus/wikipedia-ar-cairo
fetch fidelity/report-census.pdf e6cf145cb10b5d037f5e77fa199d2e558bfe24f76273f385e9767c2eabba1cbf https://www2.census.gov/library/publications/2024/demo/p60-282.pdf # public domain

[ -z "$failed" ] || { echo "not fetched:$failed" >&2; exit 1; }
