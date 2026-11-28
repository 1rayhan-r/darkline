# Vendored crates

Each `vendor/CRATE.patch` is the vendored tree against the crates.io release it came from;
`scripts/vendor-patch.sh CRATE` regenerates it (no timestamps, so two branches' patches merge: merge
the trees, then regenerate). One fix is one commit; a numbered patch series per crate would keep them
apart in the files too.

## hayro-syntax 0.9.0

`hayro-syntax` as published on crates.io (Apache-2.0 OR MIT, Laurenz Stampfl) plus
`hayro-syntax.patch`:
- Decoders (Flate, LZW, RunLength) stop at a limit on decoded bytes per stream,
  `set_max_decoded_len` (default 512 MiB), so a small compressed stream can't allocate
  gigabytes.
- The page tree is read lazily (`page.rs`): `Pdf::new` takes the page count from the root's
  `/Count` (checked against its kids) and `Pages::get(i)` finds page *i* by descending the
  kids' counts, caching each node's kids, as PDFium and Poppler do. A tree whose counts don't
  add up is walked in full, as before. `Pages` no longer derefs to a slice: `len`, `get`,
  `Index`, `iter` (reads every page first) and `resolve_all`. 10k pages: `Pdf::new` 8.2 →
  0.8 ms; 50k pages 43 → 3.5 ms.
- A broken xref is rebuilt by scanning the file in parallel (`xref.rs`, `scan_chunks`): ~64
  chunks of at least 256 KB taken in turn by up to 8 threads, each recording what it finds in
  order; the merge replays the events in file order, so the map is the one a single scan builds
  (`tests/broken_xref.rs` compares 1 thread against 8). Files under 4 MB and the second,
  decrypting pass scan on one thread. `HAYRO_SCAN_THREADS` overrides the count. 32 MB PDF
  reference with a bad `startxref`: 150 → 29 ms; 50k pages: 57 → 14 ms.
- The xref map is sized from the trailer's `/Size` before it is filled (the 334k-object PDF
  reference: open 10.9 → 5.1 ms with the lazy tree).
- `Page::detached` copies a page without its cached decoded content stream: text extraction
  and rendering interpret copies (a render cache keeps its last two), so a pass over every page
  (search, `text`, a grid flung through a long document) doesn't keep all of them (the
  17,150-page Arm manual held ~700 MB of decoded streams after one search, ~200 MB after a
  grid fling through 15,000 pages).
- `Pdf::with_overlay` (`xref::Overlay`): the same file with some objects replaced or added from
  a separate buffer (an edit shown without writing the file, `Document::with_overlay`). The
  file's bytes, xref map and decoded object streams are shared; overlay objects are read
  unencrypted; the catalog is read again for the page tree.
- `Pdf::repairs` (`xref::Repair`): what reading a damaged file needed, in memory: the xref
  rebuilt by scanning (and how many objects it found), streams whose `/Length` was wrong, a
  page tree whose counts were wrong (walked, or searched for), object streams that couldn't be
  read. Noted only on those repair paths (a stream or object stream once each), so a sound file
  costs nothing; the ones found by reading an object are listed once it has been read.
  `src/repair_tests.rs`. Applied through `[patch.crates-io]` in the workspace `Cargo.toml`. To update: copy
the new release here and re-apply the patch (`patch -p1 -d vendor/hayro-syntax < vendor/hayro-syntax.patch`).
Worth proposing upstream, then dropping.

Fidelity fixes, from the sweep against PDFium (`scripts/fidelity.py`, docs/fidelity.md); one commit
each, each with a test in the crate, marked *ours* or *backport* (with the upstream PR) and
whether it's ready to propose upstream:
- **A page without a usable media box is US Letter** (612 × 792 pt), not A4, as PDFium, pdf.js
  and Poppler make it; a zero-area one too (`page.rs`, `LETTER`; `A4` stays). *Ours,
  upstream-ready.* 32 corpus files had the wrong page size.
