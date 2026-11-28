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
- **Large 1-bit masks are decoded at the size they're drawn** (`vendor/hayro-interpret`). The
  memory plan's counting allocator (`reader_core::memtag`, the desktop's `alloc-stats`
  feature) showed the 3 GB peak of switching through ten heavy files was not many renders at
  once (capping recordings and whole-page renders at 2 at a time didn't lower it) but single
  calls: every preview, tile recording or render of the USGS map's page held ~820 MB, its
  24765x29060 stencil expanded to a byte per pixel. Box-filtering the packed bits to the drawn
  size, a row at a time into one reused buffer: that page's preview 808 → 122 MB peak and
  0.36 → 0.20 s, 1x 0.42 → 0.24 s, 2x 0.48 → 0.35 s (M5). Counting
  builds log any record or render over 50 MB (`heavy:`) with its document and page.
- **Tiles of a page too big to record draw two at a time.** Zoomed in past ~5x the USGS map's
  stencil is drawn at its own size, so it isn't reduced: recording the page passes the list's
  192 MB and is given up, and every 512-pixel tile then interprets the whole page, expanding the
  720 MB mask for its window (~1.2 GB each), on up to eight workers at once. Such a list entry is
  marked `heavy` (given up for its size or drawing budget, not for an unsupported feature, so
  soft-mask pages like Tisséo aren't held back) and its tiles take one of two slots
  (`HEAVY_AT_ONCE`), a cancelled tile leaving the queue. M5, the SIM 3267 zoom loop (GPU off):
  the highest live 5.8 -> 3.7 GB, the worst cycle's footprint 7.2 -> 4.2 GB; the 636% view
  finished 21-22 s after the last zoom change, against 23 s and one run not finished in 40 s
  without the gate. Decoding only a tile's rows and columns of the mask would end it
  (`docs/deferred.md`).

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
display lists, on in the app with `READER_GPU=1`; why vello rather than vello_gpu, fidelity,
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

## Back and Forward

- **Per tab, as in a browser** (`apps/desktop/src/nav.rs`): before each jump the view is kept
  (the page at its top-left, the point there in page space, the zoom and fit), at most 100 per
  tab; Back and Forward walk them and restore the view at once (no animation), through the usual
  scroll clamping and centring; a fit is worked out again for the window as it is now. Scrolling
  never keeps a place, Home and End don't either, and a jump after going back drops what was
  ahead. A jump keeps the place only if the view moved.
- **Jumps** go through `nav::jump` around `App::go_to_page`: a link followed, an outline entry,
  Go to Page, a thumbnail (a grid of pages should jump through it too). A search hit keeps the
  place only when reaching it scrolls (the hit was off screen), and a run of ⌘G or ⇧⌘G is one
  place: the one before the run, as long as the view is where the last hit left it.
- **Links** within the document are followed by a click (a press and release without a drag,
  so selecting text across a link still works), not in markup mode. `Document::links` reads a
  page's link annotations with `GoTo` actions or destinations, resolved as the outline's are;
  the app reads them the first time the pointer is over the page (cached per document shown) to
  show the pointing hand, and rebuilds the view only when that changes.
- **Web and mail links** (`http`, `https`, `mailto` in a `URI` action) open with the system's
  handler on a click (`open_url.rs`): `NSWorkspace` on macOS, the desktop portal's
  `OpenURI.OpenURI` on Linux off the UI thread (`xdg-open` without a portal); Windows later. The
  address shows in a pill while the pointer is over the link, so it's seen before the click.
  Nothing else opens: not `file:` (other PDFs included), `javascript:` or any other scheme,
  nor addresses with spaces or control characters; Launch, `GoToR` and JavaScript actions aren't
  even read. A link that won't open says "(not opened)" in its pill. In markup and Crop modes
  links aren't followed and show no pill. Pills over the pages stack (`chrome::pills`), the
  link's on top, so one never covers another. Scripted runs and
  `READER_LINKS_DRY=1` only trace what would open.
- **Keys and menus:** ⌘[ and ⌘] on macOS (Preview's), Alt+Left and Alt+Right elsewhere (the
  browsers' there; plain arrows still scroll), mouse buttons 4 and 5 everywhere (the root's
  `on_button`). View ▸ Back and Forward after Go to Page, in the `menu.rs` table with tool ids
  `back` and `forward` (not in the default tools row), greyed out with nowhere to go.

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
- **When (app):** pages on screen first, then two either side, on two background workers;
  a page that scrolls away is cancelled and asked for again when it returns. A small
  "Recognizing text…" note sits in the page's corner while it runs. Results stay in memory
  per document and in the on-disk OCR cache.
- **Two workers cost memory, one costs speed: two workers, speed wins (the owner, 28 November).** With Vision, a
  second worker reads the first three pages of Codex Gigas (scans) about 0.3 s sooner and leaves
  ~100 MB more behind for good. M4, perf builds without LTO, 3 launches each, 25 s after opening:

  | | CPU tiles, end | GPU pages, end | third page read |
  |---|---|---|---|
  | two workers (main) | 834-870 MB | 1,031-1,046 MB | 1.09-1.39 s |
  | one worker | 744 MB | 943 MB | 1.35-2.15 s |
  | `760d2aa` (one worker, before ocr-speed) | 734 MB | 837 MB | 0.83-0.92 s |

  What doesn't bring the memory back with two workers: workers that end their thread after 5 s
  idle (both exit; 837 / 1,037 MB), one Vision call at a time with the renders still in parallel
  (879 / 1,033), dropping a worker's render caches or trimming the heap after each page
  (828-857 / 1,028-1,046), no OCR cache (853 / 1,043). So it isn't Vision's per-thread or
  per-request state, nor data we hold: most likely two pages' 300 dpi renders and buffers in
  flight at once leave the allocator's regions fragmented, which the allocator work in
  `pdf-reader-research/memory-measurements.md` may change. **Decided: two workers; speed wins.**
  Re-measured under the allocator change in `perf-mem` (`docs/deferred.md`).

## PDF writer: our own streaming writer in reader-ops (lopdf dropped)

**Choice.** Commands that write PDFs go through `reader_ops::edit::EditDoc`: inputs are read
lazily through hayro-syntax (the parser reader-core uses: memory-mapped file, cross-reference
table up front, objects parsed when asked for), edits live in an overlay of changed and new
objects, and saving streams objects one at a time to a buffered file with a fresh cross-reference
section (table or stream, object streams packed and compressed in parallel), then fsync and
atomic rename. Stream data is copied as stored (no decode, no re-encode) unless the command must
change it (compress, encrypt and decrypt, stamp and redact content). Encryption (AES-256 R6,
AES-128 R4, RC4-128 R3) is ours, on the `aes`, `sha2` and `md-5` crates; decryption is hayro's.
lopdf is no longer a dependency of the product; it stays a dev-dependency that builds test
fixtures, so the tests don't check our writer against itself.

**Why not lopdf any more** (chosen earlier on 2026-11-27 for its object-level editing; see this
file's history): it parses every object up front and holds the whole document, about 30 times
the file size for object-heavy files. Measured on Linux (Ryzen 9 9950X3D), wall time and peak RSS,
before (lopdf) / after (streaming) / qpdf doing the same:

| | Before | After | qpdf |
|---|---:|---:|---:|
| PDF reference (31 MB, 334k objects), rotate all pages | 0.66 s / 884 MB | 0.46 s / 118 MB | 1.74 s / 533 MB |
| same, rotate page 1 in place | 0.66 s / 928 MB | 0.04 s / 68 MB | – |
| PostgreSQL manual (3120 pages), stamp all pages | 8.25 s / 202 MB | 0.22 s / 52 MB | – |
| 1 GB scan (1920 pages), merge with itself | 2.23 s / 7972 MB | 0.31 s / 28 MB | 0.39 s / 60 MB |
| 1 GB scan, rotate page 1 in place | 0.88 s / 3959 MB | 0.00 s / 15 MB | – |

Full table in `docs/cli.md` (Speed, writing). Memory now depends on the object count (the
renumbering map, the parser's cross-reference table) and on what a command must hold, not on the
bytes of the input: a 1 GB scan rewrites in 21–32 MB, the 334k-object reference in about 120 MB.

**How memory stays bounded.**
- Objects are parsed on demand and written immediately; only their offsets stay.
- Stream bytes are borrowed from the map, written, and their pages handed back to the system
  (`madvise(DONTNEED)`). Loops over pages and object walks hand mapped pages back every 128
  pages, because reading dictionaries faults in the file around them (on a scan: image data
  nobody asked for).
- Copied stream data (decrypted, recompressed, encrypted) is held one batch at a time; batches
  shrink when they copy more than 16 MB.
- Image recompression (`compress --images`) decodes a batch of pages at a time and spills the
  JPEGs to a temporary file that the save reads back, memory-mapped.
- Planning a new page list (split, merge, pages) reads single dictionary keys for inherited page
  attributes instead of converting page-tree nodes with thousands of kids.

**Costs.** The writer is about 3,000 lines we maintain. Repair of damaged files is hayro's (it
opens all 13 broken-corpus files; lopdf failed on 2); a file whose cross-reference data had to be
rebuilt is never appended to, only rewritten, and a rewrite builds a fresh catalog and page tree
when the stored tree doesn't give the pages the parser recovered (cyclic trees, non-page kids).
Corrupt stream data is copied as stored: on the broken corpus, outputs pass `qpdf --check` except
where the input's own streams don't decode (zeroed blocks), which qpdf reports for the input too. Every written file is opened again with reader-core
and its page count checked before success is reported; tests run `qpdf --check` on outputs.

**Not yet:** linearization (`optimize --linearize` says `unsupported`; the lazy writer makes it
feasible, it needs an object-ordering pass and hint tables). Decrypting the 1 GB scan still
peaks at about 150 MB (qpdf: 34 MB), because hayro decrypts a stream into a copy whose source
pages we can't release one by one; the periodic release bounds it.

## Editing API: operations on a document (for the CLI now, the app later)

`reader-ops` has no UI dependency and builds for macOS, iOS and Android like the core.
- **Operations are values** (`edit::Op`): `Rotate`, `Crop`, `Uncrop`, `Resize`, `SetMetadata`, `Stamp`, `Redact`,
  `SetPages` (select, reorder, delete, duplicate, combine documents), `ReplaceImages`. They are
  applied to an open `EditDoc` with `apply`, which returns what the operation produced (stamp
  boxes, what a redaction removed). The CLI only parses flags into operations and save options.
- **Composable and previewable:** any number of operations can be applied before saving; reads
  (`get`, `page`, `inherited`, metadata) see the edits through the overlay, and `to_bytes` gives
  the edited document for the core to render, a preview that doesn't touch the file.
- **Previews without serialising:** `EditDoc::overlay` gives the edits as the objects an
  incremental update would append (changed objects with their numbers, new ones and pages of other
  documents with fresh ones; a new page list adds a flat page tree and catalog, its pages carrying
  what they inherited), in memory. `Document::with_overlay` opens the original document with
  them in place, through `Pdf::with_overlay` in the vendored hayro-syntax: the file's bytes,
  cross-reference map and decoded object streams are shared, nothing is copied but the changed
  objects. The 500-page Pro Git with a page turned, two swapped and one deleted: 7 ms for the
  overlay, under 1 ms more for the preview with every page size. Pages of another document are
  copied into the overlay (their objects only, not that document's tree). `EditDoc::page_keys`
  tells which pages an edit changed, so a viewer keeps what it rendered for the others.
- **Undo and redo:** the document keeps the list of operations; `undo` rebuilds the overlay from
  the remaining ones (cheap: the overlay holds only changed objects), `redo` reapplies. A failed
  operation changes nothing and isn't recorded.
- **Saving:** an incremental update by default when the policy below allows it, a full rewrite on
  demand (`SaveMode`), always atomic, with a `SaveReport` saying which and why. Compression and
  encryption are save options, not operations, because they rewrite every object.

## Editing in the app

- **Images dropped as pages go into the page tree in place.** `Op::InsertImages` makes each
  page with the images code `from-images` uses (JPEG as it is, PNG lossless with its alpha; the
  page the image's size at its recorded resolution, else 72 dpi, between an inch and 200 inches)
  and links the pages into source 0's own tree (the parent's `Kids`, the `Count`s above), so an
  incremental save appends only them, where inserting a PDF (`SetPages`) rewrites. Picks of
  source 0 index the edited list (`EditDoc::source_pages`), so later page edits keep the new
  pages; once the page list has changed, dropped images come in as another source, as PDFs do.
  Page keys hash the page object, not its index, so pages after an insertion keep their pixels.
  A document made from images dropped on an empty window lives in the cache as an untitled tab
  until saved (Save asks where; closing asks to save; not restored with the session).
- **A tab shows a preview, not a file.** The first edit opens the tab's file a second time as an
  `EditDoc` (lazily, as the CLI does); every edit, undo and redo then replaces the tab's document
  with `Document::with_overlay` over the original (`apps/desktop/src/edit/`). Pro Git (500
  pages): a page turned in 4–6 ms, a page deleted or moved in 10–12 ms, overlay to laid-out view.
- **What an edit leaves alone stays rendered.** `EditDoc::page_keys` says which pages an edit
  changed; `PageRenderer::replace_doc` moves the other pages' tiles, previews and thumbnails to
  the new document's ids (a moved page keeps its pixels at its new place), and their recognised
  text goes with them. Display lists aren't carried yet: an unchanged page is interpreted again the
  next time it renders at a new scale.
- **Thumbnails are their own small renders** (fit to 160 × 160 pt, at most 320 px on a 2x
  display) through the same renderer and byte budget as the pages, only for the rows on screen
  and four either side, queued after the view's own work; none while the sidebar is closed.
- **Saving** follows the save policy below (`SaveMode::Auto` in place, a compact rewrite for
  Save As), then opens the written file and checks its page count before the tab switches to it.
  Undo history starts again after a save: the saved file is the new original.
- **Pages from other files** (drop on the sidebar, Insert from File…) are `EditDoc` sources; the
  preview copies only the inserted pages' objects. A blank page is a one-page PDF made in memory.
- **Markup is standard annotations** (`reader_ops::edit::annots`): Highlight, Underline and
  StrikeOut with QuadPoints (one quad per line of the selection, recognised text included), Text
  (a note, its text in `/Contents`), Ink, Square and Line with an open arrow at its end, each with
  `/C`, `/CA`, `/NM`, `/M` and an appearance stream drawn in user space (highlights multiply at
  40%), so every reader, ours included, draws them as they look here. Operations: `AddMarkup`,
  `EditMarkup` (keeps the annotation's object, author and popup), `DeleteAnnots`. Adding and
  changing append incrementally; removing rewrites (`removes_data`: the old annotation would stay
  in the file). The name and date live in the operation, so undo and redo rebuild identical
  objects. An annotation shows in 0.2–0.6 ms; the page keeps its pixels until it's redrawn, and
  its recognised text (`EditDoc::content_keys` leaves annotations out).

- **Redaction** is the CLI's engine: `edit::redact::images_under` finds and decodes the images
  under the areas (in each page's own file, placed through the page as edited now; an image an
  earlier redaction painted is taken as painted, so painting again can't bring back what that one
  removed), `Op::Redact` removes the text, pixels and annotations, and
  `edit::redact::leftover` extracts the text again. The app marks areas with the Redact tool or
  from search hits (the current one, or all once the search is done), asks in a `Dialog` with a
  danger button, applies, and checks the preview: a character left under a mark takes the whole
  redaction back (and off the redo list). Until saved, Undo brings it back. Saving a document
  with redactions is always a rewrite to a file beside the target whose text is extracted again
  (redactions followed by page moves, turns or crops were checked when applied) before it
  replaces the target. Vector graphics under a mark are covered, not removed (as in the CLI).
- **Forms** are filled where they are, without a mode (as in Preview): `edit::forms::fields`
  reads the AcroForm's terminal fields (read once on the opening worker, after the first page,
  and again after each edit), and `Op::SetFields` writes values where readers look (`/V`, `/AS`,
  `/I`) with an appearance stream for every widget, drawn from the field's `/DA` with the form's
  own fonts (an IRS form keeps its navy Helvetica Bold), so other readers and printing show the
  values without regenerating anything; `edit::forms::ensure_appearances` draws the fields that
  have a value but no appearance, for printing. A check box keeps its own on and off
  appearances; one without gets a check (a radio button a dot). Filling drops the form's XFA,
  which XFA readers would show instead of the values, and the usage-rights signature, which
  filling breaks; the AcroForm is what's filled. Fields get the accent wash and focus ring; a
  text field is typed in place (a Rune `text_input` over the widget, kept to `/MaxLen`), check
  boxes and radio buttons change on a click or Space, combo and list boxes open a rune-kit
  `Menu`. Each change is one operation, so one undo. Tab goes through the fields page by page
  in each page's annotation order (radio groups once); pages asking for structure order
  (`/Tabs /S`) get annotation order too. Values save as an incremental update.

- **Document edits** (Reduce File Size, Encrypt, Properties, Stamp, Number Pages) are dialogs,
  placed as `docs/design.md` says: File (Reduce File Size…, Encrypt…, Properties…), Edit and the
  thumbnails' menu (Stamp…, Number Pages…); off macOS, the titlebar's ≡ opens the same menus.
  The page's right-click menu keeps to what's under the pointer. No toolbar button.
  - **Reduce File Size** is the CLI's compress: `edit::compress::options` (a rewrite with object streams, identical
    streams merged, Flate at level 9) and, for Balanced and Smallest, `recompress_images` (images
    finer than 150 or 72 dpi scaled down and saved as JPEG at quality 75 or 60). A worker writes
    the copy beside the file and opens it to count its pages; the dialog shows the size before and
    after, and Save Copy… puts the copy where the save sheet says ("name (reduced).pdf"
    suggested; replacing the original only through the sheet's own Replace). Nothing is offered
    when it isn't smaller. The copy goes when the dialog does, or the app does.
  - **Passwords**: one Encrypt… item; on an encrypted file its dialog is Password, with Change
    Password and Remove Password. Encrypting and changing rewrite the file with AES-256 (the password both
    opens it and lifts restrictions, everything allowed); Remove Password rewrites it plain. An
    encrypted file asks for its password when it opens; the app keeps it in memory for the
    session only, and saving edits to an encrypted file encrypts it again with it (the save
    policy rewrites encrypted files). A separate owner password or restricted permissions the
    file had are not kept.
  - **Properties** edit title, author, subject and keywords as one `Op::SetMetadata` (undone like
    any edit, saved with ⌘S), with the modification date; the XMP packet, which Acrobat and
    macOS prefer, gets the same changes (`edit::xmp`: only those properties, the rest of the
    packet kept). Clearing a field removes it, so that save is a rewrite.
  - **Stamp** (a watermark across the page, or a stamp at one of nine places) and **Number
    Pages** (page numbers in four formats, or Bates numbers: prefix, digits, start) are one
    `Op::Stamp` each, on all pages or the ones selected in the sidebar, with the labels from
    `edit::stamp_labels` and `edit::number_labels` (shared with the CLI). The preview applies
    the edit to a copy of the document and renders the page in view small on a worker that
    takes only the newest request.

- **Signatures** (fill and sign, not certificate signing) are a Sign button in the markup row,
  after Arrow, the last of the annotating tools (`docs/design.md`; Edit ▸ Sign… and the tools
  row's Sign turn markup on and open its pop-up, `sign::start`): a pop-up of the signatures kept,
  each placed by a click on the page, and Create Signature…, a `Dialog` that draws one on a pad,
  types one or reads one from a picture. `edit::sign` makes them: strokes drawn smooth through
  the pad's points; typed text as the glyph outlines of Dancing Script (SIL OFL 1.1, bundled
  with its licence in `apps/desktop/assets`; only outlines go into a document, never the
  font); a picture drawn through the renderer, its paper taken out against the paper's own shade
  in 32-pixel blocks (so a photo's uneven light goes too) with the ink unmixed at its edges, and
  cropped. A placed signature is a `/Stamp` annotation whose appearance is the signature, turned
  against the page's rotation, so every reader shows and prints it upright; it doesn't touch
  the page content or any `/Sig` field, so certificate signatures (PAdES) can come later over
  it. Dragging a stamp moves it, a corner of the picked one resizes it with its shape kept
  (`Op::SetAnnotRect`: readers fit the appearance to the rectangle), ⌫ deletes it; each is one
  edit, saved as an incremental update. Signatures are kept in the app's data folder
  (`signatures/`, readable by the user only): a JSON description each, and a PNG for pictures.

- **Editing text** is the markup row's Edit Text, last after Redact (the tools that change page
  content together; proposed for the design agent). A page's text is glyph runs, not
  paragraphs: `edit::text::runs` reads each text showing operator as a line through its font
  as the renderer does (`hayro-font`: `ToUnicode`, encodings, glyph names; TeX's kerned word
  spaces read as spaces). A click opens one line for typing over itself, drawn as the edit will
  draw it (`text::preview`: the edit made on a copy of the document, its glyphs' outlines in the
  line's own font, hinted at the screen's size with the baseline on a whole pixel as the renderer
  does, and filled by the CPU tiles' rasteriser, `reader_core::fill_paths`), so the line doesn't
  change look, weight or place when editing starts or ends; a text field under it, unseen, takes
  the keys; after a change it stays over the page until the page is drawn anew
  (`tiles::page_current`: its GPU scene rebuilt, `gpu::Scenes::current`, or its CPU tiles landed,
  none provisional), so the old text never shows for a frame (checked at 60 fps in real windows); under it the font is
  named, or, before anything changes, which typed characters the embedded subset lacks (its
  program maps them to nothing or to an empty outline) and the standard font that will set them
  (Times, Helvetica or Courier in the line's weight and slant), or that a character can't be set
  at all. `Op::EditText` keeps every glyph before and after the change exactly, kerning and all,
  and re-encodes only the middle: in the line's font where it can, else in the substitute,
  switched with `Tf` and back, so the rest of the line keeps its font. There is no reflow: a
  longer line runs on, a shorter one ends sooner, and text after it on the same line (in the
  same text object, without a new position) moves with it. Turned or slanted text, Type 3 fonts,
  text without Unicode in its font, and text inside form XObjects can't be edited. An edit set
  partly in a substitute becomes separate runs. Saved as an incremental update, so the earlier
  revision (with the old text) stays in the file; redaction is the way to remove text for good.
- **Adding images** (Edit ▸ Add Image…, with Sign, Stamp and Number Pages, tool id `image` but
  not in the default row; or a PNG or JPEG dropped on a page, where it's dropped, the page
  ringed in the accent while it's over it; `docs/design.md`) draws the image into the page's
  content, not as an annotation: an added picture or logo is part of the page, so it prints
  without "print annotations", survives flattening, and isn't listed with the comments, as with
  Acrobat's Add Image (signatures stay stamps, the fill-and-sign convention). `edit::picture`
  appends `/RdrImage <</Id (…)>> BDC q a b c d e f cm /RdrImN Do Q EMC` after the page's own
  content (closed in `q … Q` by `add_content`), the image an XObject made as `images_to_pdf`
  makes them (`images::image_object`: JPEG kept as it is, PNG losslessly with its alpha as a
  soft mask). The matrix is the page's own transform inverted times the image's rectangle as
  shown, so the image stands upright on turned pages. The marked section, found again by its id
  also in a saved file, is how a later edit moves or resizes it (its `cm` rewritten) or removes
  it (the section dropped; the XObject goes with the next rewrite). It's placed at the size its
  file records (at most half the page), centred where it's dropped or in the page in view,
  then picked in markup's Select, sharing the signatures' frame, drag and corner resizing
  (`sign::dragged`, `frame`); ⌫ removes it. A press that doesn't travel 3 view points (`sign::DRAG`:
  a click's jitter) moves nothing, and a drag that ends where it started records nothing, for
  images, signatures and annotations alike, so no step is an empty edit. Each step is one edit
  (`Op::AddImage`, `MoveImage`, `RemoveImage`; the file's bytes shared by undo, not copied),
  saved as an incremental update. Images the page itself draws are picked too (next bullet).
- **The page's own images** (as Acrobat's Edit PDF does for images) are picked with markup's
  Select under any annotation, with the same frame, handles and drag; ⌫ removes one. Each is one
  edit (`Op::MovePageImage`, `RemovePageImage`; `derringer edit-image` in the CLI), by page and
  the image's place among those the page draws, the order `derringer images` lists them in
  (checked to agree on the corpus: images in hidden optional content are left out, as the
  renderer leaves them out). `edit::page_images` walks the content with the graphics state into
  form XObjects (not into patterns, Type 3 glyphs or annotations, whose images aren't picked)
  and changes only that one paint; the image itself is never written again.
  - *What moves:* the outermost `q … Q` block or form around the paint that paints nothing
    else, so a clip or soft mask set in it goes along (Word's `q re W n q cm /Im Do Q Q`
    figures move with their clip); else the paint alone. Moving rewrites the block's own leading
    `cm` (the usual `q w 0 0 h x y cm /Im Do Q`) or wraps it once in `q cm … Q`, so moving it
    again rewrites the same matrix. The matrix keeps the image upright on turned pages: it's the
    page-space move conjugated by the transform in force.
  - *Clips:* a clip that leaves the page showing doesn't count. A rectangle around the image set
    outside what moves (a form's box, the page's text area) stays put and only limits where it
    can go (the drag stops there; the op refuses a box past it). A clip that cuts into the image,
    any other shape, a soft mask or text clip set outside what moves, or a rectangle holding it
    where it is, makes it removable but not movable; the app says so in a pill when it's picked.
  - *Never other pages or uses:* the page's content is written as a new stream of its own (pages
    sharing a content stream keep theirs), and a change inside a form goes into a page-local
    copy of the form and of each form around it, registered under a new name, with only that
    `Do` pointing at it. A content stream that doesn't parse to its end isn't rewritten.
  - *Saving* follows the save policy: an incremental update. Removing an image, even its last
    use, doesn't make the save a rewrite: as with editing text, the image stays in the earlier
    revision and its object stays in the file until a rewrite (Save As, `compress`) drops it as
    unreachable; it isn't a way to take content out for good (redaction is).
- **An incremental save with nothing changed appends nothing.** It used to append an empty
  cross-reference section, which made the file invalid (⌘S on an untouched document in markup
  mode); the app also skips writing a tab with no unsaved changes.
- **An edit never blanks a page.** Every edit gives the tab a new `Document`, and the GPU's page
  scenes were keyed by document, so after an edit no page had a scene until it was built again:
  a frame or two of white pages (seen frame by frame in real windows: highlights, undo and redo,
  form fields, text edits, moving images, redactions, scans, soft-mask pages). `Scenes::replace_doc`
  now does what the CPU tiles already did: pages the edit didn't touch keep their scenes under
  the new document (no rebuild), a changed page keeps drawing its old scene until the rebuilt one
  replaces it in one frame (the compositor waits for the GPU on a new scene), and a page the CPU
  draws stays the CPU's, with its old tiles up until the new ones land. The old document keeps
  its scenes, so an undo, which goes back to it, draws at once (4 ms, not 32 ms with a rebuild);
  that costs memory until they age out of the 24 kept: 184 MB against 173 MB after twelve rounds
  of highlight, undo and redo on attention.pdf. Speed first. `scripts/flicker-check.sh` records a
  real window frame by frame and flags blank or blurred frames (scenarios in `scripts/flicker/`).
- **Crop hides, Redact removes.** A crop sets the crop box: what's outside is still in the file,
  and the crop row says so. One page-space box (from the shown page's top-left) goes to every
  chosen page, clipped to each; pages it misses are skipped. Fit to Content and `derringer crop
  --auto` share `edit::crop::content_bounds`: the page rendered at up to a pixel a point (under
  16 M pixels), anything darker than 245 counting. Reset Crop (`Op::Uncrop`) removes the crop box,
  or sets it to the media box when the page would inherit one.
- **Page sizes without touching content.** `Op::Resize` puts a page's visible part on new paper:
  a media box `[0 0 w h]` in the page's own units (divided by UserUnit, swapped for /Rotate 90 and
  270, the paper turned to the page's orientation), and two new content streams around the
  page's own, as stored: `q s 0 0 s tx ty cm x y w h re W n` before and `Q` after (the old visible
  box clips, so what was hidden stays hidden). Nothing is decoded or re-encoded. The crop, bleed,
  trim and art boxes and /Thumb go; annotations' /Rect, /QuadPoints, /L, /Vertices, /CL, /InkList
  and /RD move with the content. Scale to Fit matches the print layout's fit (checked against
  `print_document`'s pixels); Keep Size centres at 100%. Crop, Reset Crop and resize remove nothing,
  so they save incrementally; printing already bakes a crop in (`needs_rewrite`: "cropped pages").
- **Folding the outline is a view state.** The sidebar starts from each entry's open state in
  the file (`/Count` positive), and folding or unfolding changes only the view
  (`apps/desktop/src/outline.rs`): the document isn't dirtied, nothing is written, and the
  session keeps what the reader folded per document (`session.json`, `folds`, while the outline
  has the same number of entries). An edit of the tree (add, rename, move, nest, delete, retarget)
  writes the whole tree, and then each entry's `/Count` sign is the sidebar's folding at that
  moment; until then the file's own signs stay as they were. The filter is a view too: it lists
  the matches and their ancestors over the folding, and Esc gives the folding back.
## Printing: a print-ready PDF, the system's own print path and dialog

Research and the reasons: `pdf-reader-research/printing.md` (2026-11-27). The core makes one
print-ready PDF per job (`reader_ops::print`), and each platform hands it to its own print path
through its own dialog. There is no print dialog of ours.

- **The job** (`print_document`, also `derringer print`): only the job's pages, in order;
  annotations flattened into the page content by the print rules (drawn when the Print flag is
  set and Hidden isn't; NoView doesn't stop printing, so a print-only watermark prints; pop-ups
  don't), with the matrix of ISO 32000 §12.5.5 and NoRotate kept upright; form fields drawn with
  their values (`forms::ensure_appearances`, which also redraws a form marked
  `NeedAppearances`); nothing interactive left (no annotations, form, XFA, JavaScript, actions,
  outline, tags, attachments), so no filter downstream can drop or redraw form data; the crop
  box as the page, rotation and `UserUnit` baked in; a fresh, decrypted rewrite without object
  streams. hayro's screen rules (it skips Hidden and NoView and ignores Print) are left alone:
  the print rule lives only here.
- **A catalog of its own** (`EditDoc`'s `st.root`, set by the job as by images to PDF): the
  writer then writes that catalog as it is and skips page reassembly (`assemble::plan`), even
  with a new page list or several sources. So any edit that sets `st.root` must build its own
  page tree, with every page's `/Parent`, and carry whatever else the catalog needs; the job
  builds a balanced tree (`print::page_tree`).
- **Comments and markups** (on by default): off leaves out notes, highlights, drawings and
  shapes; stamps, watermarks and form values still print (Acrobat's "Document and Stamps").
- **Layers** print in their print state: the default configuration, with the Print event's
  usage (`/AS`) applied. A page whose content can be in a layer that is off for printing is
  printed as an image (CoreGraphics draws hidden layers; printers' interpreters vary). Stripping
  the hidden content instead would keep such pages vector (later).
- **Permission:** no print bit refuses; "low quality only" prints as 150 dpi images.
- **Print as image** (off by default): every page drawn by our renderer at 300 dpi, in bands,
  grey when nothing on it has colour, spilled to a file so memory stays bounded. On macOS it is
  a switch in the print view (our rendering drawn instead of the PDF page).
- **Layout** (`print::place`, one function for every platform that lays pages out): shrink
  oversized (default: a page that fits the paper prints at its size, centred on the paper;
  larger ones shrink to the printable area), fit, actual size, a percentage; auto-rotate turns
  pages whose orientation differs from the paper's a quarter counter-clockwise (IPP's
  landscape), always the same way, so two-sided printing keeps its edge.
- **Cost:** about a copy of the pages. The 17,150-page Arm manual in 1.3 s and 317 MB (most of
  it opening the file), the 1 GB scan in 0.33 s and 28 MB (Linux).
- **Checked** pixel for pixel against our render of the source with screen rules on the corpus
  (identical on 1,500+ pages where every annotation prints), and with `qpdf --check`.

**Per platform** (`apps/desktop/src/print/`, behind the `PrintPath` trait). Nothing is written
before a dialog opens; huge files cost about their own bytes, not a copy (research:
`pdf-reader-research/printing-fast.md`).
- **The file printing as it is** (`print::needs_rewrite`): one source, no edits, not encrypted,
  a sound cross-reference table, no form fields, no layer off for printing, no crop box or
  UserUnit, and no annotation that prints (Print flag, an appearance; links and pop-ups never
  print). CoreGraphics and CUPS's filters draw page content only and draw hidden layers, so any
  of these needs our writer. The check reads single dictionary keys: 0.33 s for the Arm manual's
  177k link annotations (Linux), run on a worker while the dialog is up.
- **macOS:** `NSPrintOperation` as a sheet on the window, the system panel with its preview, and
  an accessory with our two options (Comments and Markups, Print as Image). ⌘P takes an APFS
  clone of the file (`clonefile`) and opens it; the panel opens at once, and its preview asks
  only for the pages it shows, each made print-ready on demand (a one-page job, a few ms) and
  drawn by CoreGraphics where `place` puts it in the paper's imageable area. On Print the view's
  `beginDocument` (the job's pass: `preferredRenderingQuality` `.best`; the preview's is
  `.responsive`) cancels AppKit's own job and, once per click, a worker hands the spooler a file
  with `PMPrinterPrintWithFile` and the panel's settings:
  - every page, printing as it is, fitting the paper, at 100%: the clone, untouched;
  - otherwise our writer, the chosen pages only, sent with no range (the hand-off ignores
    PrintCore's page fields, and a range covering the whole file makes cgpdftopdf draw every
    page again: minutes for 17k pages); pages larger than the paper laid out on it, and the
    panel's Scale applied by us (the hand-off ignores the page format's scale).
  CUPS applies copies, two-sided, odd/even and page order to the file (checked: `IPP_COPIES`,
  `IPP_SIDES`, 5 of 10 pages, the reverse order). The panel's Save as PDF gets the same file at
  its location; other destinations (PDF workflows) let AppKit draw the view, as does anything
  failing before the hand-off. Each job leaves AppKit's cancelled 7 KB job in CUPS's history.
  The clone, the preview's pages and written jobs are removed when the job is handed over or the
  panel closes, and files a killed run left are swept at the next ⌘P. AppKit, CoreGraphics,
  PrintCore and the objc2 crates (Zlib/Apache/MIT) are the platform's own; no library is bundled.
  AppKit puts each page's rect at the printable area whatever the margins say, so the view's
  pages are the printable area and drawing shifts back to the paper's corner.
  - Measured on the M4 (quiet, the Arm manual): ⌘P to the sheet 0.78 s (opening the clone
    0.26 s, the first preview page at 0.44 s, drawn in 2 ms); the W-4 0.47 s. Print to the
    printer having it: 1.34–1.44 s for all 17,150 pages, byte-identical to the original
    (submitting 129 MB to cupsd 0.62–0.65 s, on the worker); pages 100–120: 0.42 s (our 21-page
    job). The old way (every page drawn by AppKit) took 73 s and 1.1 GB for all pages.
- **Linux:** the desktop portal's `Print` over D-Bus (zbus, as Rune's file dialog):
  `PreparePrint` (modal, parented: `x11:XID`, or on Wayland the window exported with
  xdg-foreign v2 on its own connection), then the job written with the dialog's pages and scale,
  each page laid out on the chosen paper so CUPS has nothing to scale again, straight into a pipe
  passed to `Print` (no file of ours; the portal copies it as it arrives). Always our job, even
  for every page: CUPS's pdftopdf costs time and memory in proportion to the whole file it gets
  (the original Arm manual: 14 s and 1.7 GB; our job: 10 s and 0.5 GB). CUPS applies copies,
  collation, odd/even, page order, pages per sheet, two-sided, colour and tray. No portal: Save
  as PDF, with a note. GNOME's and GTK's portal backends (50, 1.15) ignore `has_current_page`,
  so their "Current Page" stays greyed; we pass it for backends that read it.
  - Checked (`scripts/linux-nested/print.sh`, nested GNOME 50): the dialog parented to the
    window through xdg-foreign, the test printer picked and Print pressed in it, all pages and
    then pages 2-3 typed into it; the printer received our pages pixel for pixel through the
    pipe, and no `page-ranges` went along. Ctrl+P to the portal request: 18 ms.
- **A headless run never prints** (`--snap`, scripts): Print… says so in the status pill and
  returns. Nobody can answer the system's dialog there: macOS's panel waited some 1,000 s for a
  reply before reporting "printed: false", and without a window even the unattended operation
  (`READER_PRINT_TO`) doesn't print. Checked by `apps/desktop/tests/headless_print.rs` (⌘P in a
  headless run, back in about 2 s).
- **Windows** comes with a Windows machine to test on: our renderer's pages into Direct2D's
  print control behind the same trait (the research, §1).

## Save policy: incremental updates and rewrites

- **Incremental by default** for edits that change a few objects (rotate, crop, uncrop, resize,
  metadata set, stamp, number) saved in place: the final state of each changed object is appended, with new
  objects and one new cross-reference section. One section per save, never one per undo step
  (the overlay holds net changes).
- **Never append when data is removed:** redaction, removing metadata (`--unset`, `--clear`,
  `--strip-xmp`), removing pages, encrypting and decrypting always rewrite, because the old
  objects of an appended update stay in the file and can be recovered. Operations declare this
  themselves (`Op::removes_data`), and `--incremental` is refused for them, so it can't be
  overridden by mistake. Tests check that the removed bytes are absent from the output,
  compressed streams included.
- **Compaction:** a save rewrites instead of appending when replaced objects from earlier updates
  make up 25% of the file, or the file already has 10 update sections. 25% caps the waste at a
  quarter of the file, the point where paying for one rewrite costs less than carrying the dead
  bytes in every copy and every open; 10 sections caps the chain a reader walks on open.
- **Save as / export** (writing to another path) rewrites compactly unless `--incremental`.
- **Signed documents** (a signature field with a value) are saved incrementally, even to a new
  path, so existing signatures stay valid; the write report counts the signatures. A rewrite the
  policy forces (removing data) warns that it invalidates them.
- **A damaged file is always rewritten, never appended to.** When reading it needed repairs
  (`Document::repairs`, from hayro-syntax's `Pdf::repairs`: the cross-reference table rebuilt by
  scanning, a stream's /Length wrong, a page tree whose counts lie, an unreadable object stream,
  the file's end missing), every save of it is a full rewrite: Save after an edit, Save As,
  Save Repaired Copy… and `derringer repair`. An update appended to a damaged file would
  carry the damage forward, and the read-back that checks every save before it replaces the
  file would trip on the damaged original's own cross-reference data. The rule sits before the
  signed rule: a signed damaged file is rewritten too (the CLI warns that this invalidates
  the signatures), and `--incremental` doesn't override it. Opening a damaged file doesn't mark it changed (closing never asks); the app
  shows a quiet notice with Save Repaired Copy… instead. A repaired copy is checked against the
  repaired reading (every page, each page's content, every form field) before it replaces
  anything; one that would drop a page (one listed twice in the tree, say, which the writer
  can't carry yet) is refused, never written short. Finding repairs costs a sound file nothing:
  the engine notes them only on its repair paths.
- **The report** (`reader.write/1`) gives each output's `mode` (`incremental` or `rewrite`) and
  `reason`.

## Never losing work: a journal of unsaved edits, and saves that can't tear

Silent data loss is the second most common complaint in reviews of PDF readers. Two halves:

- **A recovery journal** (`reader_ops::edit::journal`, the app's `recovery.rs`). Each edited
  tab's unsaved operations, the same `Op` values undo replays (serializable since this; bytes as
  base64), go to `<data>/recovery/<hash of the path>.journal` in the app's data folder
  (`brand::BUNDLE_ID`). It names the file by identity (path, size, modified time, SHA-256 of
  its size and first and last 64 KiB) and the other documents pages came from (by identity, or a
  blank page's few bytes). It's written on a thread of its own a second after the last edit (five
  at most during a stream of edits), whole each time: a temporary file, synced, renamed over the
  last, the folder synced, under a header with the body's SHA-256 and length, so a journal read
  back is always complete or refused. Rewriting it whole is simpler than appending records and
  fast enough (a journal is the operations, not the document; added images are the big part).
  Saving deletes it, Don't Save deletes it, and undoing back to the saved state deletes it. Folder
  0700, files 0600: a journal holds what was typed.
- **Encrypted documents aren't journaled** (`journal::allowed`; `Journal::of` refuses them): form
  values, text edits and notes there may be secrets, and a journal would keep them in clear on
  disk. Until journals are encrypted themselves (deferred), their unsaved edits live only in
  memory, as before. A document with pages from an encrypted file counts as one. Once saved
  decrypted (Remove Password), it's journaled again.
- **After a crash or a kill**, once the first page is on screen (the only startup cost: one
  directory listing, on that thread), journals whose process is gone are offered back in a
  dialog: per document, how many changes and when, Restore or Discard. Each found journal is moved
  to a name of its own first, so this session's journal of the same file can't replace it before
  it's answered. Restore opens the file as it is and replays the operations into the tab's
  history, unsaved: the tab shows Edited, and they can be reviewed, undone or saved; nothing
  touches the file until Save. A file that changed on disk since (size, hash or modified time
  differ) is said so in the row, with Restore Anyway; replay stops at the first operation that no
  longer applies and says how many did. Closing the dialog keeps the journals for next time.
- **Saves replace the file whole** (`EditDoc::save`, `pdf::durable`). An incremental update no
  longer appends to the file itself: a kill mid-append left it torn (the old file plus half an
  update). It goes onto a copy written from the file as mapped, after checking the file on disk is
  still the one opened (length, first and last 64 KiB). Not a clone: a clone is cheaper to make,
  but it starts with nothing in the page cache, and reopening a 500-page book after the save then
  read its page tree from disk (40 ms more than the write costs).
  Rewrites go to a temporary file beside the original as before. Either way the new file is
  synced (`F_FULLFSYNC` on macOS, which `File::sync_all` is), read back before anything is
  replaced (`Source::check`: it ends with `%%EOF`, its cross-reference chain parses from the
  last `startxref` through every `/Prev`, an update's section is the last, the trailer's
  `/Root` is the catalog in use, `/Pages` resolves to a page tree node, and its `/Count` is the
  document's page count; the pages are walked only when the count disagrees), takes the original's permissions and extended attributes (Finder tags), is
  renamed over it, and the folder is synced. Redaction saves and Compress's copy go through the
  same replace. A failure leaves the original as it was and the journal kept, and says so (below). Temporary files a killed
  save left are removed at the next save of that file.
- **Nothing writes to a document but an explicit save** (Save, Save As, Encrypt / Remove Password,
  Compress's Save Copy onto it): checked across `apps/desktop`; restoring, journaling and
  closing never do.
- **The receipt:** "Saved 14:32" in the toolbar after the page number, faint and small, until the
  next edit. Not the window title: the tabs sit in the titlebar, so the title isn't drawn.
- **A failed save asks:** "Couldn't save “name.pdf”" in a dialog with the reason, that the file
  is as it was and the changes are kept, and Save As… (the sidebar's error line alone went unseen
  with the sidebar closed).
- **Checked** (`scripts/crashloop.py` with the `crashloop` example, `scripts/linux-nested/recovery.sh`,
  `scripts/diskfull.sh`): 740 SIGKILLs at random moments mid-edit and mid-save (incremental and
  rewrite, alternating) on 13 corpus files from 200 KB to 39 MB, 540 on Linux (ext4) and 200 on
  macOS (APFS), and 400 more on Linux after the read-back got cheaper (200 before the copy stopped
  being a clone, 200 after): every time the file was the old version or a complete new one (`qpdf --check`,
  opens with every page), and the journal left read back whole and replayed every edit it held, or
  (the save had just replaced the file) said the file changed. The real app in nested GNOME: killed
  mid-edit, the file untouched, the prompt on the next launch, Restore putting both edits back
  unsaved, Save writing them and deleting the journal, the receipt; a file changed since offered as
  Restore Anyway; killed 40 times mid-save, never a torn file. A full disk (a 20 MB disk image on
  macOS): the CLI's update and rewrite and the app's Save refused with "No space left on device",
  the file as it was, no temporary file left, the edit journaled, and the save going through once
  there was room.
- **Cost:** launch unchanged (15 interleaved launches on the M5: first page committed 65.1 ms on
  `main`, 64.2 ms here; the journal scan comes after it). A save in place costs a copy and a read
  back that `main` didn't pay. The read-back is about 0.2 ms (it walked every page at first:
  90-160 ms on a 500-page book). `rotate --in-place` run back to back on the M5 (each run opening
  what the last saved): a 500-page book 18-20 ms on `main`, 26-28 ms here; a 2 MB paper 16 vs 22
  ms; the 39 MB map 17-24 vs 31-51 ms (writing the copy). The app no longer opens the saved file a
  second time to count its pages.

## Compare: one engine in reader-core, text aligned across the whole documents

`reader_core::compare` (UI-free, builds for iOS and Android) is what the app's Compare and
`derringer diff --json` read (the research: `pdf-reader-research/side-by-side.md` §4).

- **Lines first, across the whole documents.** Every line with text, hashed (whitespace runs as
  one; case and punctuation as asked), goes through one patience diff (`similar`), so an
  inserted page or a reflowed paragraph shifts nothing after it. Lines cost 16 bytes each; words
  are read again only for the pages a changed stretch touches.
- **Words inside each changed stretch**, the same diff; past 40% of the words changed the stretch
  is one rewritten block (measured, docs/perf.md). A page the stretch holds all of, but for a
  couple of matched lines (running heads repeat on every page and match a neighbour's), none of
  whose words match, is inserted or deleted whole. Deleted and inserted runs of 8 words or more
  (and whole pages) sharing 80% of their word 4-grams (lines) are one move.
- **Pixels only where text can't tell:** page pairs with fewer than 20 words on both sides,
  rendered at 72 dpi in grey, without annotations; a pixel counts when its value is outside the
  other render's 3×3 range widened by 16, so anti-aliasing and sub-point shifts don't; words
  already marked are masked out; regions under 4 pixels dropped. The cell and region code is the
  CLI's `diff`'s, moved.
- **Form values by full name, on by default; annotations off**, by type, place (2 pt) and
  contents on paired pages. Core can't read either, so the caller passes them
  (`Inspector::compare_data` in reader-ops).
- **Deterministic and progressive:** no deadlines; work on workers outward from the page in view;
  each region (a text stretch, a page pair's pixels, the data) delivered once, final, in a fixed
  order. A region that could be half of a move waits for the moves. Cancelling stops between
  pages.
- **`reader.diff/2`**, not `/1`: `derringer diff --json` printed per-page visual regions as
  `reader.diff/1`; the change list has another shape, so it takes the next version and
  `--schema 1` keeps the old one. The human output is unchanged (the visual diff).

## Split View: two panes, each a view of a tab

Spec: ~/workspace/pdf-reader-research/side-by-side.md §1–3 (Compare, §4, is the next section).

- **Model** (`split.rs`): a split is two panes, each showing a tab, or one document twice. A
  tab's camera is a `View` (zoom, fit, layout, scroll, pinch, rubber band, flips, selection,
  Back/Forward); the document side stays in `Tab`, which has `view` and, split against itself,
  `second`. The focused pane's tab is the active tab and its camera is always `tab.view`, so the
  toolbar, sidebar, find, tools, markup and every "active tab" command act on the focused pane
  unchanged; focusing the other half of one document swaps `view` and `second`. The other pane's
  camera is the other tab's `view` or `second`.
- **Input to the other pane** (a scroll or pinch there doesn't focus it, as in Chrome; the
  pointer over its links) runs through `split::with_other`: the panes swap focus, the usual
  handler runs, they swap back. A press there focuses it and still acts (selects, follows a link,
  starts a stroke). The session isn't saved mid-swap (`App::in_other`).
- **Sizes:** `App::canvas` is the area both panes share, `App::viewport` the focused pane's
  view, `View::viewport` each view's own. Pane sizes come from the canvas, the divider's ratio
  and the 28 pt headers (`split::pane_sizes`), set before the frame that shows them, so a split
  never lays out a frame at the wrong size. Neither pane under 280 pt wide (200 tall stacked);
  below twice that the focused pane shows alone with a "1 of 2" control.
- **Sync** (off by default; two documents start as the last such split was left, one document
  always unsynced): a pane's position is the content point at its centre as `page + fraction
  down its row` (rows of two count two pages) and the fraction across its page; turning sync on
  stores right less left (`Lock { d, dx }`); when one pane moves the other goes to its position
  plus or minus the lock, clamped to its pages, the offset kept across the ends, never stretched
  (no rubber band in the follower). Only the pane taking input leads. Scrolling (momentum
  included), keys, Go to Page, links, search hits and Back/Forward move the follower; a zoom
  step, a set zoom or a committed pinch scales it by the same factor about its centre; Fit Width
  and Fit Page, pages per row and Cover Page Alone apply to both, each fitting its own pages.
  Holding ⌥ (Alt) moves one pane alone (the button shows a broken link); letting go locks the new
  offset, if a pane moved. Match Pages puts the other pane at the focused one's place, locked.
- **Tiles and scenes:** `tiles::sync` plans the other pane after the focused one: its on-screen
  previews right after the focused pane's, the rest after the focused pane's work; it keeps what
  the other pane shows. GPU scenes are one per page and scale: the other pane's scenes are wanted
  after the focused pane's (`Scenes::want_more`), and a page both panes show keeps the focused
  pane's scale (both draw that scene), or each pane's want rebuilt it at its own, every frame.
- **Entry points:** View ▸ Split View (⌥⌘N; Shift+Alt+N elsewhere; tool id `split-view`, not in
  the default row) splits the active tab with a chooser in the new pane (the other tabs, This
  Document, over the empty window's Open… and recent files; a file opened or dropped while it's
  up goes there; Esc or a click in the left pane cancels); again, the panes go back to tabs. A
  tab's right-click ▸ Open in Split View; a tab pulled off the strip over the pages' outer third
  (the strip's tear-out; the half tints, the tab shown before the press takes the other side); a
  page link's right-click ▸ Open in Split View (its target in a second view of the document).
- **Keys:** ⌘W closes the focused pane (only its view, for one document); ⌃Tab from the left pane
  of one document goes to its right pane, otherwise between tabs as ever (a split's two tabs sit
  side by side in the strip, the unfocused one drawn as hovered); Back/Forward are the focused
  pane's.
- **Session:** `Session::split` keeps the two tabs (one twice for a document split against
  itself, whose second camera is `SavedTab::second`), focus, stacked, ratio and the lock, and
  `sync_two` the last two-document choice. A tab outside the split shown leaves the split waiting;
  choosing either of its tabs brings it back.
- **Cost** (Linux, headless scroll replay of the 1310-page reference, 260 frames at 120 Hz,
  scale 2): one pane as on `main` (frame CPU mean 0.304 against 0.298 ms, p50 0.241 against
  0.239, peak RSS 428.5 against 428.3 MB, medians of five); two synced panes 0.50 ms mean
  against 0.39 for one pane at the same zoom, peak RSS +55 MB.

## Compare: the engine's changes on the split

Spec: ~/workspace/pdf-reader-research/side-by-side.md §4. `compare.rs`, on top of Split View.

- **Model.** Comparing is a flag of the split (`Split.compare`, saved with it): old is the left
  (top) pane, new the right. `compare::poll` starts, restarts and stops it from that flag, so
  every way in (View ▸ Split View ▸ Compare With…, the split's menu, a tab's Compare with
  Current Tab, a second file dropped with ⌥) only sets it. A worker runs `reader_core::compare`
  from the page in view and sends regions as they're final; dropping the state cancels it.
  Swap Sides, an edit (after 300 ms quiet) and hiding the split restart or stop it.
- **The engine compares the files' own text** (`Document::text_page_pdf`), not OCR words
  recognised on one side so far: the app gave a change more than `derringer diff` on the same
  pair until both sides read the same text. Comparing recognised text is deferred.
- **Marks never rely on colour alone**: deletions struck through on the old side, insertions
  underlined on the new, moves with a dashed edge, regions and fields outlined, a page one side
  lacks ruled down its edge with a pill. Paper is white in both appearances, so the marks use
  the theme's light scales (coral, apple, lilac), as search hits do. No connector bands.
- **Content sync.** Both documents stacked as one column of points each; the anchors (page pairs'
  tops and bottoms, the engine's matched lines) kept monotone; the follower placed by linear
  interpolation between them, 1:1 outside. Content only one side has makes the follower jump;
  past 0.6 of a viewport the jump becomes a glide (35% of the way a frame, handing back to 1:1
  within two of the leader's steps). Tried against pausing in replays of the reference with an
  inserted page: the glide crosses the page in about two wheel steps and reads as "the other
  side has nothing here", so it stays. ⌥ moves one pane; on release it glides back into line
  (no offset is kept, unlike plain sync).
- **The change map draws once.** The ticks go into one bitmap at the screen's scale, redrawn when
  the changes, the current one, the size or the appearance change; the viewport box is a live
  rectangle the scroll moves without a rebuild. The hover card is an overlay of the pane (the
  20 pt strip would clip it). Measured on Linux (CPU path, release): one pane 0.33 ms a frame
  (median) with or without this branch; scrolling the reference pair compared 0.79–1.04 ms
  against 0.72–0.78 for the same pair synced without comparing, and 95 MB more resident.
- **Restoring a split on macOS** happens before the first layout and before its documents open;
  a restored split now arranges its views at once and a view placed when its document opens keeps
  its pane's size (both were blank panes on the M5, Split View's bug as much as Compare's).

## Naming

The working product name appears only where AGENTS.md lists it; crates, modules, folders and
schemas stay generic.

## Languages: the interface in 15 languages, compiled in

**What:** `crates/i18n` (`reader-i18n`), a crate with no UI dependency, so the desktop app and
the iOS and Android apps share it (it builds for both). The interface's words live in
`crates/i18n/locales/<tag>.ftl`, one Fluent file per language; `en.ftl` is the source.
`build.rs` compiles them with `fluent-syntax` (a build dependency only) into static tables.
Nothing is parsed, hashed or allocated at launch.

- **A message is a function**: `t::save_changes(name)`, `t::open()`, one per message of
  `en.ftl`, named after its id (`save-changes` → `save_changes`), with its variables as
  parameters in the order the English first uses them (`Page { $page } of { $count }` is
  `page_of(page, count)`). A message that isn't in `en.ftl` fails the build.
- **A message without variables is also a value**, `msg::GO_TO_PAGE` (a `u16`), with `text()`
  and `english()`. Tables of words use it (the menus, colours, page positions). A menu entry's
  id, which keys the user's changed shortcuts, stays the slug of its English (`go-to-page`) in
  every language.
- **Lookup is one slice.** Each language is one text blob plus the end offset of each message;
  a lookup is `&TEXT[ends[i-1]..ends[i]]`, returning `&'static str`. A message with variables
  fills them into one `String` (as the `format!` it replaces did). The current language is an
  atomic index (`Language::set`), so switching swaps one number and the next view speaks the
  new language.
- **The Fluent subset**: text, `{ $variable }`, string literals, and one plural select per
  message on CLDR's categories (`[one]`, `[few]`, `*[other]`…). Terms, functions, attributes
  and number selectors fail the build in `en.ftl`.
- **A translation that doesn't fit its English** shows in English, never broken: a variable it
  lacks or adds, a select on the wrong variable, a key English doesn't have, or text that doesn't
  parse. It's listed in `PROBLEMS`, with a build warning and a failing test. **A missing
  message** shows in English with a build warning only (`MISSING`), so a branch can land its
  English before the translation pass (decided 2026-11-28, when Split View's strings came in). In a right-to-left language a fallback is isolated (LRI…PDI),
  and each variable is isolated (FSI…PDI), so an English name or path keeps its own order.
- **Plurals**: CLDR's cardinal rules for these 15 languages, written out in `plural.rs` (seven
  rules, 60 lines) rather than ICU4X's data.
- **Numbers, dates and times**, kept minimal:
  - each language's decimal separator (`decimal`) and 12/24-hour clock (`time`), from CLDR, in
    `build.rs`'s table;
  - dates as a translated pattern with translated short month names (`date`, `month-1…12`);
  - sizes as `{ $size } MB` messages, so French can say Mo.
- **The system's language** (`system_languages`):
  - macOS and iOS: `NSLocale.preferredLanguages`, which honours System Settings' per-app
    language;
  - Windows: `GetUserPreferredUILanguages`;
  - Linux: `LANGUAGE`, then `LC_ALL`, `LC_MESSAGES` and `LANG`, as gettext reads them (and
    `LANGUAGE` is ignored in the C locale);
  - Android: its app passes `Locale` tags to `pick`.

  `pick` takes the first preferred language we have, matching by language. Chinese chooses
  Traditional by script or region (`zh-Hant`, `TW`, `HK`, `MO`), else Simplified; `pt`
  takes `pt-BR`. So `zh-Hant-TW` → `zh-Hant` → the next preferred language → English.
- **Rune's own words** (field menus, the macOS standard menus and menu names, Windows' caption
  buttons) take ours through `rune::set_labels`, `set_locale` and `set_direction`. Menu ids
  stay English (`Label::Menu("File")`) and are named at display.
- **Right to left**: Rune lays a subtree out mirrored with `El::dir(Direction::Rtl)` (rows,
  alignment, padding, anchored overlays, text direction). The window's chrome takes the
  language's direction; the pages stay as the PDF lays them out.
- **The CLI and logs stay English**: the CLI is a stable contract for agents and scripts, and
  logs are read by us.
- **Kept in step by tests**:
  - `reader-i18n`'s tests: every language has every message, with the same variables;
  - the desktop app's `i18n::tests::no_english_is_written_into_the_interface` fails on a
    literal with letters passed to a call that shows words (`text`, `.help`, `.label`,
    `Button::new`, `Dialog::new`, `PopupItem::new`, errors the app shows…).
- **Adding a language**: a line in `build.rs`'s `KNOWN` (plural rule, direction, decimal
  separator, clock) and its `.ftl` file. `language-name` is its name in itself, for the
  Language setting.

**Why not the others:**
- **`rune-i18n`**: Rune's crate does the same index lookup, but from JSON catalogs, with ICU4X
  plural, number and list data built per locale at run time. It would also make the mobile
  apps' shared crate depend on Rune. JSON is the format the owner asked to avoid, and ICU4X's
  data is the size we're avoiding. We still use Rune's labels and direction.
- **Fluent at run time** (`fluent-bundle`): a parser and resolver in the program, a
  `HashMap` lookup and allocations per message. We keep Fluent's format and its translator
  tools (Pontoon, Weblate, Crowdin read `.ftl`) without its runtime.
- **gettext `.po`**: the best tooling, but English strings as keys (a reworded English string
  is a new message in every language), `msgctxt` for duplicates, and plural rules as C
  expressions in each file's header.
- **A minimal `key = value` format**: as readable, but plurals would need syntax of our own,
  and no tool reads it.

**The languages** (15: the 12 asked for, plus three):
- **en, zh-Hans, es, pt-BR, fr, de, ja, ko, ru, ar, hi, it.** By the sources below, the
  largest groups of computer and phone users who mostly don't read English, and the largest
  app markets.
- **zh-Hant**: Taiwan and Hong Kong. A Simplified Chinese interface isn't what they read, and
  Apple and Microsoft ship both.
- **id**: about 4% of internet users, the fourth-largest app download market.
- **tr**: the seventh-largest download market.

Sources (November 2026): Steam's survey (English 39%, Simplified Chinese 22–31%, Russian 9%,
then Spanish, Portuguese-Brazil, German, Japanese, French, Korean); internet users by language
(English 26%, Chinese 19%, Spanish 8%, Arabic 5.2%, Hindi 4.4%, Indonesian 4.3%, then
Portuguese, Japanese, Russian, French, German); W3Techs' content languages (es, de, ja, fr, pt,
ru, it after English); Firefox's desktop locales (de 11%, fr 8%, zh-CN 6.7%, es-ES 5%); app
downloads by country (India, US, Brazil, Indonesia, Mexico, China, Turkey, Philippines,
Germany, UK).

All languages are in the binary.

**What it costs** (2026-11-28, `main` 9597ba9 against this branch; interleaved launches of
`attention.pdf` with `scripts/launch.sh`, medians):
- **Binary** (dist, all 15 languages):
  - Linux x86-64 +280,480 bytes (264 KB stripped);
  - macOS arm64 +289,040 bytes (274 KB stripped);
  - of that, the text tables and their ends are 242 KB of read-only data, and the code 21–22 KB.
    Each lookup is one out-of-line call: inlining the slice at the app's ~730 call sites had cost
    60 KB more code.
- **Startup**, to the first page:
  - Linux, 20 rounds: `main` 266.4 ms; English 269.5, German 273.2, Japanese 269.1, Arabic 271.0.
    Again with 30 rounds: `main` 259.5 ms, English 253.2. No difference beyond the run-to-run
    spread. Working out the language takes 0.04 ms.
  - macOS (M5, load 7–11), 20 rounds: `main` 73.6 ms encoded (89.7 presented); English 73.6
    (88.5); Japanese 74.8 (89.7). The system's languages are asked for on a thread beside the
    launch: macOS's first `NSLocale.preferredLanguages` takes 2–3 ms, which on the main thread
    put the first page 2–4 ms later.
  - Building the first view: 0.2 ms, unchanged.
- **Frames** (M5, a real window replaying the tools row, markup, zoom, a fling and Settings, 5
  rounds of about 370 frames each), frame CPU (update + encode):
  - `main` p50 0.39 ms, p95 2.24, p99 6.17;
  - English 0.39, 2.26, 5.78;
  - Japanese 0.38, 2.44, 6.29.
  - The first time a lot of CJK text shows, one frame pays for the system's fallback font: Settings
    opened first takes 35–47 ms in Japanese (10 ms in English), opened again 4.6 ms
    (`docs/rune-gaps.md` 7).
- **Memory** (Linux, resident 4 s after opening the paper, 6 rounds): `main` 248.5 MB; English
  250.5, Japanese 246.8. Lowest runs 246.2, 246.4 and 246.5. Nothing measurable: the tables are
  read-only data, and only the pages read are touched.

**How the translations were made** (DeepSeek, `deepseek-flash` at high effort), per language:
- **A glossary** of about 110 PDF and app terms (`crates/i18n/glossary/<tag>.tsv`), as Apple's
  localisation writes them, with Microsoft's where it differs, and the platform's conventions
  (ellipsis, capitalisation, quotation marks, register). Where the two differ, Apple's term is
  used.
- **The messages in 7 chunks**, each message with its comment from `en.ftl`: where it shows,
  its role, its length budget and its variables. Then the build's own checks: anything they
  refuse is asked for again, with the reason.
- **A critic's pass**: back-translation in its head, flagging meaning drift, wrong terms, broken
  variables or plurals, grammar and length, each with a fixed message.
  - 7–17 findings per language, 187 in all, applied.
  - 5 fixes the build refused went back to the first translation.
- **Later messages** (Keyboard Shortcuts, key and system names) went through the same steps with
  the glossary and the translation's existing terms.
- Every language has every message with its English variables (`reader-i18n`'s tests). A
  native speaker's review is the step left (`docs/deferred.md`).

**Checked in real windows**: German, Japanese, Arabic and Hindi on the M5
(`scripts/i18n-shots-macos.sh`) and in nested GNOME (`scripts/linux-nested/i18n.sh`): the main
window with the tools row, Settings, the Stamp dialog, the menus.
- **Fixed along the way:**
  - the Japanese stamp note now wraps;
  - drawn menus are as wide as their words (German was cut short);
  - in Arabic, chords, slider values and the zoom keep their own order (`Ctrl O`, `72 pt`,
    `203%`).
- **Shaping:** Arabic joins and Devanagari conjuncts shape correctly; CJK uses the system's
  fonts.
