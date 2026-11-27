# Performance

Reproduce with `bench/run.py` (method, statistics, the heavy corpus and the comparison with other
readers are in `docs/benchmarks.md`); `scripts/perf.sh` is the older quick check. Check a change
with `bench/run.py --compare bench/baseline.json out/bench/latest.json`. No regression without
saying so here.

**Machine:** Apple M5 Max (18 cores), 48 GB, macOS 26.7.1; the window opens on an external 5K
display at 2x and 60 Hz. Measured in quiet windows (`/tmp/ossuary-bench.lock`, 75-87% idle CPU);
the machine never gets quieter than about four busy cores.

**Corrected 2026-11-27** by the benchmark harness. The earlier numbers here timed the moment a
page's pixels entered the app's state, on a machine at load 8-12; the harness times the frame that
shows the page reaching the screen (Metal's present time, or the window server's first sight of
the window when the page is ready before the window is), in quiet windows.

## Against the bar

The bar, as adjusted by the engine benchmark (`docs/engine-benchmark.md` on `engine-bench`):

| Bar | Status (2026-11-27) |
|---|---|
| Normal documents: first page ≤ 50 ms after open | **not met**: 71-79 ms from open to the first page on screen (median; 60-61 ms to the page being ready, before the frame is built and the window shown). Launch to first page on screen: 111-121 ms. The page is ready before the window exists; native window creation (~50 ms) and showing the window dominate |
| Heavy files: usable first image ≤ 200 ms, full quality ≤ 1 s | **met on the default maps** (NPS map: first image on screen 173 ms after launch, sharp 200 ms); **not met on the heavy corpus**: Tisséo, Wuppertal and USGS SIM 3267 previews take 0.8-1.0 s in the core alone |
| Heavy-page zoom: scaled placeholder at once | **met**: old-zoom tiles and the page preview stay up until new tiles land |
| Heavy-page zoom: sharp ≤ 100 ms | **not yet**: maps 138-185 ms to sharp on screen; text 29-68 ms |
| Smooth 120 Hz scrolling | **not met** in a real window: 6-7 dropped frames per 2 s fling on long text documents at 60 Hz (present-to-present); frame CPU p95 7.1 ms. 120 Hz is not measurable here (the window opens on a 60 Hz display) |
| Explicit memory cap | **not met**: maps with mesh shadings reach 3.5-5.3 GB (Tisséo, USGS SIM 3267); the budgets cover caches, not the memory one interpretation takes. Closing every tab leaves ~670 MB more than an empty window |
| Fidelity: SSIM ≥ 0.95 vs PDFium, the rest reviewed by eye | **met** on the pages checked (0.954–0.997; one generated page at 0.912 reviewed) |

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

## Scrolling (real window, `bench/run.py --suite scroll`)

The same fling (4,200 pt/s for 2 s, 120 Hz wheel events) replayed in a real window
(`--window-script`), timed by Metal's present times on the 60 Hz display: the 1310-page spec drops
7 frames per run (present interval p50 16.7 ms, p95 and p99 33.3 ms), the 3,120-page manual 6;
frame CPU p50 1.2-1.4 ms, p95 7.1 ms. The headless run (frame CPU p99 4 ms, 1 of 259 frames over
8.33 ms) left out GPU upload and presentation, which is where the drops are.

## Memory

- Budgets: rendered pixels 256 MB, display lists 256 MB, text pages 48 per document, decoded
  stream 512 MiB, drawing 8 M units per render.
- Windowed, at rest, physical footprint (re-measured, median of 3): 185 MB (1310-page spec),
  308 MB (paper at 189%; OCR of its figure page included), 403 MB (USGS map), 426 MB (scan); empty
  window 55 MB. Peaks 379-766 MB while the first view renders on eight workers.
- **Heavy maps break the budgets**: 3.5 GB at rest and 4.6-5.3 GB peak on the Tisséo map, 3.6 GB
  peak on USGS SIM 3267 (mesh shadings tessellated per render, on every worker; `docs/benchmarks.md`).
- **Closing tabs does not return memory**: six tabs open 816 MB, all closed 723 MB.
- Every shown tile exists up to four times: the core cache, the `Pixels` buffer, Rune's
  CPU-side image atlas and the GPU texture (`docs/rune-gaps.md`).

## CLI cold start (median of 5)

| Command | Time |
|---|---:|
| `ossuary --version` | 3.6 ms |
| `ossuary info attention.pdf --json` | 11.5 ms |
| `ossuary info pdf_reference_1-7.pdf --json` (1310 pages analysed) | 229 ms |
| `ossuary info` on the 3,120-page manual | 527 ms |
| `ossuary text pdf_reference_1-7.pdf -p 1-50 --json` | 31 ms |
| `ossuary search pdf_reference_1-7.pdf cross-reference --json` | 242 ms |
| `ossuary render map_sf_north.pdf --scale 1` | 116 ms |

Re-measured 2026-11-27 (median of 11, quiet window; previously 18, 249, 38, 249 and 169 ms).

## Correctness checks that are also perf guards

- `tests/tiles_match.rs`: tiles (now from display lists) equal a whole-page render pixel for
  pixel, across worker threads.
- `tests/text_accuracy.rs`, `tests/robustness.rs`, and the opt-in `tests/oracle_pdfium.rs`.

## Next

- Heavy-page zoom ≤ 100 ms: replay the previous scale's list immediately as a sharp placeholder
  while the exact list records; compact list paths (f32 points) to shrink 90–126 MB lists.
- Record soft masks as nested lists so masked pages get display lists too.
- Drop the extra CPU copies of shown tiles (needs Rune support).