- **A document that encrypts only its attachments opens without the password**: `/StmF` and
  `/StrF` Identity and `/EFF`'s crypt filter `/AuthEvent /EFOpen` (the password is asked for when an
  attachment is opened), as pdf.js and PDFium open it; strings and streams read as they are and
  what a crypt filter encrypts doesn't decrypt (`crypto/mod.rs`, `embedded_files_only`). Without
  `/EFOpen` the password is still needed. *Ours, upstream-ready.* 4 corpus files were refused.

## hayro-interpret 0.9.0

`hayro-interpret` as published on crates.io (Apache-2.0 OR MIT, Laurenz Stampfl) plus
`hayro-interpret.patch`:
- A 1-bit image mask (`/ImageMask`, or a 1-bit soft mask) at least twice the size it's drawn
  at is box-filtered from its packed bits straight to about that size
  (`x_object/decode/mask.rs`, `reduced_bilevel_mask`): each pixel is the share of its source
  pixels that are set, with `scale_factors` saying how much smaller it is (as a reduced JPEG
  decode does). Each row is expanded into one reused buffer and summed per column, so the work
  vectorises at any reduction. It was expanded to a byte per pixel first, whatever the size
  drawn: the USGS map's 24765x29060 stencil took 720 MB for a 650-pixel preview. Render of that
  page (M5): 0.25x 808 → 122 MB and 0.36 → 0.20 s; 1x 885 → 200 MB and 0.42 → 0.24 s; 2x
  1,020 → 337 MB and 0.48 → 0.35 s; images within 0.5/255 on average of before (the renderer's
  own downscale filter vs a box filter).
  `crates/core/tests/it/large_masks.rs` checks it.
