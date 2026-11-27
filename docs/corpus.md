# Test corpus

Freely available PDFs in `corpus/` (gitignored). `scripts/fetch-corpus.sh` downloads them.

| File | What it tests | Source | Licence / status |
|---|---|---|---|
| `attention.pdf` | Text-heavy paper (LaTeX), outline, figures | arXiv 1706.03762v7, https://arxiv.org/pdf/1706.03762v7 | arXiv distribution; the paper grants reproduction for scholarly use |
| `pdf_reference_1-7.pdf` | 1310-page spec, large outline | Adobe PDF Reference 1.7, https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/pdfreference1.7old.pdf | Freely published by Adobe |
| `pdf32000_2008.pdf` | 756-page ISO spec | https://opensource.adobe.com/dc-acrobat-sdk-docs/pdfstandards/PDF32000_2008.pdf | Freely published by Adobe |
| `progit.pdf` | 501-page book with a full-bleed cover | Pro Git 2nd ed., https://github.com/progit/progit2/releases/download/2.1.449/progit.pdf | CC BY-NC-SA 3.0 |
| `scan_harryallen.pdf` | Scanned, image-only pages (with an invisible OCR layer on some) | Internet Archive `harryallenunions00bart` (Library of Congress), https://archive.org/download/harryallenunions00bart/harryallenunions00bart.pdf | Public domain (1873) |
| `map_sf_north.pdf` | Vector-heavy map | USGS US Topo, San Francisco North 2021, https://prd-tnm.s3.amazonaws.com/StagedProducts/Maps/USTopo/PDF/CA/CA_San_Francisco_North_20211230_TM_geo.pdf | US Government work, public domain |
| `f1040.pdf` | Form (AcroForm fields) | IRS Form 1040, https://www.irs.gov/pub/irs-pdf/f1040.pdf | US Government work, public domain |
| `udhr_chn.pdf` | CJK (Simplified Chinese) | UDHR, OHCHR, https://www.ohchr.org/sites/default/files/UDHR/Documents/UDHR_Translations/chn.pdf | UN document, free to reproduce |
| `udhr_ar.pdf` | Right-to-left (Arabic) | UDHR booklet, United Nations, https://www.un.org/ar/udhrbook/pdf/udhr_booklet_ar_web.pdf | UN document, free to reproduce |

From the engine benchmark (`corpus/bench/`, copied from the `engine-bench` worktree; sources in its `bench/engines/CORPUS.md`): the broken-file set, generated UDHR text documents with ground truth, CAD sets, the Yosemite map, the PostgreSQL manual, `paper_gqa_2col.pdf` (arXiv 2305.13245v3, CC BY 4.0) and `scan_300dpi_imageonly.pdf` (Internet Archive `orationdelivered00hill`, 1830, public domain; 40 image-only pages, no text layer).

| File | What it tests | Source | Licence |
|---|---|---|---|
| `bench/photo_menu.pdf` | Phone photo (Pixel 8 Pro) of menu boards, made into an image-only PDF (3000 px JPEG) | Wikimedia Commons, "Menu at the counter of The Lido Restaurant, Worthing 2026-08-28.jpg" | CC0 |
