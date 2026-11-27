# Vendored crates

## hayro-syntax 0.9.0

`hayro-syntax` as published on crates.io (Apache-2.0 OR MIT, Laurenz Stampfl) plus
`hayro-syntax.patch`: decoders (Flate, LZW, RunLength) stop at a limit on decoded bytes per
stream, `set_max_decoded_len` (default 512 MiB), so a small compressed stream can't allocate
gigabytes. Applied through `[patch.crates-io]` in the workspace `Cargo.toml`. To update: copy
the new release here and re-apply the patch (`patch -p1 -d vendor/hayro-syntax < vendor/hayro-syntax.patch`).
Worth proposing upstream, then dropping.

The renderer is vendored separately, into `crates/core/src/hayro/render` (see its header and
`docs/decisions.md`).
