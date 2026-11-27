# Decisions

## Engine: hayro (pure Rust), PDFium as the fallback behind the trait

**Choice.** v1 renders and extracts with [hayro](https://github.com/LaurenzV/hayro) 0.9
(`hayro-syntax`, `hayro-interpret`, `vello_cpu`; Apache-2.0/MIT). The engine sits behind
`reader_core::backend::{Backend, Rasterizer}`.

**Confirmed by the engine benchmark** (`docs/engine-benchmark.md` on the `engine-bench`
branch, which compared hayro, PDFium, CoreGraphics, PDFKit, MuPDF and pdf_oxide on a larger
corpus): hayro is the only engine that meets the speed bar on every file (first page at 2x
≤ 34 ms on normal documents, the USGS map in 106 ms against PDFium's 1.39 s, 2,549 book pages/s
on 12 threads); it is closer to PDFium than CoreGraphics is, hides optional-content layers
correctly, never crashed or hung on 55 broken files, adds 4 MB and builds for iOS and Android
with cargo alone. PDFKit and CoreGraphics are not used as renderers (slow on maps, draw hidden
layers, refuse broken files, wrong cheap character boxes). **PDFium is a test oracle only**:
`crates/core/tests/oracle_pdfium.rs` compares our text and pixels with PDFium's when
`READER_PDFIUM_LIB` points at a PDFium library; `pdfium-render` is a dev-dependency and never
ships.

What the benchmark changed here: the display list below, decode and drawing limits, the text
accuracy and oracle tests, and Korean word spacing.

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
colour-key masking, among others). SSIM against PDFium at 2x is 0.954–0.997 on our corpus pages;
the benchmark's generated English page (0.912) was reviewed by eye: same glyphs, slightly
lighter text. Fonts that a PDF names but doesn't embed fall back to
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

## Display lists (since the benchmark)

The benchmark found that an 8x tile of the USGS map spent 55 of its 58 ms re-interpreting the
page, and that PDFium's 13 ms tiles come from keeping the parsed page. So:

- hayro's renderer (2.4 k lines, Apache-2.0/MIT) is vendored into `crates/core/src/hayro/render`
  and draws through a `Canvas` trait, the same split the benchmark's vello_gpu spike used.
- A `Recorder` canvas records a page **once per page and scale**: every drawing operation after
  hayro's own work (fonts, colour, images decoded and resampled, glyph bitmaps), with its
  device-space bounds; groups and clips know the bounds of what they draw.
- A tile **replays** only the operations whose bounds touch it, skipping whole clipped or empty
  groups. Lists are shared by all workers (one records, the others wait for it) and cached
  across documents under a byte budget (256 MB in the app).
- Result: 8x map tiles 49 → 3 ms, scan tiles 53 → 0.9 ms (the decoded page image is kept),
  CAD 2.3 → 0.3 ms; the first tile at a new scale pays one interpretation. Tiles are
  pixel-identical to direct rendering (checked by `tests/tiles_match.rs` and the
  `tile_bench` example).
- Not recorded (drawn directly per tile, as before): pages using **soft masks** or pattern-filled
  stencil images, whose masks hayro rasterises at the size of the whole target (a full page at
  8x would be gigabytes). Recording masks as nested lists rasterised per tile is the next step.
- Lists are per scale because hinting, glyph bitmap caching and image resampling depend on it.
  Replaying another scale's list as an immediate sharp placeholder after a zoom is the planned
  fix for heavy-page zoom (see `docs/perf.md`).

## Limits (since the benchmark)

A 400 KB flate bomb took hayro to 2.6 GB (3 GB and 10 s in our build). Now:

- **Drawing budget per render** (`raster.rs`): 8 M units (≈ path segments; glyphs and image
  pixels weighted) and 500 k drawing calls, about twelve times the heaviest real page we have
  (USGS at 2x: 660 k units, 41 k calls). Past it, interpretation **stops**: the renderer unwinds
  with a private payload (`resume_unwind`, no panic hook), the raster code catches it, closes
  any open layers and returns what was drawn with `Bitmap::truncated`. Text extraction has the
  same call limit. The same mechanism makes **cancellation take effect mid-page**.
- **Decoded size per stream**: 512 MiB, via a patched `hayro-syntax` (`vendor/`,
  `[patch.crates-io]`); the USGS map's largest real stream is 325 MB.
- **Caches**: rendered pixels 256 MB, display lists 256 MB (app settings), text pages 48 per
  document. With the per-stream cap, a document's steady-state memory is bounded by these.
