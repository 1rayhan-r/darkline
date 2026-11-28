# Performance

Reproduce with `bench/run.py` (method, statistics, the heavy corpus and the comparison with other
readers are in `docs/benchmarks.md`); `scripts/perf.sh` is the older quick check. Check a change
with `bench/run.py --compare bench/baseline.json out/bench/latest.json`. No regression without
saying so here.

**Machine:** Apple M5 Max (18 cores), 48 GB, macOS 26.7.1; the window opens on an external 5K
display at 2x and 60 Hz. Measured in quiet windows (`/tmp/reader-bench.lock`, 75-87% idle CPU);
the machine never gets quieter than about four busy cores.

**Corrected 2026-11-27** by the benchmark harness. The earlier numbers here timed the moment a
page's pixels entered the app's state, on a machine at load 8-12; the harness times the frame that
shows the page reaching the screen (Metal's present time, or the window server's first sight of
the window when the page is ready before the window is), in quiet windows.

## Where we stand

The only measure is how we compare: against the other readers on the same files (the
scoreboard in `docs/benchmarks.md`: better or worse, and by how much), and against our own
previous runs (`bench/run.py --compare bench/baseline.json out/bench/latest.json`, which flags
regressions beyond noise). There are no fixed targets.

## Open to first page (windowed app, median of 11, `bench/run.py --suite startup`)

"On screen" is when the frame showing the page reached the screen (see `docs/benchmarks.md`);
"ready" is the old metric, the page's pixels in the app's state. Process age counts from exec.
Rune puts an empty window on screen at 93 ms (its first frame is encoded at 75 ms).

| File | Open, core (ms) | Ready, process age | **On screen, process age** | On screen after open |
|---|---:|---:|---:|---:|
| attention.pdf (paper) | 0.16 | 99 | **116** | 78 |
| progit.pdf (501-page book) | 1.1 | 101 | **116** | 78 |
| pdf_reference_1-7.pdf (1310 pages) | 9.2 | 98 | **113** | 71 |
| PostgreSQL manual (3,120 pages) | 5.9 | 96 | **111** | 72 |
| scan_harryallen.pdf (scan) | 0.18 | 109 | **121** | 79 |
| map_nps_yosemite.pdf (map) | 0.11 | 149 | **173** (sharp 200) | 128 |

Previously reported here: 86-94 ms process age for the text documents and the scan, 140-153 ms
for the maps (the "ready" metric, under load). The USGS map and the CAD set: see
`docs/benchmarks.md` (re-measured in a quiet window).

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

## OCR (2026-11-27; re-measured in a quiet window: 683 ms median, p95 830 ms; `--fast` 401 ms)

One page per process (`derringer ocr FILE -p N --json`, the `ms` field: render at 300 dpi plus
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


## Compare (2026-11-28, linux)

`cargo run --release -p reader-core --example compare_bench -- budget A B RUNS [VIEW]`: fresh
documents each run, medians; `pair IN N A B` makes the pairs with our own ops (a word changed in
place, a line stamped, a page deleted, one moved). Ryzen 9 9950X3D, 16 workers, load average
8–11 from other agents. Each pair gives exactly its four edits.

| Pair | Pages | First region | Text | Everything | Beyond both documents |
|---|---:|---:|---:|---:|---:|
| progit, edited | 501 | 38.5 ms | 38.5 ms | 58.9 ms (3 pairs by pixels) | +0 MB |
| PDF reference's first 1,000 pages, edited | 1,000 / 999 | 86.6 ms | 86.6 ms | 89.3 ms | +0 MB |
| Arm manual, edited | 17,150 / 17,149 | 1,434 ms | 1,434 ms | 1,439 ms | +85–106 MB |
| Arm manual, view at page 10,290 | | 1,425 ms | 1,428 ms | 1,432 ms | |

- **Where the time goes:** extracting both documents' text is most of it (Arm: 1,370–1,450 ms
  of 1,430; 1,000 pages: 79 of 87), the line alignment of a million lines a side 50–55 ms, the
  words of the changed hunks and the moves under 5 ms. The first region comes once the whole
  documents are aligned, so for a document this size first results and everything are close; the
  view's region is delivered first.