- `GlyphRun::font_dict`: the font dictionary a run was shown with (`TextState::font_dict`, set
  by `Tf` and an ExtGState's `/Font`), so text extraction can read `/BaseFont` and the
  descriptor's `/Flags` and `/ItalicAngle` for every font kind: `OutlineGlyph::font_data` says
  nothing for Type 1 fonts (most LaTeX papers). One `Arc` clone per `Tf`; the renderer ignores it.
  Applied through `[patch.crates-io]`; to update,
  copy the new release here and re-apply the patch (`patch -p1 -d vendor/hayro-interpret <
  vendor/hayro-interpret.patch`). Worth proposing upstream, then dropping.

- **Annotations and form fields without an appearance stream are drawn from their data**
  (`interpret/appearance.rs`), as PDFium and pdf.js draw them: square, circle, line, polyline,
  polygon, ink, highlight (multiplied), underline, strikeout, squiggly, a note's icon and free text
  from their geometry, colors, border width and opacity; text and combo box fields from their
  value with their `/DA` font, size and color (`/DR`'s simple fonts, else Helvetica), alignment,
  multiline wrapping, comb cells and password masking; check boxes and radio buttons that are on
  (`/MK /CA` or a check, in ZapfDingbats); and `/MK`'s background and border. An annotation that has
  `/AP` is drawn as before. 16 corpus files now match (152 lack appearances; mean difference 0.63
  → 0.42%); where PDFium draws nothing (polygons, free text's text) we draw what pdf.js draws.
  *Ours, upstream-ready.*
## hayro-font 0.5.0

`hayro-font` as published on crates.io (Apache-2.0 OR MIT, Laurenz Stampfl) plus
`hayro-font.patch`, applied through `[patch.crates-io]`:
- **A code no CID is mapped to is read at its codespace length** (`cid.rs`, `read_code`): it was
  read as one byte, so every code after it in the string was out of step, drawn as the wrong
  characters or none and extracted the same. A Japanese line with four characters Adobe-Japan1
  has no CID for (pdf.js `perf_text_cjk_nonembedded.pdf`) lost the rest of its line. Codes that map
  read as before. Needs `hayro-cmap`'s `codespace_ranges` (#1771). *Ours (upstream reads codes the
  same way), upstream-ready.*
- **A Unicode CMap's codes are their characters** (`cid.rs`, `code_char`): with `UniJIS-UCS2-H`,
  `UniGB-UTF16-H` and the like, a code is its character in UCS-2 or UTF-16, so a substitute for a
  non-embedded font draws its glyph for it, and it's the text when the document has no ToUnicode
  map, also for the characters the collection has no CID or UCS2 entry for (which drew and
  extracted as nothing), as pdf.js and PDFium read them. *Ours, upstream-ready.*

## hayro-cmap 0.1.1

`hayro-cmap` as published on crates.io (Apache-2.0 OR MIT, Laurenz Stampfl) plus
`hayro-cmap.patch`, applied through `[patch.crates-io]`:
- **A CMap's codespace ranges, CID and `.notdef` ranges and base CMap are public**
  (`codespace_ranges`, `cid_ranges`, `notdef_ranges`, `base`), and CMaps read from the built-in
  binary ones keep their codespace: what `hayro-font` needs to read a code of the right length.
  *Backport of upstream #1771 (3c56367), as it is.*

## vello 0.11.0

`vello` (the compute renderer; Apache-2.0 OR MIT, the Vello authors) as published on
crates.io plus `vello.patch`, used only by the optional GPU renderer (`crates/render-gpu`).
Upstream sizes its GPU work buffers (lines, segments, tiles, ptcl, binning) once, by hand, for
its test scenes; a USGS map overflows them and renders blank. The patch adds
`Renderer::render_to_texture_sized` (those buffers sized by the caller) and
`Renderer::bump_usage` (the GPU's actual use, read back, with the overflow flag), the robust
dynamic memory upstream left as a TODO. `reader-render-gpu` grows the sizes when a frame
overflows and redraws it. The render's configuration is built in the patch (`render_config`), not
by `vello_encoding::RenderConfig::new`, whose binning room (a fixed 2^18 words less the draw
objects' info) underflows on scenes with more info than that, such as the SF map with outline
glyphs: the binning room comes after the info. To update: copy the new release here and re-apply
(`patch -p1 -d vendor/vello < vendor/vello.patch`). Worth proposing upstream; note upstream
has moved this renderer under `research/` in favour of `vello_gpu` (`docs/gpu.md`).

## vello_shaders 0.11.0

`vello_shaders` (Apache-2.0 OR MIT, the Vello authors) as published plus `vello_shaders.patch`,
used only by the optional GPU renderer: the fine stage stops after a bounded number of commands,
never follows a command-list jump backwards (coarse writes 0 when it ran out of room), and never
reads past the segments buffer whatever a path's segment count says. So a frame whose work buffers
were too small, or whose data is corrupt, ends in milliseconds with a wrong picture (which the
renderer redraws or hands to the CPU) instead of keeping the GPU busy. Re-apply with
`patch -p1 -d vendor/vello_shaders < vendor/vello_shaders.patch`.

The renderer is vendored separately, into `crates/core/src/hayro/render` (see its header and
`docs/decisions.md`).

Fidelity fixes to the renderer (same rules as above):
- **A small stencil mask painted with a pattern is filled as the outline of its set pixels**
  (`image.rs`, `set_pixels`): a stencil of at most 65,536 pixels, drawn without interpolation,
  covers exactly those pixels, so the pattern fills their path instead of a canvas-sized mask
  being drawn for each one, which the context kept until the page was done. A map drawn with
  33,000 16×16 inline masks in a pattern (pdf.js issue8078) took over 8 GB and was killed; now
  0.9 s and 205 MB. *Ours (upstream's `hayro` has the same code), upstream-ready.*
- **A dash pattern whose period is under a tenth of a device pixel is stroked solid** (`path.rs`,
  `MIN_DASH_PERIOD`): drawn as it was, a long line dashed every 0.002 pt became millions of
  dashes (PDFium's `long_dashed_line.pdf` was killed at 8 GB) and came out half grey. *Backport of
  upstream #1748 (fa9f1fb), as it is.*
- **A stroke with more than 100,000 dashes along it is dashed only where it crosses the target**
  (`path.rs`, `visible_dashes`): each visible stretch is dashed from the phase it has along the
  whole path and stroked solid, so the dashes shown are where they'd be and the work is what's on
  the page. PDFium's `long_dashed_line.pdf` (a 75-million-point line, 19 million dashes) was killed
  at 8 GB; now 0.01 s and 32 MB, the same as PDFium's. *Ours, upstream-ready.*
