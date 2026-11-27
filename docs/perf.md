# Performance

Reproduce with `scripts/perf.sh [runs]` (release build, corpus from `scripts/fetch-corpus.sh`).
No regression without saying so here.

**Machine:** Apple M5 Max, 48 GB, macOS 26.7, built-in Retina display at 2x. **Caveat:** these
runs shared the machine with two other agents' builds (load average 10–11), so absolute
numbers are noisy; compare medians from the same session.

## Open to first page (windowed app, 2026-11-27, median of 5)

"Open" is `Document::open` on a worker. "First page" is when the top page on screen has its
preview, or all of its on-screen tiles, in the view. "Process age" counts from exec, so it
includes Rune's start (about 35 ms to `init`, 45 ms to the first frame's poll, 25 ms to the
first layout).

| File | Pages | Open (ms) | First page after open (ms) | Process age at first page (ms) |
|---|---:|---:|---:|---:|
| attention.pdf (paper) | 15 | 0.2 | 52 | 81 |
| progit.pdf (book) | 501 | 0.4 | 60 | 94 |
| pdf_reference_1-7.pdf (spec) | 1310 | 2.2 | 103 | 143 |
| scan_harryallen.pdf (scan) | 76 | 2.4 | 228 | 275 |
| map_sf_north.pdf (vector map) | 1 | 2.0 | 369 | 413 |

The first view's renders start on the open worker, before the window exists, so for text
pages the first page is up about 4 ms after the first layout. Heavy pages are bound by
rendering: the map's preview alone interprets about 1 M path segments (~110 ms), and each
sharp tile interprets the page again (see "Next" below). A cold first launch after a build
adds about 1 s of macOS first-run checks; it is not counted.

## Rendering (core, release, one thread)

| What | Time |
|---|---|
| Text page, 512x512 tile at 2x | 0.1–2 ms |
| Text page preview (640 px) | 1–15 ms |
| Map, whole page at 2x (hayro) | 142–167 ms (PDFium: 1.1–1.2 s) |
| Scan page tile | ~25 ms (the page image is decoded per tile) |

## Scrolling (headless, 2026-11-27)

The 1310-page spec at fit width (218%), 2x, scrolled at 4,200 pt/s for 2 s with 120 Hz wheel
events (`scripts/scroll-bench.json`), renders not awaited (`OSSUARY_BENCH=1`), three runs:

| Frame CPU | p50 | p95 | p99 | max | Over the 8.33 ms budget |
|---|---:|---:|---:|---:|---:|
| run 1 | 0.13 ms | 1.97 ms | 4.07 ms | 12.6 ms | 2 of 259 |
| run 2 | 0.12 ms | 1.72 ms | 3.55 ms | 8.2 ms | 0 of 259 |
| run 3 | 0.11 ms | 1.78 ms | 3.40 ms | 8.3 ms | 0 of 259 |

Scrolling moves a live offset (no view rebuild); the view rebuilds only when the visible
pages, the current page or the half-tile cell under the view's corner change. Headless frame
CPU leaves out GPU upload and presentation; the windowed app has not been measured with a
frame-timing trace yet.

## Memory

- Render cache: hard budget of 256 MB of pixels (previews and tiles, previews evicted last).
- Windowed, at rest, physical footprint: 192–246 MB with the 1310-page spec open, 214–366 MB
  with the arXiv paper at 189% (more of each page is sharp tiles), 432 MB with the map
  (peaks 386–757 MB while the first view renders on eight workers). About 140 MB of it is
  malloc (tile cache plus the `Pixels` copies of shown tiles), about 57 MB GPU memory and the
  swapchain.
- Headless scroll run above: max RSS 480–490 MB, peak footprint 860–890 MB.
- Every shown tile exists up to four times: the core cache, the `Pixels` buffer, Rune's
  CPU-side image atlas and the GPU texture (`docs/rune-gaps.md`).

## CLI cold start (median of 5)

| Command | Time |
|---|---:|
| `ossuary info attention.pdf --json` (15 pages, with page analysis) | 24 ms |
| `ossuary info pdf_reference_1-7.pdf --json` (1310 pages analysed in parallel) | 327 ms |
| `ossuary text pdf_reference_1-7.pdf -p 1-50 --json` | 47 ms |
| `ossuary search pdf_reference_1-7.pdf cross-reference --json` (all 1310 pages) | 299 ms |
| `ossuary render map_sf_north.pdf --scale 1` (1728x2088 PNG) | 276 ms |

(Earlier the same session, on a quieter moment: 150 ms for the 1310-page `info` and 106 ms for
a 3-hit search.)

## Correctness checks that are also perf guards

- `cargo test -p reader-core --release --test tiles_match`: tiles equal a whole-page render
  pixel for pixel, also across worker threads with different cache histories.
- A snapshot's page pixels equal a whole-page render at the same scale (checked by hand with a
  block-matching diff; it found the 0.01% tile scaling before it was fixed).

## Next

- Interpret a page once into a display list and rasterise tiles from it (CPU now, GPU later):
  heavy pages pay interpretation per tile today.
- Cache decoded images across tiles of a scan.
- Drop the extra CPU copies of shown tiles (needs Rune support, `docs/rune-gaps.md`).