- **Memory:** the comparison's own (the second comparison of the same two documents, peak reset;
  `beyond both documents`) is 16 bytes a line, 62 MB for the Arm pair on one worker; with 16
  workers 85–106 MB, the rest being 16 pages interpreted at once. Reading every page of both
  documents grows the process to ~1.1 GB, as `derringer text` (860 MB for one) and the old
  `textdiff` (1.5 GB) do. The patience diff of a million hashed lines takes 34 ms and 6 MB
  (`compare_bench patience`).
- **The CLI:** `derringer diff A B --json` on the progit pair 0.04 s (100 MB); the 1,310-page
  reference against itself 0.18 s; both outputs byte for byte the same each run.
- **The rewritten-block threshold** (`compare_bench rewritten`, five corpus books, 1,977 pairs
  of 6-line paragraphs; share of both sides' words the word diff leaves unmatched):

  | Pair | Median | 95th | 99th | Max |
  |---|---:|---:|---:|---:|
  | Unrelated paragraphs (min 0.68, 1st percentile 0.82) | 0.92 | | | |
  | 10% of the words edited | 0.06 | 0.08 | 0.09 | 0.11 |
  | 30% edited | 0.18 | 0.22 | 0.24 | 0.26 |
  | 40% edited | 0.23 | 0.28 | 0.29 | 0.34 |
  | 50% edited | 0.29 | 0.34 | 0.36 | 0.39 |

  [`REWRITTEN`] = 0.4: above every edit of up to half the words, well below unrelated text.
## Export (2026-11-28, linux; `scripts/export-eval.sh`, `docs/export.md`)

Markdown, whole process, best of three: pdf_reference 1,310 pages 0.58 s (0.44 ms a page),
pdf32000 756 pages 0.27 s (0.36), progit 501 pages 0.10 s (0.20); 0.38 ms a page over the four
(target ≤ 2 ms). Each page is read once with styles, in parallel (the reading is the outline
generator's: glyph outlines measured for ink), then one pass over the document in order. On one
thread (`--threads 1`) pdf_reference takes 3.75 s (2.9 ms a page): reading 3.1 s, the document
pass 0.14 s, the structure tree 0.15 s. Peak memory for pdf_reference: 154 MB on one thread, 289
MB on 16 (`text` takes 64 MB on one thread; the rest is the pages' blocks and each thread's
parsed fonts).

What the export's additions cost the rest (hyperfine, 10 runs, against a `main` build with the
same text code, same machine):

| | main | export | |
|---|---|---|---|
| `text pdf_reference --json` (text extraction) | 63.1 ms | 62.9 ms | unchanged |
| `outline generate pdf_reference --from headings` (reads styles, now with fonts and rules) | 317.8 ms | 317.7 ms | unchanged; outlines byte-identical on attention, progit, pdf_reference, pdf32000 |
| `render attention --dpi 144` | 75.5 ms | 73.3 ms | unchanged (the vendored `font_dict` is an `Arc` clone per `Tf`) |
| `render map_sf_north --dpi 36` | 119.4 ms | 103.8 ms | noise |
| `text pdf_reference` (plain) | 63 ms | 68–80 ms | +11–17 ms: it now joins the 4,076 words broken at line ends (pages without one skip it) |

`TextChar` is still 44 bytes (its style index fits in the padding); `PageContent` gains two
`Vec`s, filled only by `content_styled`.

## Scrolling (real window, `bench/run.py --suite scroll`)

The same fling (4,200 pt/s for 2 s, 120 Hz wheel events) replayed in a real window
(`--window-script`), timed by Metal's present times on the 60 Hz display: the 1310-page spec drops
7 frames per run (present interval p50 16.7 ms, p95 and p99 33.3 ms), the 3,120-page manual 6;
frame CPU p50 1.2-1.4 ms, p95 7.1 ms. The headless run (frame CPU p99 4 ms, 1 of 259 frames over
8.33 ms) left out GPU upload and presentation, which is where the drops are.

## Page layouts (2026-11-27, macbook-m4, 120 Hz, quiet; the layout replay)

One replay per run in a real window (`--window-script`, trace off, `READER_FRAMES`): ⌃⌘2, ⌃⌘3,
⌘− twice (1 → 2 → 4 → 8 → 16 per row), a 2 s fling down and one up in the 16-grid (4,200 pt/s,
120 Hz trackpad events), ⌘+ three times and ⌃⌘1 back. Frame CPU is update + encode; two quiet runs
of three (the third ran at load 3.6 and was slower).

| | 1310-page spec | 17,150-page Arm manual |
|---|---|---|
| Switching, 4 steps down | p50 0.3, p99 3.6-4.4 ms; 1 frame over 8.33 ms (11 ms) | p50 0.3, p99 3.9-5.0 ms; 1 over (12 ms) |
| Switching, 4 steps up | p50 0.1-0.3, p99 2.1 ms; 1 over (10-12 ms) | p50 0.1, p99 3.3 ms; 1 over (10 ms) |
| 16-grid, fling into new pages | p95 3.4 ms, max 4.4 ms; 1 dropped of 240 (it reaches the end and pulls: was 7 frames at 12-19 ms, link lookups on the index pages) | p95 3.6 ms, max 4.1 ms; 9 dropped |
| 16-grid, fling back | max 2.3 ms; none dropped | max 2.5 ms; none dropped |

- **Grid pages are previews made at the grid's own scale** (about 90x115 px a page at 16 per
  row on a 2x display), no sharp tiles and no GPU scenes; at most 12 become pixels a frame, the
  rest the next (24 a frame dropped 40-60 frames of a fling into new pages; making them is where
  the drops were, not frame CPU). Grid pages get no text prefetch or OCR.
