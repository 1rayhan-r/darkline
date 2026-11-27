# Vendored crates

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
- The xref map is sized from the trailer's `/Size` before it is filled (the 334k-object PDF
  reference: open 10.9 → 5.1 ms with the lazy tree).
- `Page::detached` copies a page without its cached decoded content stream: text extraction
  interprets the copy, so a pass over every page (search, `text`) doesn't keep all of them
  (the 17,150-page Arm manual held ~700 MB of decoded streams after one search). Applied through `[patch.crates-io]` in the workspace `Cargo.toml`. To update: copy
the new release here and re-apply the patch (`patch -p1 -d vendor/hayro-syntax < vendor/hayro-syntax.patch`).
Worth proposing upstream, then dropping.

The renderer is vendored separately, into `crates/core/src/hayro/render` (see its header and
`docs/decisions.md`).
