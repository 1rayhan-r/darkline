# Decisions

## Engine: hayro (pure Rust), PDFium as the fallback behind the trait

**Choice.** v1 renders and extracts with [hayro](https://github.com/LaurenzV/hayro) 0.9
(`hayro-syntax`, `hayro-interpret`, `vello_cpu`; Apache-2.0/MIT). PDFium (via
`pdfium-render`) was the alternative. The engine sits behind `reader_core::backend::{Backend,
Rasterizer}`, so either can be swapped without touching the app or the CLI. The bench
agent's fuller comparison (`engine-bench` branch) may change this.

**Quick evidence** (2026-11-27, Apple M5 Max, release build, one process per run, render at
scale 2 = 144 dpi; first, middle and last page; PDFium 160.0.8179 from
[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries), `pdfium-render`
0.9.6, `thread_safe` feature):

| File | Pages | Open hayro / PDFium (ms) | Render first, middle, last: hayro (ms) | PDFium (ms) | Max RSS hayro / PDFium (MB) |
|---|---:|---:|---|---|---:|
| attention.pdf (arXiv paper) | 15 | 0.9 / 387 ¹ | 5.1, 4.1, 44.3 | 185.5 ¹, 8.0, 32.9 | 33 / 38 |
| f1040.pdf (form) | 2 | 0.4 / 7.0 | 5.8, 4.2, 3.2 | 23.2, 5.9, 4.4 | 25 / 39 |
| udhr_chn.pdf (CJK) | 7 | 0.1 / 2.4 | 7.0, 2.2, 2.6 | 8.3, 2.9, 3.4 | 24 / 37 |
| udhr_ar.pdf (Arabic) | 74 | 0.8 / 2.3 | 4.4, 1.4, 0.2 | 6.3, 6.0, 3.0 | 18 / 25 |
| scan_harryallen.pdf (scan) | 76 | 0.6 / 2.2 | 27.2, 27.6, 25.4 | 40.5, 53.6, 37.1 | 50 / 51 |
| map_sf_north.pdf (USGS topo, vector) | 1 | 6.3 / 7.0 | 166.8, 141.8, 144.1 | 1242.7, 1129.0, 1122.4 | 170 / 199 |
| progit.pdf (book) | 501 | 3.3 / 7.2 | 7.3, 2.9, 1.8 | 8.6, 31.1, 26.5 | 44 / 39 |
| pdf32000_2008.pdf (ISO spec) | 756 | 6.3 / 14.6 | 1.3, 2.9, 0.7 | 4.0, 19.5, 4.2 | 52 / 42 |
| pdf_reference_1-7.pdf (spec) | 1310 | 12.3 / 43.2 | 1.2, 3.0, 0.5 | 3.5, 34.5, 26.1 | 68 / 54 |

¹ First call into PDFium in the process: library load and font set-up.

**Fidelity.** First pages of six files compared by eye at 2x (paper, form, CJK, Arabic, book
cover, map crop at full resolution): identical, except that PDFium fakes bold for a CJK font
the file marks bold without embedding a bold face (`udhr_chn.pdf`), which hayro draws regular.

**Why hayro.**
- Speed: as fast or faster on every file; 7–8x faster on the vector map, the case that hurts
  most when zooming.
- Threads: hayro renders from any number of threads at once. `pdfium-render` serialises every
  PDFium call behind one process-wide lock, which would make tiles render one at a time.
- Portability and the rules: pure Rust, no native library, so `reader-core` builds for macOS,
  iOS and Android unchanged (checked with `cargo check -p reader-core --target ...`). PDFium is
  a C++ library we would bundle per platform.
- Text: hayro has no text API, but its interpreter reports every glyph with its Unicode
  value and transform through the `Device` trait; `crates/core/src/hayro/text.rs` builds the
  text layer on that (`crates/core/src/text.rs` does lines, words, reading order, RTL).

**Known risks.** hayro's own documentation lists gaps (some blend and knockout group cases,
colour-key masking, among others). Fonts that a PDF names but doesn't embed fall back to
hayro's built-in standard fonts; there is no system font lookup yet, so a non-embedded CJK
font would draw with missing glyphs. Password-protected files open with
`Document::open_with_password`; the app has no password prompt yet. If the bench shows
fidelity gaps that matter, PDFium goes in as a second `Backend` behind a cargo feature, with
the prebuilt dynamic library fetched from bblanchon/pdfium-binaries at build time and bundled
next to the app.

## Rendering pipeline

- **Page space** everywhere: points, top-left origin of the displayed page, y down.
- **Previews and tiles.** Each visible page gets a cheap preview (about 640 px on its long side,
  one per page at any zoom) and sharp 512x512 tiles at the display's exact scale. Previews draw
  first and stay underneath, so a fast scroll shows content immediately; tiles of the old zoom
  stay under the new ones until a page's new tiles have all landed.
- **Exact pixels.** Render scales are quantised to 1/256 (`TileKey::quantize`) and the layout
  zoom is snapped to the same grid, so a tile is drawn one device pixel per pixel. Before this,
  tiles were drawn 0.01% too large, which resampled every tile. A pixel-diff of a snapshot
  against a whole-page render is now exact (see `docs/perf.md`).
- **Scheduling** (`reader_core::PageRenderer`): a pool of `cores - 2` (2..8) workers, a priority
  queue the app replaces on every view change (stale work is dropped; in-flight work is told
  to cancel), an LRU cache with a hard byte budget (256 MB in the app; tiles are evicted before
  previews). hayro can't stop mid-page, so cancellation is per tile.
- **Per-thread render caches.** hayro's `RenderCache` (parsed fonts, glyph outlines) borrows the
  document, so each worker keeps one per document in a thread-local (`self_cell`), rebuilt every
  400 renders to bound it.
- **First view.** The open worker computes the first view from the window size the app opens at
  and starts its renders before the window exists; the UI asks for the same tiles after its
  first layout and finds them done.
- **Files are memory-mapped**, so a large scan opens without being read.

## A GPU renderer later

The engine boundary is two traits so the pixel half can change on its own:

- `Backend`: the document model (pages, sizes, outline, glyphs and images for text).
- `Rasterizer`: page region to pixels. Today a CPU rasteriser writing RGBA.

A GPU renderer would be a new crate (say `reader-gpu`) depending on `wgpu` and
`hayro-interpret`, never on Rune: it implements hayro-interpret's `Device` to record a page's
paths, glyph runs, images, clips and groups into a display list once, then rasterises any tile
or zoom from that list on the GPU (into a texture the CLI can read back, or a render pass the
app provides). The core never names a GPU type; the app chooses which rasteriser to hand tiles
to. Interpreting once per page instead of once per tile would also fix today's cost on heavy
pages (each tile re-interprets the page; see the map in `docs/perf.md`). What Rune would need
for in-frame drawing is in `docs/rune-gaps.md`.

## Text layer

Glyphs come in content-stream order. Consecutive glyphs on the same baseline and direction form
a line (a large jump starts a new one); each line is sorted along its direction, and a line
with more right-to-left letters than left-to-right is reordered visual-to-logical (LTR runs
inside it keep their order). Words split on whitespace or gaps over 0.18 em (0.8 em between CJK
characters), with synthetic spaces whose boxes span the gap so highlights cover them.
Ligatures and Arabic presentation forms are expanded (NFKC) so copy and search see plain
letters. A line repeated at almost the same place (simulated bold) is dropped. Lines keep
content-stream order, which is right for most generated PDFs; multi-column reordering isn't
done yet.

## Naming

The working product name appears only where AGENTS.md lists it; crates, modules, folders and
schemas stay generic.
