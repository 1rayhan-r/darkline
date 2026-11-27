# Performance

Reproduce with `scripts/perf.sh [runs]` (release build, corpus from `scripts/fetch-corpus.sh`
plus the engine benchmark's files in `corpus/bench/`). No regression without saying so here.

**Machine:** Apple M5 Max (18 cores), 48 GB, macOS 26.7, built-in Retina display at 2x.
**Caveat:** every run shared the machine with other agents' builds (load average 8–12), so
absolute numbers are noisy and pessimistic; compare medians from one session.

## Against the bar

The bar, as adjusted by the engine benchmark (`docs/engine-benchmark.md` on `engine-bench`):

| Bar | Status (2026-11-27) |
|---|---|
| Normal documents: first page ≤ 50 ms after open | **met**: 51–58 ms after open, which includes the window's first layout; the renders themselves are done before it |
| Heavy files: usable first image ≤ 200 ms, full quality ≤ 1 s | **met**: maps 140–153 ms process age to the first image, sharp tiles follow |
| Heavy-page zoom: scaled placeholder at once | **met**: old-zoom tiles and the page preview stay up until new tiles land |
| Heavy-page zoom: sharp ≤ 100 ms | **not yet**: maps 215–260 ms in the app (one interpretation at the new scale, ~60 ms on a quiet machine, plus contention); text and CAD 40–50 ms |
| Smooth 120 Hz scrolling | **met** headless (frame CPU p99 4 ms); not yet traced in a real window |
| Explicit memory cap | **met**: caches have byte budgets, drawing has a budget, streams a decode cap (`docs/decisions.md`, "Limits") |
| Fidelity: SSIM ≥ 0.95 vs PDFium, the rest reviewed by eye | **met** on the pages checked (0.954–0.997; one generated page at 0.912 reviewed) |
| Search, 10k+ pages warm: first hit ≤ 10 ms, all ≤ 100 ms, a keystroke ≤ 16 ms | **met** in the core (linux, 17,150-page Arm manual): 0.24 ms, 1.5–2.9 ms, 1.3–2.9 ms; not yet wired into the app |
| Search cold: first hit near the current page ≤ 50 ms, index built in the background | **met** in the core: 2.5 ms when the current page has a hit, 22–49 ms for words hundreds of pages away; whole Arm manual 0.7–0.8 s on 16 threads (PDFium page by page: 15.9 s) |

## Open to first page (windowed app, median of 5)

"First page" is when the top page on screen has its preview, or all its on-screen tiles, in
the view. "Process age" counts from exec: Rune takes about 35 ms to `init` and 45 ms more to
the first frame, so ~80 ms is the floor today.

| File | Open (ms) | First page after open (ms) | Process age at first page (ms) |
|---|---:|---:|---:|
| attention.pdf (paper) | 0.2 | 52 | 88 |
| progit.pdf (501-page book) | 0.2 | 51 | 86 |
| pdf_reference_1-7.pdf (1310 pages) | 1.4 | 53 | 88 |
| scan_harryallen.pdf (scan) | 1.4 | 58 | 89 |
| map_sf_north.pdf (USGS map) | 0.4 | 118 | 153 |
| map_nps_yosemite.pdf (map) | 0.4 | 108 | 140 |
| cad_dod_421-80-08 (CAD set) | 0.4 | 57 | 94 |

Before the display lists the scan took 228 ms and the USGS map 369 ms after open.

## Tiles at high zoom: direct vs display list (`tile_bench` example, one thread)

| File | Direct, per tile | Display list: first tile (records the page) | Then, per tile | List size |
|---|---:|---:|---:|---:|
| USGS map, 8x | 49 ms | 61 ms | 2.7–3.9 ms | 126 MB |
| Yosemite map, 8x | 62–64 ms | 65 ms | 1.7–1.9 ms | 101 MB |
| CAD sheet, 8x | 2.2–2.9 ms | 19 ms | 0.3–0.4 ms | 88 MB |
| Scan page, 6x | 52–54 ms | 52 ms | 0.8–0.9 ms | 17 MB |
| Paper, 8x | 0.5–0.7 ms | 0.9 ms | 0.1–0.3 ms | 9 MB |

Tiles from a list are pixel-identical to direct tiles (0 differing pixels in every case).

**After a zoom in the app** (headless, renders not awaited, 35 on-screen tiles, three runs):
USGS map all sharp in 239–261 ms, Yosemite 215–224 ms, the paper 40–52 ms.

## Rendering whole pages

| What | Time |
|---|---|
| Paper, whole page at 2x | 9–14 ms |
| USGS map, whole page at 2x | 200–310 ms single-threaded, 150–230 ms with 8 raster threads (busy machine; the benchmark measured 106 ms idle) |
| USGS map preview (530x640) | ~110 ms idle, up to 270 ms under load |

## Robustness and limits (`tests/robustness.rs`)

| File (from the benchmark's broken set) | Before | Now |
|---|---|---|
| 200 MB flate bomb (400 KB file) | 3.0 GB, 9.6 s | 311 MB, 0.3–0.7 s, flagged `truncated` |
| 2M x 2M image | rendered | refused at the budget, 8 MB |
| Document with no readable pages | `page_out_of_range` | `invalid_pdf` |
| The other 10 | open, render, extract | same |

A render cancelled mid-page stops within milliseconds (`cancel_stops_a_render_mid_page`).

## OCR (2026-11-27)

One page per process (`ossuary ocr FILE -p N --json`, the `ms` field: render at 300 dpi plus
recognition), Apple Vision unless noted, load average ~11:

| Page | Words | Time |
|---|---:|---:|
| 300 dpi scan (`scan_300dpi_imageonly.pdf`), body pages 12–15 | 354–432 | 654–774 ms |
| same, `--fast` | 353–391 | 404–478 ms |
| same, PP-OCRv6 small (`--engine paddle`) | 354 | 1,302 ms |
| same, PP-OCR `--fast` | 354 | 324 ms |
| Phone photo of menu boards (`photo_menu.pdf`, 3000 px) | 221 | 594 ms (PP-OCR: 217 words, 1,303 ms) |
| arXiv figure (attention.pdf p. 3, raster diagram) | 42 | 401 ms |
| arXiv figures (attention p. 4; GQA paper p. 1, p. 2) | 16–18 | 273–409 ms |
| Whole 40-page scan, `text --ocr auto` (4 pages at a time) | 4,452 | 7.0 s |

In the app, windowed: the scan's first page still shows at 90–122 ms process age (OCR doesn't
delay it) and is recognised by 320–390 ms; the arXiv paper's figure page by 410–475 ms. In a
headless run a visible scan page is recognised in about 0.5 s after it is shown,
its neighbours follow; text pages cost nothing (no regions). Recognition runs on one
background worker, so it never blocks scrolling or tiles.

## Search (2026-11-27, linux)

`cargo run --release -p reader-core --example search_bench -- FILE START QUERY...` (cold: a fresh
document with no index; warm: index built, median of 7; times to the first hit and to the whole
document, searching forward from page START). **Machine:** Ryzen 9 9950X3D (16 cores / 32
threads), 121 GB, Ubuntu, load average 10–15 from other agents' builds; 16 search threads.
Includes the shared font cache in text extraction (cold times were ~40% longer before it).

| File | Pages | Cold: first hit / all | Warm: first hit / all | Typing "register" (per key) | Index | B/char |
|---|---:|---|---|---|---:|---:|
| Arm ARM (arm_ddi0487_md) | 17,150 | 2.5 ms / 690–800 ms | 0.24 ms / 1.5 ms ("register", 56,368 hits) | 1.3–2.9 ms | 34.2 MB | 1.10 |
| US Code title 42 | 9,277 | 2.5–4.5 ms / 810 ms | 0.3 ms / 2.9 ms ("the", 545 k hits) | 2.0–2.2 ms ("the") | 56.6 MB | 1.07 |
| Intel SDM combined | 5,057 | 1.4 ms / 165 ms | 0.3 ms / 1.1 ms ("the") | 0.8–1.1 ms ("the") | 13.9 MB | 1.18 |
| PDF reference 1.7 | 1,310 | 1.5 ms / 51 ms | 0.3 ms / 0.5 ms ("the") | 0.3–0.4 ms | 2.6 MB | 1.10 |
| Synthetic, 50k pages | 50,000 | 0.9 ms / 96 ms | 0.3 ms / 3.1 ms ("the", a hit on every page) | 2.8–3.0 ms | 8.0 MB | 2.41 ¹ |
| Japanese white paper (soumu) | 307 | 12 ms / 44 ms | 0.25 ms / 0.3 ms | | 1.0 MB | 2.49 |

¹ Tiny pages: the 96-byte per-page overhead dominates.

- **Arm ARM, more:** rarer words cold from page 8,000: first hit 22–49 ms (the nearest hit is
  hundreds of pages on; hits are delivered in page order). Warm: "e" (3.0 M hits) 2.3 ms;
  case-sensitive 1.1 ms, whole word 1.5 ms, diacritic-insensitive 1.5 ms; regex
  `reg(ister)?s? [A-Z]{2,}\d` 19 ms, `\b0x[0-9a-f]{4,}\b` 1.4 ms. Typing narrows: "regis" onwards
  searches 12,011 of 17,150 pages. Typing on a cold document: first key 675 ms (it extracts
  everything), each later key 1.5–4 ms with first hits in 0.3–0.4 ms.
- **Cancellation:** a cold search returns 0.8–1.7 ms after `cancel` (up to 7 ms on the Japanese
  file's heavy pages).
- **Showing hits:** `resolve_matches` for a page with 15 hits: 10 µs with its text layer cached,
  1.2 ms when it has to be built.
- **Saved index:** saving takes 1–26 ms; loading the Arm manual's (33 MB) 20 ms, US Code's
  (56 MB) 38 ms, after which the first search is warm (0 pages interpreted).
- **Memory, Arm ARM:** the index holds 34 MB. Live heap after a cold full search is 158 MB, of
  which 124 MB is hayro's resolved pages, the same with no index at all (budget 0). Before
  text extraction used detached pages it was 855 MB, ~700 MB of it decoded content streams. RSS
  after the search is 331–386 MB (the 129 MB file is memory-mapped, so its touched pages count);
  before trimming glibc's arenas it was 482 MB. Over the budget (budget 0) a query re-extracts
  everything: 530 ms.

**Against other engines on the same files** (one process each; PDFium 160.0.8179 from
bblanchon/pdfium-binaries through `examples/pdfium_search.rs`, which searches page by page on
one thread from the start page as Chrome's viewer does; Poppler, the engine of Evince and
Okular, timed as `pdftotext` over the whole file, a lower bound for its search):

| File | PDFium: first hit / all, RSS | Poppler pdftotext | Ours cold, 16 threads / 1 thread | Ours warm |
|---|---|---:|---|---:|
| Arm ARM, "register" | 7 ms / 15.9 s, 648 MB | 27.8 s, 458 MB | 0.69–0.8 s / 16.0 s ² | 1.5 ms |
| US Code 42, "register" | 11 ms / 8.4 s, 66 MB | | 0.81 s | 2.9 ms ("the") |
| Intel SDM, "register" | 13 ms / 2.7 s, 82 MB | 2.9 s, 89 MB | 0.17 s / 3.9 s ² | 1.1 ms |
| PDF reference, "register" | 28 ms / 0.89 s, 49 MB | | 0.05 s | 0.5 ms |

² One thread, measured before the shared font cache landed (about 40% slower than now).

Preview, Acrobat and Chrome themselves were not measured (no GUI automation on this machine);
Chrome's search runs on PDFium page by page, so the PDFium column is its floor.

## Scrolling (headless)

The 1310-page spec at fit width (218%), 2x, scrolled at 4,200 pt/s for 2 s with 120 Hz wheel
events, renders not awaited: frame CPU p50 0.11 ms, p95 2.0 ms, p99 4.0 ms, max 10.4 ms; 1 of 259
frames over the 8.33 ms budget. Headless frame CPU leaves out GPU upload and presentation.

## Memory

- Budgets: rendered pixels 256 MB, display lists 256 MB, text pages 48 per document, text
  index 128 MiB per document, decoded stream 512 MiB, drawing 8 M units per render.
- Windowed, at rest, physical footprint: 222 MB (1310-page spec), 239 MB (paper at 189%),
  397 MB (USGS map; its display list alone is 126 MB). Peaks 416–640 MB while the first view
  renders on eight workers.
- Every shown tile exists up to four times: the core cache, the `Pixels` buffer, Rune's
  CPU-side image atlas and the GPU texture (`docs/rune-gaps.md`).

## CLI cold start (median of 5)

| Command | Time |
|---|---:|
| `ossuary info attention.pdf --json` | 18 ms |
| `ossuary info pdf_reference_1-7.pdf --json` (1310 pages analysed) | 249 ms |
| `ossuary text pdf_reference_1-7.pdf -p 1-50 --json` | 38 ms |
| `ossuary search pdf_reference_1-7.pdf cross-reference --json` | 249 ms |
| `ossuary render map_sf_north.pdf --scale 1` | 169 ms |

## Correctness checks that are also perf guards

- `tests/tiles_match.rs`: tiles (now from display lists) equal a whole-page render pixel for
  pixel, across worker threads.
- `tests/text_accuracy.rs`, `tests/robustness.rs`, and the opt-in `tests/oracle_pdfium.rs`.

## Next

- Heavy-page zoom ≤ 100 ms: replay the previous scale's list immediately as a sharp placeholder
  while the exact list records; compact list paths (f32 points) to shrink 90–126 MB lists.
- Record soft masks as nested lists so masked pages get display lists too.
- Drop the extra CPU copies of shown tiles (needs Rune support).