- **Memory** (physical footprint; eight flings from page 2,000 through to the end of the Arm
  manual, 15,000 pages, then at rest):

  | | 16-grid peak | 16-grid at rest after | one per row peak | at rest after |
  |---|---|---|---|---|
  | macbook-m4, before (`main` 55ac1ed) | 1,532 MB | 1,163 MB | 1,269 MB | 898 MB |
  | macbook-m4, after | 1,065 MB (754-890 MB past the first second) | 559 MB (494 MB before it) | 1,269 MB | 892 MB |
  | macbook-m5, before / after | 1,788 / 990 MB | 1,588 / 598 MB | | |

  Where the grid's memory went (macbook-m5, at rest after the flings): rendered previews 256 MB
  (3,444, at the renderer's budget) now 38-50 MB (the grid's budget is twice its planned
  previews: the pages on screen and a screen either side); decoded content streams ~200 MB
  (every rendered page kept its own, on the shared page) now two per render cache; the link
  cache, one entry per page the pointer crossed, now at most 64 pages (not measured apart; most
  of why `main` on macbook-m5 rests higher); shown bitmaps 17-18 MB
  (about 240); display lists none (the grid draws previews). Freed memory the allocator keeps
  accounts for most of the rest (inferred from the footprint falling more than the caches did).
  One per row keeps its 256 MB display-list budget, unchanged.
- **Links**: a page's links (its named destinations resolved) for the spec's index pages, 420
  links: 22 ms, now 4.9 ms (the name tree read once a pass and searched by halving); pointer
  moves don't read them while the view scrolls.
- **Startup** unchanged (one per row is the default and reads no layout hints): first page
  32.8-36.2 ms after open against `main`'s 33.4-43.7 (attention, best three of five,
  macbook-m5), process age at the first page 72-80 ms against 77-97.

## Memory

- Budgets: rendered pixels 256 MB, display lists 256 MB, text pages 48 per document, decoded
  stream 512 MiB, drawing 8 M units per render.
- Windowed, at rest, physical footprint (re-measured, median of 3): 185 MB (1310-page spec),
  308 MB (paper at 189%; OCR of its figure page included), 403 MB (USGS map), 426 MB (scan); empty
  window 55 MB. Peaks 379-766 MB while the first view renders on eight workers.