- Result on the bomb: 0.3–0.7 s and 311 MB, a partial render flagged `truncated`. All 13 broken
  files from the benchmark open or fail with a clean error (`tests/robustness.rs`).

## A GPU renderer later

**Built as an option (Nov 2026):** `crates/render-gpu`, classic vello (compute) replaying these
display lists, on in the app with `<NAME>_GPU=1`; why vello rather than vello_gpu, fidelity,
speed, memory and fallbacks are in `docs/gpu.md`. The text below is the original plan.

The engine boundary is two traits so the pixel half can change on its own:

- `Backend`: the document model (pages, sizes, outline, glyphs and images for text).
- `Rasterizer`: page region to pixels. Today a CPU rasteriser writing RGBA.

A GPU renderer would be a new crate (say `reader-gpu`) depending on `wgpu` and
`vello_gpu`, never on Rune. The benchmark's spike ran hayro's renderer on vello_gpu behind the
same kind of canvas trait; it works except soft masks. With display lists in place, a GPU
backend replays the same list into a vello_gpu scene instead of a vello_cpu context, rendering
into a texture the CLI can read back or a render pass the app provides. The core never names a GPU type; the app chooses which rasteriser to hand tiles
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

Against the benchmark's generated ground truth (`tests/text_accuracy.rs`, 1 − normalised
Levenshtein, without / with spaces): English two-column 0.999 / 0.999, Japanese 0.998 / 0.986,
Chinese 0.996 / 0.986, Korean 1.000 / 0.995, Arabic 0.997 / 0.997, Hebrew 1.000 / 1.000. (PDFium
scores 0.909 on Arabic; a naive grouping of hayro's glyphs 0.20.) Korean had lost its word
spaces (0.764) until Hangul stopped being treated like Chinese and Japanese. Against PDFium's
own text on the corpus: 0.988–1.000 (`tests/oracle_pdfium.rs`).

## Search

**One normalised string per page.** Search runs on each page's *search text* (`search.rs`):
whitespace collapsed, lines joined by a space (none between two CJK characters, none after a
hyphen that splits a word: OCR marks those, and for PDF text a hyphen after a letter with a
lower-case letter starting the next line, or a soft hyphen, counts), every character expanded
to its compatibility decomposition (NFKD: ligatures, full-width forms, precomposed accents
become letter plus mark; Hangul stays composed, as IME queries are), curly quotes and dash
variants folded to ASCII, then lower-cased (simple case folding, final sigma to sigma). The
query goes through the same steps, so a match is a substring match (SIMD `memchr::memmem`).
- **Case-sensitive:** the characters whose case differs are kept as varint exceptions
  (~0.04 bytes per character in English); a candidate is checked against them.
- **Diacritic-insensitive:** combining marks are dropped from both sides; pages without marks
  are searched as they are, others through a filtered view built on the fly. A hit covers the
  marks after its last letter. Without the option a match never ends inside a letter's marks
  ("cafe" doesn't find "café").
- **Whole word**, **regular expressions** (`regex` crate, MIT/Apache; the pattern's own
  characters are decomposed the same way; case-sensitive patterns see the original case).
- Matches don't cross pages.

**The text index** (`text_index.rs`, inside `Document`) keeps every page's search text: the
lower-cased UTF-8 plus the case exceptions, about **1.07–1.18 bytes per character** for
English (overhead included), 2.1–2.5 for Arabic, Chinese and Japanese, plus 96 bytes per page.
No glyph boxes: a hit is a byte range (8 bytes), and caret positions and rectangles are
recomputed from the page's text layer only when a hit is shown
(`Document::resolve_matches`, a few microseconds once the page's text is cached).
- **Budget: 128 MiB per document** (`set_default_text_index_budget`,
  `Document::set_text_index_budget`), ~120 M characters of English, about 30,000 dense pages.
  The largest real document we have, the 17,150-page Arm manual, takes 34 MB, US Code title 42
  (9,277 dense pages) 57 MB. Pages past the budget aren't kept: searches extract them again in
  parallel and keep only hit offsets (the Arm manual with no index: 530 ms a query instead of
  2 ms). The trade-off, estimated rather than measured: a smaller form (compressed text, UTF-16
  for CJK) would save a third at most and slow every query; an n-gram or suffix-array index
  would cost several times the text to speed up queries that already take 0.3–3 ms on 17,000
  pages. Neither is worth it while plain text and memmem meet the targets with room.
- **Built lazily:** pages enter the index when a search extracts them; `find` (with
  `build_index`) or `Document::start_text_index` (at idle after open) also starts a background
  build: up to 8 threads, half the cores, at background QoS (Apple) or nice 10 (Linux,
  Android), outward from the current page, skipping pages a search has claimed, holding the
  document only weakly (closing it stops the build). `set_ocr` and `recognize` drop the page
  from the index.
- **Saved index:** `save_text_index` / `load_text_index` write and read it for a file
  recognised by `content_key` (size, page count and a hash of its first and last 64 KiB);
  OCR'd pages aren't saved. The Arm manual's 33 MB loads in 20 ms, so a reopened huge file
  searches warm at once. Where to keep the files is the app's choice (a cache folder).
- After a pass that interpreted 256+ pages, glibc's arenas are trimmed (~5 ms): they kept
  ~150 MB the process no longer used.

**Queries** (`Document::find`): pages in search order from the current page (forward with
wrap-around, or outward), split into chunks of about a millisecond's work (one page to
extract, or ~64 KB of indexed text) claimed by up to 16 threads in that order. Hits arrive on
the caller's thread in that order, page by page, with progress every 8 ms; the first hit
near the current page comes after its chunk alone. Past `max_matches` offsets (100,000 by
default) pages report only their count, so a one-letter query on 17,000 pages (3 M hits)
doesn't hold 24 MB of offsets; `find_on_page` gets a page's matches later. Cancellation is
checked per page and every 2 ms by the delivering thread.
- **Typing:** the index remembers the last 8 queries with the pages each searched and hit. A
  query that narrows one of them (same options, literal, contains it; for whole words, starts
  with it at a word boundary) skips the pages that one searched without a hit. Deleting a
  letter goes back to an earlier query's pages.
- `Document::search` (the old page-list API with rectangles) now runs on `find`.

**Memory outside the index** found on the way: hayro-syntax cached every interpreted page's
decoded content stream in the shared page (the Arm manual: ~700 MB after one search); text
extraction now interprets a detached copy (`Page::detached`, `vendor/README.md`). The lazy page
tree still keeps each resolved page (~7 KB a page, 124 MB for the Arm manual after a full
pass).

## OCR: text in scans and images

**Engines** (`crates/ocr`, measured in `crates/ocr/README.md`): Apple Vision on macOS and
iOS (about 0.7 s per 300 dpi page here, word F1 95–99.7% on the OCR benchmark, Arabic 99.6),
PP-OCRv6 small through the pure-Rust `rten` runtime elsewhere and as Apple's fallback for
vertical CJK. ocrs is excluded (CC-BY-SA models); Tesseract isn't linked.

**Apple Vision behind the `Engine` trait (native framework).** On macOS and iOS the OS ships a
text recogniser that is faster and at least as accurate as the best permissive pure-Rust option
on Latin text, and better on Arabic, with no model download. It is used through
`objc2-vision` (Zlib/Apache/MIT) inside `crates/ocr/src/vision.rs`, only for
`cfg(target_vendor = "apple")`. Everything else (layout, boxes, filtering, JSON) is shared Rust,
and PP-OCR via rten is the portable engine.

**Models.** The macOS app ships none: Vision needs no files. PP-OCR models (Apache-2.0,
31 MB for detection + recognition, 52 MB with Arabic and orientation) are fetched with
`crates/ocr/scripts/fetch-models.sh` into `$READER_OCR_MODELS` or `~/.cache/reader-ocr/models`;
`BUNDLE_OCR_MODELS=1 scripts/bundle-macos.sh` copies det + rec into the app
(`Contents/Resources/ocr-models`, found automatically). Linux and Android builds need the
models next to the binary or in that cache; a download-on-first-use step is still to build.

**Where the logic lives.** Core decides what to recognise and how words merge, so the CLI and
mobile get the same behaviour (`crates/core/src/ocr.rs`; `reader-core`'s `ocr` feature adds
`OcrEngine`, the adapter to `reader-ocr`):
- **What:** the whole page when it has no text and images cover most of it; otherwise each
  image of about an inch or more whose area the page's own glyphs cover less than 10%. Images
  under an invisible text layer (render mode 3, an OCR layer a scanner or archive added) are
  skipped.
- **Merge:** OCR words overlapping native words (IoU > 0.5) or with their middle on a native
  glyph are dropped. Each OCR block goes into reading order before the first native line
  below its top in the same column (else the first line below it, else the end). Hyphenated
  line ends join for copy and search. OCR lines are marked (`TextLine::ocr`) and otherwise
  behave exactly like native lines: hit-testing, word and line selection, highlights, copy,
  search.
- **When (app):** pages on screen first, then two either side, on one background worker;
  a page that scrolls away is cancelled and asked for again when it returns. A small
  "Recognizing text…" note sits in the page's corner while it runs. Results stay in memory
  per document (no disk cache yet).

## PDF writer: lopdf in reader-ops (reports read through hayro)

**Choice.** Commands that write PDFs (split, merge, pages, rotate, crop, compress, decrypt,
encrypt, metadata, stamp, number, images-to-pdf, redact) use [lopdf](https://github.com/J-F-Liu/lopdf)
0.47 (MIT) in `crates/ops` (`reader-ops`). Structure reports (fonts, images, annotations,
links, outline, forms, attachments, layers, security) read through the same hayro parser and
interpreter as `reader-core`. `reader-core` stays read-only.

**Evaluated** (2026-11-27):

| Writer | Licence | What it is | Verdict |
|---|---|---|---|
| lopdf 0.47 | MIT | Parses and writes whole documents; editable object graph; encryption both ways (RC4, AES-128, AES-256 R6); object and cross-reference streams; incremental saves | **Chosen** |
| pdf-writer (typst) | MIT/Apache-2.0 | Fast low-level writer, no parser | Every transform would need a copier from hayro objects into it, plus our own encryption: more code for the same result |
| krilla | MIT/Apache-2.0 | High-level creation (text with embedded, subset fonts; images); embeds existing pages as XObjects through hayro-write | Annotations, links, form fields and outlines don't survive page embedding, so no split/merge. A good fit for future creation features (stamps in any script with embedded fonts) |
| hayro-write | MIT/Apache-2.0 | Existing pages as XObjects for pdf-writer | Same limits as krilla's page embedding |

**Why lopdf.** It edits at the object level, so pages keep their annotations, links, form
fields, layers, attachments and metadata, and in-place edits (rotate, crop, metadata,
encrypt, stamp) leave the rest of the file as it was. Encryption works both ways, the licence is
permissive, and it is pure Rust. Measured on Linux (Ryzen 9 9950X3D) and the M5 Max: it loads
every corpus file in 1–10 ms, except the 300k-object Adobe and ISO specs (about 250–330 ms).

**Costs, and what we do about them.**
- Eager load: every object is parsed up front. That is fine for writing, where everything gets
  written anyway. For reading, reports go through hayro, which is lazy, already used by the core,
  and recovers more broken files.
- Recovery: lopdf fails on 2 of the 13 broken-corpus files that hayro opens (truncated at 50%,
  zeroed blocks). Writing commands retry with lopdf's reconstruction, then report
  `invalid_pdf`; reading commands still work on those files.
- No linearization: the `linearize` save option is not implemented in lopdf 0.47, so
  `optimize --linearize` says `unsupported`.
- Every written file is opened again with `reader-core` (and its page count checked)
  before it is reported; the tests also run `qpdf --check` on outputs when qpdf is installed.
- **Memory: the whole document is held, and much more than its size.** `ossuary rotate -p 1`
  (one page changed, the whole file written) on the M5, load ~10, median of 3, peak physical
  footprint: attention (2 MB) 0.03 s / 39 MB; Pro Git (18 MB) 0.04 s / 75 MB; PostgreSQL manual
  (15 MB, 3,120 pages) 0.11 s / 180 MB; PDF reference (31 MB, 334k objects) **0.67 s / 952 MB**.
  That is about 30 times the file for an object-heavy file, against our rule of never letting
  memory explode. Writes aren't on the viewer's path, so this stands for now; huge-file writes
  need a streaming or lazy writer later. In-place edits (rotate, crop, metadata, stamp) could
  append an incremental update that touches only the changed objects; split/merge could copy
  objects reachable from the chosen pages on demand through hayro.
- On speed, the startup research's figure for lopdf (`Document::load` 113 s on the PDF
  reference, 57 s on the PostgreSQL manual) doesn't hold for lopdf 0.47 as reader-ops uses it:
  0.67 s and 0.11 s above, end to end including the write, which matches the CLI agent's ~240 ms
  on Linux. Which lopdf configuration gave the 113 s isn't recorded; the measurement here is the
  one that applies to us.

## Naming

The working product name appears only where AGENTS.md lists it; crates, modules, folders and
schemas stay generic.
