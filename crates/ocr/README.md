# reader-ocr

Text recognition for image content in PDFs (scanned pages, screenshots,
figures), so text inside images can be selected and copied like normal text.
It serves both the desktop app and the headless CLI. No UI dependencies; it
builds for `aarch64-apple-darwin`, `aarch64-apple-ios` and
`aarch64-linux-android`.

- Give it an RGBA8 image, an optional pixel-to-page transform and options.
- Get back a `TextLayer`: blocks, lines and words in reading order. Each has
  its text, a quad (four points, so rotated, skewed and curved text work) and a
  confidence, plus the writing direction (`ltr`, `rtl`, `ttb`).
- Two engines behind one trait, chosen by measurement: **Apple Vision** on
  macOS and iOS, **PP-OCRv6** (PaddleOCR models run with the pure-Rust
  [rten](https://github.com/robertknight/rten) runtime) everywhere else.
- Shared post-processing for both: glyph-tight word boxes, reading order across
  columns, hyphenation-aware copy text, phantom-text filtering, page rotation.

## Use

```rust
use reader_ocr::{Affine, ImageRef, Ocr, OcrOptions, OcrRequest, Quality};

let ocr = Ocr::platform_default(Some(models_dir))?;     // build once, share (Clone is cheap)
let image = ImageRef::new(&rgba, width, height, stride)?;
let req = OcrRequest::new(image)
    .with_transform(Affine::image_to_pdf(width, height, page.media_box)) // optional
    .with_options(OcrOptions { languages: vec![], quality: Quality::Accurate, ..Default::default() });
let layer = ocr.recognize(&req)?;          // blocking; or ocr.spawn(...) for a Future
println!("{}", layer.text());              // copy text for the whole image
let json = layer.to_json();                // stable JSON for the CLI
```

- **Persistent cache.** `reader_core::OcrCache` (core, `ocr` feature) stores each page's result
  in the app's cache folder (`ocr/` under `AppDirs::cache` for the bundle id), keyed by a
  BLAKE3 of the file's bytes, the page, the render settings and `Ocr::fingerprint` (crate
  version, engine, model, OS version, options). Entries carry their key and a checksum; a bad
  one is deleted and redone. Bounded (128 MB, least recently used out). The CLI uses the same
  folder; `--no-cache` bypasses it.
- **Background work.** `ocr.spawn(OwnedImage, transform, options)` returns an
  `OcrTask`. It is a `Future` (any executor), and you can also `wait()` on
  it or `cancel()` it. `recognize_cancellable(&req, &CancelToken)` is the
  blocking form, for your own thread pool. Cancellation is checked between
  stages and batches, and it aborts Vision requests in flight.
- **Caching.** `ocr.cache_key(&req)` (or `image_hash` + `cache_key`) is a
  BLAKE3 hash of the pixels (stride padding ignored), the options and the
  engine/model. `TextLayer.input_hash` carries the same key. The transform is
  not part of the key: cache in image space and call
  `layer.with_transform(t)` on a hit.
- **Regions.** `OcrOptions::region` (image pixels) OCRs only part of the image,
  zero-copy. Results stay in full-image coordinates.
- **Selection helpers.** `layer.words()` iterates `(WordRef, &Word)` in
  reading order; `layer.word_at(point)` hit-tests; `layer.text_range(a, b)`
  gives copy text for a selection from word `a` to word `b`.
- **Threads.** `PaddleEngine.config.threads` caps inference threads, to keep
  background OCR off the UI's cores. rten defaults to the performance cores.

Example binary (the lead's CLI can do the same through the API):

```sh
cargo run --release -p reader-ocr --example ocr -- page.png --pretty
cargo run --release -p reader-ocr --example ocr -- page.png --text --engine paddle --lang de
cargo run --release -p reader-ocr --example ocr -- page.png --pdf-box 0,0,612,792
```

### JSON (schema 1)

Coordinates are rounded to 0.01 and confidences to 0.001. `range` is the
word's position in the line text, in Unicode scalar values. `hyphenated` is
only present when true.

```json
{"schema":1,"engine":"paddle:PP-OCRv6_small_det+PP-OCRv6_small_rec","input_hash":"3f2a…","width":2550,"height":3300,
 "space":"page","transform":[0.24,0.0,0.0,-0.24,0.0,792.0],
 "blocks":[{"quad":[[72.1,720.4],[540.2,720.4],[540.2,610.0],[72.1,610.0]],"direction":"ltr",
   "lines":[{"text":"Can you catch the expres-","quad":[…],"confidence":0.991,"direction":"ltr","hyphenated":true,
     "words":[{"text":"Can","quad":[…],"confidence":0.998,"range":[0,3]}, …]}]}]}
```

A quad's corners are top-left, top-right, bottom-right, bottom-left *of the
text as read*. `[0] -> [1]` is always the writing direction, so a page
turned 90 degrees, or vertical Japanese, still has correct quads.

## Engines and defaults

| platform | default (`Ocr::platform_default`) | fallback |
|---|---|---|
| macOS, iOS | Apple Vision (`VNRecognizeTextRequest` rev 3, accurate, language correction, automatic language) | PP-OCRv6 when the languages need it (e.g. vertical CJK, scripts Vision lacks) and models are bundled |
| Android, Linux, Windows | PP-OCRv6 small (det + rec) via rten, plus Arabic and page-orientation models | — |

Why:

- **Vision on Apple:** On clean, phone, multi-column and rotated pages it is
  within 0.3 points of PP-OCRv6 small, and it is about 4x faster per 300 dpi
  page on an M5 Max (about 0.85 s vs 3–3.8 s). It is clearly better on Arabic
  (99.6 vs 94.4 word F1), reads more languages (Korean, Cyrillic, Thai,
  Vietnamese, ...) with no extra models, ships with the OS (no download, no
  app size) and handles rotation itself. PP-OCRv6 small is more accurate on
  degraded input: hard photos 98.7 vs 95.7, faded scans 98.5 vs 94.8, 100 dpi
  99.4 vs 96.6. Vision cannot read vertical CJK at all (it returns nothing).
  So Vision is the interactive default, and PP-OCR is the fallback for
  vertical CJK. PP-OCR is also a good "thorough re-OCR" action for bad scans
  (`OcrOptions::engine = Some("paddle")`).
- **PP-OCRv6 small elsewhere:** It is the most accurate pure-Rust option
  measured, and the only one here with CJK, vertical text, Arabic (with the
  extra model) and curved lines. v6 tiny is about 4x faster and as good on clean
  text, but it loses about 8 points on hard photos and scans and cannot read
  Japanese (no kana in its dictionary), so it is the `Quality::Fast` model only. v6 medium (81 MB rec)
  matched v6 small within 1 point on the sets it finished and is about 5x
  slower. v5 mobile is only a little faster than v6 small and clearly worse on
  low-res and hard images.
- **ocrs** (pure Rust, rten) is the simplest stack, but its models are
  **CC-BY-SA-4.0** (share-alike, not on the permissive list), read English
  only, and are less accurate. It is behind the `ocrs` feature, for the
  benchmark only.
- **Tesseract** (Apache-2.0, C++) is a benchmark reference through its CLI
  and is not linked. It wins nowhere that matters here.

`OcrOptions::engine` forces an engine by id (`"vision"`, `"paddle"`).
`Ocr::new().with_engine(...)` builds any custom order.

## Models

All models are optional files the app bundles or downloads.
`scripts/fetch-models.sh` fetches them with SHA-256 checks into
`$READER_OCR_MODELS` or `~/.cache/reader-ocr/models`. Each model directory
holds `inference.onnx` + `inference.yml` (the official exports from
`huggingface.co/PaddlePaddle/<name>_onnx`).

| model | role | size | licence |
|---|---|---|---|
| PP-OCRv6_small_det | text detection (default) | 9.9 MB | Apache-2.0 |
| PP-OCRv6_small_rec | recognition: Latin scripts, Chinese, Japanese (18.7k chars) | 21.2 MB | Apache-2.0 |
| PP-OCRv6_tiny_det + PP-OCRv6_tiny_rec | `Quality::Fast` (Latin, Chinese; no kana) | 1.8 + 4.5 MB | Apache-2.0 |
| arabic_PP-OCRv5_mobile_rec | Arabic, Persian, Urdu | 8.0 MB | Apache-2.0 |
| PP-LCNet_x1_0_doc_ori | page orientation 0/90/180/270 | 6.8 MB | Apache-2.0 |
| *optional:* korean / eslav / cyrillic / el / th / devanagari / ta / te `_PP-OCRv5_mobile_rec` | more scripts, picked up automatically if present | 8–13 MB each | Apache-2.0 |
| *benchmark only:* ocrs text-detection + text-recognition | ocrs engine | 2.4 + 9.7 MB | CC-BY-SA-4.0 |

The default set is about 52 MB. A desktop build could ship only det + rec
(31 MB) and fetch the rest on demand. Rust dependencies are MIT, Apache-2.0
or Zlib: rten, serde, blake3 (`pure`, no C), rayon, and objc2 on Apple.

## Benchmark

`bench/` has a 43-image corpus with exact ground truth, and a harness (see
`bench/README.md` for the corpus, metrics and how to run it). Numbers below
are from an Apple M5 Max, macOS 26.7, languages auto except non-English pages
(which pass their language), `Quality::Accurate`.

Engines: `vision` = Apple Vision; `paddle:<det>:<rec>` = PP-OCR via rten (v6s = PP-OCRv6 small, v6t = tiny, v5m = PP-OCRv5 mobile); `ocrs`; `tesseract` = Tesseract 5.5.1 CLI (tessdata_fast). Averages per category.

#### Word F1 (%)

| engine | clean | phone | phone-hard | scan-hard | lowres | lowres-100dpi | screenshot | figure | multicol | rotated | cjk | cjk-vertical | arabic |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| vision | 99.7 | 99.7 | 95.7 | 94.8 | 99.7 | 96.6 | 99.7 | 94.9 | 99.6 | 99.4 | 98.7 | 0.0 | 99.6 |
| paddle:v6s:v6s | 99.9 | 99.9 | 98.7 | 98.5 | 99.9 | 99.4 | 99.5 | 96.1 | 99.8 | 99.8 | 98.9 | 99.1 | 94.4 |
| paddle:v6t:v6t | 99.9 | 99.7 | 90.6 | 90.0 | 99.8 | 98.1 | 97.9 | 93.0 | 99.5 | 99.6 | 76.0 | 50.3 | 93.8 |
| paddle:v5m:v5m | 99.7 | 98.9 | 86.9 | 92.3 | 93.3 | 93.7 | 97.8 | 91.8 | 99.7 | 99.8 | 98.9 | 98.6 | 93.6 |
| ocrs | 94.4 | 91.2 | 54.0 | 63.9 | 92.7 | 89.9 | 81.0 | 86.8 | 91.5 | 14.3 | - | - | - |
| tesseract | 99.7 | 98.6 | 52.9 | 87.7 | 99.5 | 97.2 | 94.5 | 95.9 | 99.2 | 37.7 | 97.2 | 7.5 | 85.6 |

#### Copy-text CER (%, lower is better)

| engine | clean | phone | phone-hard | scan-hard | lowres | lowres-100dpi | screenshot | figure | multicol | rotated | cjk | cjk-vertical | arabic |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| vision | 0.0 | 0.1 | 1.3 | 1.0 | 0.1 | 6.0 | 3.0 | - | 1.0 | 0.7 | 0.6 | 100.0 | 0.1 |
| paddle:v6s:v6s | 0.0 | 0.0 | 0.3 | 0.3 | 0.0 | 0.1 | 3.0 | - | 0.1 | 0.0 | 0.2 | 1.3 | 0.9 |
| paddle:v6t:v6t | 0.0 | 0.1 | 2.0 | 1.9 | 0.1 | 0.3 | 3.2 | - | 0.4 | 0.1 | 27.0 | 55.2 | 1.0 |
| paddle:v5m:v5m | 0.1 | 0.2 | 2.9 | 1.7 | 1.0 | 1.0 | 3.3 | - | 0.1 | 0.0 | 0.4 | 17.2 | 1.1 |
| ocrs | 1.1 | 2.0 | 18.2 | 10.2 | 1.4 | 2.6 | 6.4 | - | 12.3 | 72.0 | - | - | - |
| tesseract | 0.3 | 7.6 | 54.0 | 7.8 | 0.5 | 31.8 | 9.8 | - | 0.3 | 61.3 | 4.2 | 97.5 | 15.8 |

#### Reading order (% of matched words in order)

| engine | clean | phone | phone-hard | scan-hard | lowres | lowres-100dpi | screenshot | figure | multicol | rotated | cjk | cjk-vertical | arabic |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| vision | 100.0 | 100.0 | 99.8 | 100.0 | 100.0 | 100.0 | - | - | 99.5 | 100.0 | 100.0 | - | 100.0 |
| paddle:v6s:v6s | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | - | - | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 |
| paddle:v6t:v6t | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | - | - | 99.9 | 100.0 | 100.0 | 100.0 | 100.0 |
| paddle:v5m:v5m | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | 100.0 | - | - | 100.0 | 100.0 | 100.0 | 92.7 | 100.0 |
| ocrs | 100.0 | 99.9 | 99.7 | 100.0 | 100.0 | 99.5 | - | - | 94.3 | 99.1 | - | - | - |
| tesseract | 100.0 | 95.6 | 87.7 | 100.0 | 100.0 | 81.3 | - | - | 100.0 | 97.7 | 100.0 | - | 100.0 |

#### Word box IoU along the line (horizontal fit)

| engine | clean | phone | phone-hard | scan-hard | lowres | lowres-100dpi | screenshot | figure | multicol | rotated | cjk | cjk-vertical | arabic |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| vision | 0.98 | 0.97 | 0.85 | 0.89 | 0.96 | 0.96 | 0.96 | 0.99 | 0.98 | 0.98 | 0.81 | - | 0.92 |
| paddle:v6s:v6s | 0.98 | 0.97 | 0.89 | 0.89 | 0.96 | 0.94 | 0.96 | 0.99 | 0.98 | 0.98 | 0.83 | 0.79 | 0.89 |
| paddle:v6t:v6t | 0.98 | 0.97 | 0.89 | 0.89 | 0.96 | 0.95 | 0.97 | 0.99 | 0.98 | 0.98 | 0.83 | 0.84 | 0.89 |
| paddle:v5m:v5m | 0.98 | 0.96 | 0.89 | 0.88 | 0.96 | 0.95 | 0.96 | 0.99 | 0.98 | 0.98 | 0.82 | 0.61 | 0.89 |
| ocrs | 0.98 | 0.97 | 0.89 | 0.93 | 0.96 | 0.93 | 0.97 | 0.99 | 0.98 | 0.97 | - | - | - |
| tesseract | 0.98 | 0.97 | 0.88 | 0.92 | 0.96 | 0.95 | 0.96 | 0.99 | 0.98 | 0.98 | 0.61 | - | 0.97 |

#### Time per image (ms)

| engine | clean | phone | phone-hard | scan-hard | lowres | lowres-100dpi | screenshot | figure | multicol | rotated | cjk | cjk-vertical | arabic |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| vision | 854 | 734 | 969 | 909 | 929 | 914 | 263 | 216 | 1163 | 1002 | 779 | 94 | 526 |
| paddle:v6s:v6s | 3796 | 3167 | 2909 | 2838 | 3065 | 2999 | 1259 | 948 | 3596 | 3613 | 1656 | 1322 | 1841 |
| paddle:v6t:v6t | 728 | 616 | 889 | 718 | 1078 | 1328 | 671 | 676 | 2213 | 1594 | 570 | 432 | 1603 |
| paddle:v5m:v5m | 2414 | 2274 | 2715 | 2372 | 2774 | 3084 | 1118 | 714 | 2983 | 3419 | 1660 | 1080 | 1635 |
| ocrs | 1922 | 1388 | 1184 | 1645 | 1907 | 1946 | 487 | 492 | 2734 | 794 | - | - | - |
| tesseract | 2655 | 1830 | 2426 | 1867 | 1641 | 1199 | 525 | 581 | 2758 | 2014 | 1963 | 1428 | 1267 |

#### Phantom words on non-text images (lower is better)

| engine | words on 8 images | images with any |
|---|---|---|
| vision | 0 | 0 |
| paddle:v6s:v6s | 0 | 0 |
| paddle:v6t:v6t | 0 | 0 |
| paddle:v5m:v5m | 3 | 2 |
| ocrs | 45 | 7 |
| tesseract | 0 | 0 |

Other runs (same corpus):

- **Glyph snapping** (`refine_boxes`, on by default) raises along-line box IoU
  from 0.85–0.90 to 0.96–0.98 for both Vision and PP-OCR. Without it, Vision
  boxes come from `boundingBoxForRange` and PP-OCR boxes from CTC timesteps.
- **`Quality::Fast`**: PP-OCR with v6 tiny det + rec at 1280 px takes
  0.4–1.5 s per image (Japanese and scripts tiny cannot read fall back to the
  small recogniser). Word F1 is 99.6–99.9 on clean, phone, low-res and
  multi-column pages, and 90–93 on hard photos and scans. Vision Fast keeps
  the accurate recogniser without language correction: 0.2–0.75 s per image,
  92–99.7 word F1. Vision's own "fast" level was measured and rejected: it
  scores 8–60 on photos, rotated pages and CJK.
- **PP-OCRv6 medium** (60 + 81 MB) finished 26 of 43 images before being
  stopped: 98.6–100 word F1, within 1 point of v6 small, at 13–27 s per page.
- No engine reported phantom words except v5 mobile (3) and ocrs (45; its
  models report no confidences).

## Speed (measured on an M4 Max, `scan_harryallen.pdf`, 76 pages)

- **Where the time goes.** A warm Vision run is about 0.12–0.25 s per page. The 300 dpi
  render is about 0.1–0.2 s. Request setup is 3–13 ms. The real cost is **Vision preparing
  its models the first time a given binary uses it: 25–54 s.** It comes back for any new
  path *or* new bytes (a copy of a warm binary at a new path paid 54 s; new bytes at a warm
  path paid 54 s). Every dev build pays it once; an installed app pays it once per install or
  OS update. CPU-only Vision (`usesCPUOnly`) pays it too (53 s), and so does any warm-up
  request, so there is nothing to hide it behind when a scan is opened at launch.
- **Whole document, warm:** 1.3–1.5 s (all 43 image pages; 2 or more in parallel). 33 text pages forced: 3.9 s
  (8.1 s one at a time, 4.1 s with 2 in parallel, no gain past 2).
- **Cache hit:** the whole document in 0.01 s (`derringer ocr`, `text --ocr auto`).
- **Resolution:** 300 dpi kept. 250 and 200 dpi were no faster warm (Vision scales
  internally), and 200 dpi lost a little on small print in the benchmark (screenshot copy
  CER 3.4 → 4.3%).
- **`--fast`** is language correction off: same speed, same accuracy on this scan (91.7–92.1
  vs 92.3 word F1). Vision's own fast level is not faster here (0.56 vs 0.41 s per page) and reads 22–34%
  of words, so it is not used.
- **Blank pages** (`OcrOptions::skip_blank`, on): a check against the image's own noise
  (`GrayImage::is_blank`) skips the recogniser only when nothing could be text. Test set:
  `bench/blank_set.py` + `examples/blankcheck.rs`, 192 content images (a single 6 pt word or
  letter, faint and very faint page numbers and lone digits, light grey, pale yellow, light
  blue and light red text, a 6 pt footnote, pencil, show-through alone and with a page number)
  on real empty scan pages, white paper and a dark cover at 200 and 300 dpi: **0 misses**. It
  skips 43 of 86 empty pages (17 of 41 empty scan pages at 300 dpi). The check costs a few ms; a warm Vision run on a blank page is
  about 0.1 s, so this is a small saving; `READER_OCR_NO_SKIP=1` turns it off.

## Quality details

- **Tight word boxes.** Engines report approximate word positions: CTC
  timesteps for PP-OCR, `boundingBoxForRange` for Vision. A shared step then
  samples each line, thresholds it (Otsu, either polarity), and snaps words to
  the ink columns horizontally and the line to its ink rows vertically. All
  words in a line share the line's height, so highlights look even. Along
  the line, boxes match the glyphs at IoU 0.96–0.98 on clean text.
- **Reading order.** Lines are deskewed by the dominant text angle and merged
  when an engine split one visual line. They are grouped into blocks, and
  blocks are ordered with a recursive XY-cut that prefers column cuts when
  both sides hold running text, so two- and three-column pages read column by
  column while tables and figure labels read by rows. Right-to-left pages
  order columns right to left; vertical CJK reads columns right to left.
- **Copy text.** A line ending in a hyphen, followed by a lowercase start in
  the same block, is marked `hyphenated`. Copy drops the hyphen and joins the
  word. Lines in a block join with a space (CJK without one), and blocks join
  with a newline.
- **No phantom text.** Words under `min_confidence` (default 0.5) are dropped.
  So are lines with no letters or digits, mostly-symbol lines below 0.9, and
  one- or two-character lines below 0.8. Result: zero words on all eight
  non-text images (photos, a chart without text, noise) for both default
  engines.
- **Photos of pages.** PP-OCR detection handles curled lines as a ribbon (the
  crop follows the line's centre), splits lines that touch, and scores curved
  lines by their own pixels. Vision's axis-aligned line boxes are re-fitted to
  the slope of their words.
- **Rotation.** PP-OCR uses the PP-LCNet page classifier for 90/270 and checks
  0 vs 180 by reading a sample of lines both ways (the classifier calls
  Arabic pages upside down). Vision handles rotation itself.

## Wiring it into the reader

- **What to OCR.** For each page, ask `reader-core` for (a) the page's native
  text and (b) its image XObjects with their placement. Run OCR when:
  - the page has no native text but has images covering most of it (a
    scanned page): OCR the rendered page;
  - otherwise, for each image larger than about 1 inch square: OCR that region.
    Render the page at the current zoom (at least about 200 dpi) and pass
    `OcrOptions::region`, or decode the image itself and pass a transform from
    image pixels to page space (the image's CTM composed with the
    pixel-to-unit-square mapping).
  - Skip pages whose native text already covers the image area (an existing
    OCR layer, e.g. from a scanner app) unless the user asks.
- **When.** OCR the visible page first, in the background with `ocr.spawn` (or
  your executor and `recognize_cancellable`), and cancel when it scrolls away.
  Then do neighbours. On non-Apple platforms you can do a `Quality::Fast`
  pass first (about 0.7–1.5 s per page) and replace it with `Accurate`. Cache by
  `cache_key` per page or image, in memory and on disk next to the document's
  other caches. The JSON is stable for that.
- **Merging with native text.** Keep OCR words in a separate layer and drop any
  OCR word whose quad overlaps native text glyphs (IoU > 0.5 with a native
  word, or its centre inside a native glyph box). Then a page with real text
  over an image (a figure with live labels, or an existing OCR layer) is not
  duplicated. Selection runs over native and OCR words together, in one
  reading order: insert each OCR block at the position of the image it came
  from (by the image's top-left in the page's native reading order).
- **Hit-testing and highlight.** Map pointer positions into the layer's space
  (the same transform you passed), then `word_at`. Highlight with the word
  quads; they are rotated or curved with the text. For copy, use `text_range`
  within an OCR layer and join with native text using the same rules.
- **CLI.** `reader-cli ocr <file> [--page N] [--lang ..] [--fast] [--json]`
  can render the page through `reader-core` and print `layer.to_json()`, or
  `layer.text()` for plain output. Ship the models next to the binary and pass
  their directory to `Ocr::platform_default`.

## Builds and gaps

- `cargo check -p reader-ocr --target aarch64-apple-ios` and
  `--target aarch64-linux-android` pass. The Android example binary also links
  with the NDK (`aarch64-linux-android24-clang`). Vision is compiled only on
  Apple targets (`cfg(target_vendor = "apple")`), PP-OCR everywhere (feature
  `paddle`, default on).
- Not yet run on an iOS or Android device, so no device timings. Expect
  PP-OCRv6 small to take several seconds per page on a phone CPU; use
  `Quality::Fast`, or OCR regions rather than whole pages.
- Windows has no native engine yet (`Windows.Media.Ocr` would be the
  candidate). PP-OCR works there.
- Vision cannot read vertical CJK. With a `zh`/`ja`/`ko` language hint and
  PP-OCR models present, `Ocr` falls back to PP-OCR when Vision returns
  nothing. With languages on auto it does not.
- Korean on PP-OCR needs `korean_PP-OCRv5_mobile_rec`; v6 has no Hangul.
- Paragraph splitting inside a column is conservative: paragraphs separated
  only by normal leading end up in one block. Copy still reads correctly.
- Tables are read row by row only when cells are single lines. There is no
  table structure.
- The benchmark is synthetic; build a small real-scan set (with permission)
  before tuning further.
- Debug builds of PP-OCR are slow. Add `[profile.dev.package.rten] opt-level = 3`
  to the workspace `Cargo.toml`.

## Decision record (for docs/decisions.md)

**Apple Vision behind the `Engine` trait (native framework).** On macOS and
iOS the OS ships a text recogniser that is faster and at least as accurate as
the best permissive pure-Rust option on Latin text, and better on Arabic, with
no model download. It is used through `objc2-vision` (Zlib/Apache/MIT)
inside `src/vision.rs`, only for `cfg(target_vendor = "apple")`. Everything
else (layout, boxes, filtering, JSON) is shared Rust, and PP-OCR via rten is
the portable engine.