- **Heavy maps break the budgets**: 3.5 GB at rest and 4.6-5.3 GB peak on the Tisséo map, 3.6 GB
  peak on USGS SIM 3267 (mesh shadings tessellated per render, on every worker; `docs/benchmarks.md`).
- **Closing tabs does not return memory**: six tabs open 816 MB, all closed 723 MB.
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
| `derringer --version` | 3.6 ms |
| `derringer info attention.pdf --json` | 11.5 ms |
| `derringer info pdf_reference_1-7.pdf --json` (1310 pages analysed) | 229 ms |
| `derringer info` on the 3,120-page manual | 527 ms |
| `derringer text pdf_reference_1-7.pdf -p 1-50 --json` | 31 ms |
| `derringer search pdf_reference_1-7.pdf cross-reference --json` | 242 ms |
| `derringer render map_sf_north.pdf --scale 1` | 116 ms |

Re-measured 2026-11-27 (median of 11, quiet window; previously 18, 249, 38, 249 and 169 ms).

## Correctness checks that are also perf guards

- `tests/tiles_match.rs`: tiles (now from display lists) equal a whole-page render pixel for
  pixel, across worker threads.
- `tests/text_accuracy.rs`, `tests/robustness.rs`, and the opt-in `tests/oracle_pdfium.rs`.

## Optional GPU renderer

The GPU draws pages by default (`reader-render-gpu`, vello on Rune's native Metal; `READER_GPU=0` for CPU tiles). Numbers
against this CPU path (fidelity, zoom frame times, time to sharp, memory) are in `docs/gpu.md`.
The CPU numbers above don't change: the GPU path is off by default.

**Startup on the GPU path** (2026-11-28, macbook-m4, quiet, under the bench lock; `--suite startup`,
perf builds, n=10, fresh app folders): window on screen / first page / first sharp page, process
age, ms. All three builds carry the view-sharp mark fix (it waited for tiles just past the
view's edge, which are never uploaded, so it never fired on either path).

| | 760d2aa | main 776076d | now |
|---|---|---|---|
| paper | 102 | 110 | 105 |
| PostgreSQL manual | 99 | 110 | 100 |
| Arm manual | 100 | 112 | 99 |
| US Code title 42 | 101 | 109 | 103 |
| scan | 104 | 125 | 105 |
| CAD set | 101 | 122 | 100 |
| Codex Gigas | 105 / 105 / 105 | 121 / 121 / 217 | 104 / 104 / 104 |
| NPS Yosemite map | 97 / 141 (preview) / - | 116 / 116 / 142 | 101 / 157 / 157 |
| USGS map | 96 / 147 (preview) / - | 128 / 128 / 128 | 101 / 153 / 153 |

One number where all three coincide. The CPU path is level on every row (93-105 ms; maps' first
sharp page 147-153). `main` built the GPU pipelines during AppKit's launch (~10 ms of window
creation) and drew the first page on the GPU in the first frame (a scan's sharp page 100 ms
later). Now a window's first view is drawn as the CPU path draws it and its pages settle on the
GPU once their scenes are in (`src/gpu.rs`). 760d2aa had no mark for a map's sharp view: it
handed the page to the GPU before its tiles landed, showing the preview meanwhile. Maps' windows
are 4-5 ms behind the CPU path (the pipeline build beside the first frame).

Memory, same runs: an empty window 62.1 / 69.2 / 63.0 MB (no renderer until a document is open;
CPU path 59.7 / 63.0 / 63.1, the rest is UI); Codex Gigas at the end of its window 692 / 1,030 /
894 MB (CPU path 573 / 847 / 851: the scan side's +278 MB and its 1.9 -> 2.3 s settling are on
both paths), its CPU tiles and their lists dropped once the GPU draws the page.

## Next

- Heavy-page zoom: replay the previous scale's list immediately as a sharp placeholder
  while the exact list records; compact list paths (f32 points) to shrink 90–126 MB lists.
- Record soft masks as nested lists so masked pages get display lists too.
- Drop the extra CPU copies of shown tiles (needs Rune support).

## Linux (2026-11-27)

**Machine:** AMD Ryzen 9 9950X3D (16 cores, 32 threads), 121 GB, NVIDIA RTX 5090 (driver
595.99) driving one display at scale 1, GNOME 50 on Wayland, Ubuntu 26.04, Rust 1.99.1. Shared
with other agents' builds: load average 3–14 during the runs, so compare medians from one session.

Linux reports a process's start in 10 ms ticks, so `scripts/launch.sh` and `scripts/perf.sh` pass
the time they exec the app (`READER_EXEC_TIME`); Rune reports presentation only on macOS, so
"first page drawn" is the first frame encoded with the page in it.

### Launch to first page (`scripts/launch.sh 10`, ms since exec, median)

| File | Document open | Window made | Page ready | **First page drawn** | Before the toolbar fix |
|---|---:|---:|---:|---:|---:|
| attention.pdf (paper) | 1.5 | 11.0 | 12.6 | **22.4** | 30.1 |
| pdf_reference_1-7.pdf (1310 pages) | 17.2 | 8.3 | 29.7 | **41.5** | 52.3 |
| scan_harryallen.pdf (scan) | 1.5 | 9.7 | 28.6 | **35.1** | 48.8 |
| map_sf_north.pdf (USGS map) | 1.4 | 9.3 | 158.4 | **161.3** | 155.5 |

The toolbar fix: its ☰ and ▣ weren't in Rune's embedded font, so Rune loaded the system's fallback
fonts (fontconfig, 12 ms on the UI thread) before the first frame; the app now draws them.

**Where the paper's 22 ms go** (Rune's marks and the app's):

| Step | ms |
|---|---:|
| exec to `main` (dynamic loading, Rust runtime) | 0.8 |
| open the document, plan and queue the first view (on a worker from here) | 0.7 |
| event loop: Wayland connection, registry | 1.7 |
| window: `xdg_toplevel`, first configure, CSD frame | 3.5 |
| Rune's CPU presenter set-up (`window.framed` → `cpu.side`) | 4.9 |
| first poll, sync, view | 1.5 |
| first layout | 2.2 |
| first frame painted on the CPU (text, page tiles) | 5.6 |

About 20 of the 22 ms are Rune's; the app's own work is ~2 ms, and the page's tiles are rendered
(6 ms) before the window exists.

**X11** (Xwayland on the same session, `WAYLAND_DISPLAY` unset): paper 20.8 ms, USGS map 191 ms
(window made at 5.7–6.5 ms; on X11 the map's first page arrives with the GPU handover rather than
on a CPU frame).

**GPU (NVIDIA, Vulkan):** Rune starts the GPU when the window exists (13–30 ms; `prewarm_gpu` does
nothing on Linux), the adapter is ready 34 ms later and the device 70 ms after that; GPU frames take
over at about 143 ms. Until then Rune paints on the CPU, so the first page never waits for the GPU.
Only NVIDIA's driver is loaded (Rune loads the compositor's driver directly). Rune-side notes are in
`docs/rune-gaps.md`.

### `scripts/perf.sh 5`

**Open to first page** (the app's trace; "process age" is when the page's pixels are committed to
the view, before the frame is drawn): paper 11.4 ms, progit 30.2, pdf_reference 25.6, scan 32.4,
300 dpi scan 31.6, USGS map 148.7, Yosemite 117.2, CAD 11.2.

**Tiles at 8x** (one thread): USGS map direct 60–63 ms, from the display list 4.9–6.1 ms (first
tile 90 ms, records the page); Yosemite 87–89 → 2.2–2.4 ms; CAD 2.7–3.5 → 0.4–0.6 ms; scan (6x)
84–95 → 0.7–0.8 ms; paper 0.7–1.0 → 0.1–0.3 ms. Display-list tiles are pixel-identical to direct
ones on Linux too.

**CLI cold start:** `info attention.pdf` 9.2 ms, `info pdf_reference_1-7.pdf` (1310 pages analysed)
126 ms, `text … -p 1-50` 26.8 ms, `search … cross-reference` 91.4 ms, `render map_sf_north.pdf
--scale 1` 132 ms.

**Scrolling** (headless, the 1310-page file at 4,200 pt/s, 120 Hz): frame CPU p50 0.09 ms, p95 1.6,
p99 2.2, max 8.9; 1 of 259 frames over 8.33 ms.

**Memory at rest** (RSS, 3.5 s after launch): paper 447 MB, scan 354 MB, USGS map 506 MB, 1310-page
spec 212 MB. PP-OCR (Linux has no Apple Vision) peaks at ~740 MB while it reads the paper's figure
page; glibc kept the freed buffers in per-thread arenas (542 MB at rest) until the OCR worker
started calling `malloc_trim` when its queue empties. `MALLOC_ARENA_MAX=2` would save another
~100 MB but slowed tile rendering slightly (map first page +7–9 ms, within noise), so it isn't set.

### Against other Linux readers (`scripts/compare-linux.sh 5`)

**Engines**, one process per run, open and render the first page at 144 dpi to PNG (ms, median
of 5): this app's CLI (hayro with display lists), Poppler 26.01 (`pdftoppm`; `pdftocairo` is
the cairo path Evince and zathura draw through), MuPDF 1.27 (`mutool draw`), PDFium 160.0.8179
(Chrome's engine, through the `engine-bench` binary), pdf.js 6.5 (Firefox's engine, in Node with
a Skia canvas; Firefox itself wasn't run):

| File | This app | Poppler | Poppler (cairo) | MuPDF | PDFium | pdf.js |
|---|---:|---:|---:|---:|---:|---:|
| map_sf_north.pdf (USGS map) | **250** | 4,462 | 3,644 | 3,201 | 1,073 | 5,202 |
| map_nps_yosemite.pdf | **153** | 5,859 | 6,020 | 873 | 251 | 1,370 |
| cad_dod_421-80-08_drawings.pdf | 56 | 437 | 459 | 143 | **39** | 550 |
| scan_300dpi_imageonly.pdf | **36** | 849 | 1,004 | 162 | 38 | 567 |
| pdf_reference_1-7.pdf (1310 pages) | **22** | 74 | 78 | 48 | 45 | 302 |
| book_postgresql17_A4.pdf (3,000+ pages) | 16 | 66 | 69 | 28 | **13** | 236 |

**Apps**, real windows on the GNOME session (`scripts/settle.py`: exec to the first frame on the
window's surface / to its last commit before it goes quiet for 0.6 s; ms, median of 5). The first
views differ: this app opens 1180×860 at fit width with sharp tiles, Evince opens a smaller window
at fit page with a thumbnail sidebar, zathura fits the page; Okular (191 KDE packages) wasn't
installed. This app's "settled" includes the switch from CPU to GPU frames (~140 ms) and, on the
scan and the paper, background OCR finishing; its "first frame" on the maps is the window before the
page, so its first-page time from the launch trace is given too.

| File | This app: first frame / page drawn / settled | Evince | zathura |
|---|---|---|---|
| attention.pdf | 17.6 / 22.4 / 605 (OCR) | 286 / 338 | 78 / 95 |
| map_sf_north.pdf | 13.5 / 161 / 259 | 280 / 296 | 130 / 148 |
| map_nps_yosemite.pdf | 11.5 / 126 / 210 | 314 / 688 | 89 / 378 |
| cad_dod_421-80-08_drawings.pdf | 19.8 / 19.3 / 150 | 281 / 341 | 85 / 129 |
| scan_300dpi_imageonly.pdf | 14.8 / 33.5 / 1,337 (OCR) | 291 / 357 | 103 / 156 |
| pdf_reference_1-7.pdf | 11.3 / 41.5 / 132 | 276 / 492 | 209 / 227 |
| book_postgresql17_A4.pdf | 14.8 / 33.8 / 163 | 275 / 543 | 495 / 517 |

Evince spends ~275 ms before its first frame whatever the file (GTK 4 and its GL renderer);
zathura shows small files in 80–130 ms but parses big documents before its first frame (0.2–0.5 s).
Neither renders the maps at this app's resolution in that time: at 144 dpi Poppler needs 3.6–6 s.
