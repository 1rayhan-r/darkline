# GPU renderer (optional)

`crates/render-gpu` (`reader-render-gpu`) draws pages on the GPU from the core's display lists.
The CPU renderer stays the default and nothing needs the GPU path: the desktop app uses it only
when asked, and falls back to CPU tiles per page and when the GPU path fails.

## Enable it

`<NAME>` is the product name in capitals (`apps/desktop/src/brand.rs`), as in `docs/perf.md`.

| Where | How |
|---|---|
| Desktop app | On by default (`READER_GPU=0` turns it off). The first frame builds the GPU pipelines on a worker through Rune's `GpuHandle` and the pipeline cache in `<cache>/gpu-pipelines.bin` (5 ms when valid), not on the prewarmed device during AppKit's launch (that put the window on screen ~10 ms later). A window's first pages race: boot renders their CPU tiles, the scene workers record their scenes from the first view, nothing waits; once the pipelines are in the GPU draws any scene it has over the tiles, and the window settles on the GPU once every page on screen has its scene, dropping what only the CPU drew for them (text and scans: sharp from CPU tiles in the first frame; maps: from whichever lands first). No renderer is built until a document is open. Headless runs wait up to 50 ms for the pipelines; when they aren't ready (first run, an update, an evicted OS shader cache) CPU tiles draw until they are, pages switch once, and the cache is saved. Cargo feature `gpu` (default on); `--no-default-features` builds the app without the crate. |
| Code (CLI, tests, mobile later) | `Gpu::headless()` or the host's device; `PageScene::build(&doc, page, scale)`; `Renderer::render_page(...)` returns a `Bitmap` like `Document::render`, or `Renderer::render` draws placed pages into a wgpu texture. |
| Benchmarks | `cargo run --release -p reader-render-gpu --example gpu_bench -- fidelity\|zoom ...`; `crates/render-gpu/scripts/fidelity.sh` (corpus sweep), `scripts/pinch.py` (a headless pinch for the app). |

`READER_TRACE=1` adds `gpu:` lines (scene builds, frame renders).

## How it works

- **Core → GPU.** `Document::display_list(page, scale, ListOptions)` returns the page's recorded
  list (the one the CPU tiles replay, from the same cache), with glyphs as outlines.
  `PageScene::from_list` replays it through `reader_core::display::Sink` into a vello scene once
  (`src/encode.rs`, about 250 lines: the whole adapter).
- **Rasterising.** Classic `vello` 0.11 (compute shaders: flattening, binning and fine
  rasterisation all on the GPU). A scene is encoded once in its list's device space and drawn
  under any transform, so a zoom redraws vectors sharp each frame with no CPU work beyond
  copying the encoding.
- **Desktop.** Each visible page gets an `El::effect` slot (`apps/desktop/src/gpu.rs`). A
  `rune::Compositor` finds the slots in the frame's instances (device rects with
  `live_scale`/`live_offset` applied), renders all visible pages with vello into one
  window-sized texture, then `Renderer::draw_with` calls back at each slot inside Rune's own
  pass, where `reader_render_gpu::Presenter` copies the page's pixels 1:1, clipped to the slot:
  Rune scissors it to the slot's rectangular clips (an enclosing scope's too, Rune 9508661), and
  the presenter cuts it to the slot's rounded clip (the panel's corners). `scripts/clip-check.sh`
  checks it headless on any platform; `scripts/toolbar-check.sh` in a macOS window.
  Nothing is copied through the CPU, and only on-screen pixels are rasterised. Scenes record on
  two background threads; until a page's scene lands its preview shows.
- **Zoom.** During a pinch the slots grow every frame and the GPU redraws the pages at the live
  size from the current scene. When the zoom settles, a scene at the new scale records in the
  background (images and hinting at that scale) and replaces the old one.
- **GPU memory.** Upstream vello sizes its work buffers once, by hand; a USGS map overflows
  them and draws blank. The vendored vello (`vendor/vello.patch`) takes the sizes per frame
  and reads back what the GPU used. `Renderer` starts at ~20 MB, grows a buffer to 1.5x its
  measured need when a frame overflows (and draws that frame again), and trims back after a
  settled frame.

## Rune's own renderer, vello, or a hybrid (evaluated 2026-11-27, Rune `dev` 048528dc3)

Question: could pages be drawn with what Rune already has (vector `Shape`s in a `canvas`, outline
text, gradients, `Pixels`, layers), on Rune's native Metal backend, instead of vello?

**Method.** `apps/desktop/examples/rune_canvas.rs` replays a page's display list into one
`rune::canvas` (fills as `Area`s, triangulated once; strokes as polylines; curves through
`Path::quad_to`/`cubic_to`), counts every operation Rune can't express, and runs as a Rune app:
`--snap` for fidelity, the same 1.5 s pinch script as the app for frame times, `/usr/bin/time -l`
for memory. `crates/render-gpu/examples/compare_snap.rs` scores a snapshot against the CPU
renderer at the same view, and vello at that view.

### Coverage: core's display list on Rune's primitives

| PDF content | Rune today | |
|---|---|---|
| Fills, non-zero and even-odd | `Shape::fill_path_with`, `Area` (CPU triangulation, cached) | covered |
| Curves | flattened once at construction, segments by length in points | partial: polygonal when zoomed in |
| Strokes | width and round/butt caps; round joints | partial: no square caps, no miter or bevel joins (butt strokes leave joints open), no dashes, no non-uniform transforms |
| Clip paths | element clips are rectangles and rounded rectangles | missing |
| Gradient-filled paths, shadings | gradients are element fills only (linear, radial) | missing (hayro turns mesh and function shadings into images, so those would need images on paths) |
| Images | `Pixels` on axis-aligned element rects, filters, tint, wrap | partial: no arbitrary affine transform, no clipping to a path; stencils via `pixels_tint` |
| Text from PDF fonts | outline text (Windfoil, Slug) only for fonts Rune's text system loads (`swash::FontRef`); the outline builder is crate-private | missing: Type1, bare CFF, broken subsets and Type3 glyphs come as paths. As plain path fills they draw at SSIM 0.993 at 1x (no hinting, no text gamma) |
| Transparency groups | `layer_opacity` (isolated) | partial: no knockout |
| The 16 PDF blend modes | `Blend::SourceOver`, `PlusLighter` | missing |
| Soft masks | none | missing (vello lacks them too) |

### Cost and fidelity (fit-width page, the pinch to 3x)

| Page | Rune: list → shape | Rune instances | Rune frame CPU p50 / p95 (pinch) | Rune wall per frame | Rune peak RSS | SSIM vs CPU: Rune / vello (same view) |
|---|---:|---:|---:|---:|---:|---:|
| attention p1 (text) | 80 ms | 82 k | 3.7 / 46 ms | 11 ms | 112 MB | 0.993 / 0.995 |
| CAD DoD p3 | 203 ms | 314 k | 15 / 72 ms | 24 ms | 255 MB | 0.980 / 0.9999 |
| Yosemite map | 451 ms | 195 k | 7.4 / 37 ms | 11 ms | 292 MB | 0.813 / 0.995 |
| USGS map | 272 ms | 643 k | 17 / 25 ms (every frame over budget) | 20 ms | 550 MB | 0.931 / 0.995 |

The reader app with vello on the same pinch: frame CPU p50 0.12–0.5 ms, p95 0.7–4 ms; GPU 2–11 ms
per frame that moves; 260–700 MB peak RSS for the whole app (CPU mode 415–750 MB).

- **Scale.** A canvas becomes one 128-byte instance per stroke segment and fill triangle,
  regenerated on the CPU each frame it moves: 643 k on the USGS map, 17 ms of CPU a frame before
  the GPU starts. Building the shapes (flattening, triangulating) took 80–450 ms on top of
  recording. There is no retained, GPU-resident batch; `El::cache` caches a subtree's raster when
  settled (useful for static views) but draws live while a pinch moves it.
- **Fidelity.** Yosemite loses its shaded relief (an image on a clipped path) and its clipped
  insets; USGS loses its clips (530) and draws joints and caps differently; the CAD sheet's
  joints open up. Text drawn as path fills is fine at 1x.
- **Native Metal**: yes, the canvas runs on Rune's default backend; vello needs the wgpu backend
  (indirect compute dispatch).

### Recommendation

**Keep vello as the base for page content.** Rune's primitives are built for UI drawing: on PDF
pages they miss clips, paints on paths, the stroke model, blend modes and PDF glyph runs, and
their per-frame instances don't scale past ~100 k shapes. A **hybrid** (Rune's outline text for
glyphs, vello for the rest) doesn't work either: PDF content interleaves text and graphics in
painter order, so two renderers would need one shared draw stream, which is the first feature
below. Rune becomes the better base, with native Metal and a pixel-consistent CPU first frame, if
it gains these general features (none app-specific):

1. **Retained vector scene element.** `let scene = rune::VectorScene::build(|b| { b.fill(&path,
   rule, &paint, transform); b.stroke(&path, &stroke, &paint, transform); b.push_clip(&path, rule,
   transform); b.push_layer(LayerSpec { opacity, blend, .. }); b.image(&pixels, transform, sampler);
   b.glyphs(&run); b.pop(); })` (`Send + Sync`, built on any thread), drawn by
   `el().vector_scene(&scene).scene_transform(t)`: GPU-resident, redrawn at any transform with no
   per-frame CPU work, curves flattened for the drawn scale (or analytically), culled to the view,
   millions of segments, raster-cached when settled (`El::cache` semantics), on native Metal and
   in the CPU boot renderer. Maps, charts, diagrams, SVG viewers, whiteboards would all use it.
2. **Paints on paths.** `Paint::{Solid, Linear { start, end, stops, extend }, Radial { .. }, Sweep
   { .. }, Image { pixels, transform, extend, filter }}` for fills and strokes.
3. **Path clips**, nested, with a fill rule and transform (in a vector scene and as `El::clip_path`).
4. **The full stroke model.** `Stroke { width, join: Miter { limit } | Round | Bevel, cap: Butt |
   Round | Square, dash: Vec<f32>, dash_offset }` under non-uniform transforms.
5. **Layer blend modes** (the 12 separable and 4 non-separable CSS/PDF modes), knockout groups,
   and luminosity/alpha mask layers (`LayerSpec { blend, knockout, mask }`).
6. **Arbitrary glyph-outline text runs.** `OutlineFont::new(id, units_per_em, |glyph| -> Option<Path>)`
   (outlines from any source: Type1, CFF, Type3, icon sets), drawn as positioned runs
   (`GlyphRun { font, size, transform, paint, glyphs: &[(u16, [f32; 2])] }`) through the Windfoil or Slug
   coverage path, hinting optional, in an element or a vector scene.
7. **Indirect compute dispatch on the native Metal backend**, so embedded compute renderers (vello)
   run without switching Rune to wgpu.
8. **Device and queue outside a compositor** (Rune issue #230), for uploads from worker threads.

Until 1–6 exist, the gaps for default-on (startup, memory, static views, text, robustness,
platforms) apply to the vello path.

## Why classic vello, not vello_gpu

The engine study's spike used `vello_gpu` (then `vello_hybrid`, sparse strips): paths are
flattened and turned into strips **on the CPU** for every frame at the target resolution, and
only fine rasterisation runs on the GPU. With display lists the interpretation cost is gone,
but strip generation still scales with the page's segments: on the USGS map it is most of the
CPU renderer's own cost, every frame. That defeats the case the GPU path exists for
(continuous zoom on heavy vector pages). Classic vello does that work in compute shaders.

Measured here: the USGS map at 2x (14 MP) in 9–26 ms on the GPU against 170–570 ms on the
CPU (busy machine), and a continuous zoom from fit-width to 8x at p50 4–11 ms a frame from one
scene.

Costs of that choice:
- Upstream moved classic vello under `research/` (Nov 2026) and calls `vello_gpu` the
  production GPU renderer. We vendor 0.11 with a patch adding about 110 lines; if it rots, the adapter
  (`encode.rs`) ports to `vello_gpu`'s `Scene` (same paint types) in a day, at the cost above.
- It needs compute with indirect dispatch: Rune's native Metal backend doesn't have it, so GPU
  mode switches Rune to its wgpu backend (`App::gpu_backend(GpuBackend::Wgpu)`).
- No soft masks (vello has luminance masks, but hayro builds masks as full-size pixmaps; the
  core refuses to record those pages anyway).

A home-made wgpu path renderer wasn't attempted: matching vello's analytic anti-aliasing,
blend layers, gradients and images would be months of work for no measured gain.

## Fidelity

Whole pages at 2x, GPU against the CPU renderer, SSIM on luminance (8x8 windows) and the share
of pixels with a channel off by more than 48/255 (`gpu_bench fidelity`, `scripts/fidelity.sh`).
99 pages: 57 from the corpus (papers, forms, CJK, Arabic, Hebrew, scans, books, specs, CAD,
both maps, the photo) and the 42 pdf.js feature files (transparency, blend modes, knockout,
shadings, Type3, annotations).

Default settings (glyphs as outlines), 2026-11-27:

| Group | Pages | SSIM min | SSIM median | Pixels off > 48 (worst page) | CPU fallback |
|---|---:|---:|---:|---:|---:|
| Papers (LaTeX: attention, GQA) | 18 | 0.9744 | 0.9820 | 2.17% | 0 |
| Books, specs, forms, CJK, Arabic | 18 | 0.9938 | 0.9990 | 0.69% | 0 |
| Scans, photo | 6 | 0.9982 | 1.0000 | 0.15% | 0 |
| Maps (USGS, Yosemite) | 2 | 0.9953 | 0.9954 | 0.53% | 0 |
| CAD (two sets) | 6 | 0.9998 | 0.9999 | 0.03% | 0 |
| Generated text (6 scripts) | 6 | 0.9982 | 0.9991 | 0.07% | 0 |
| pdf.js feature files | 42 | 0.9617 | 0.9998 | 6.39% | 2 |
| **All** | **98** | **0.9617** | **0.9993** | | **2** |

92 of 98 pages are at ≥ 0.98. The six below (attention p2, p5; GQA p1, p3; `pdfjs_perf_text_transformed`;
`pdfjs_tracemonkey`) score 0.9998–1.0000 with the CPU's glyph bitmaps, so all six are text
anti-aliasing (next point). In the app, a GPU-mode window against a CPU-mode one: SSIM 0.996 (USGS)
and 0.998 (CAD sheet).

- **Text** is the only systematic difference. The CPU draws small glyphs from cached bitmaps;
  the GPU path uses outlines, so text stays sharp at any zoom. Same glyphs, slightly different
  anti-aliasing (crops reviewed by eye: indistinguishable at 1:1, the GPU very slightly softer
  at 5x magnification). LaTeX body text scores 0.97–0.98; with the CPU's bitmaps
  (`ListOptions { vector_glyphs: false }`) the same pages score 0.9998–1.0000, which shows the
  rasteriser itself agrees with vello_cpu.
- **Nearest-neighbour images** (the Pro Git cover, upscaled 1.06–1.22x): a column or row lands
  on the other texel at exact half-texel positions; 0.2% of pixels, invisible.
- **Regions vs whole pages** on the GPU differ by at most 7/255 on 0.2% of pixels (anti-aliasing
  shifts with the alignment to vello's 16-pixel tiles); the CPU tiles are bit-exact.
- One real bug found by the sweep and fixed: blend modes at a page's top level must blend
  against a transparent (isolated) page group, not the white paper (`pdfjs_transparency_group`
  0.958 → 0.9996).

## Speed against the CPU path

Apple M5 Max, shared with other agents' builds (load 10–40); medians are noisy, compare within
a row. CPU "time to sharp" = record the list at the new scale plus all on-screen tiles on 8
threads (what the app does after a zoom settles).

**Whole page at 2x** (one frame, from the fidelity sweep): USGS map 10–26 ms on the GPU against
168–570 ms on the CPU; Yosemite 6 against 180 ms; CAD sheets 5–7 against 13–35 ms; text pages
1.5–3 against 2–15 ms. Read back to the CPU, a frame costs another 10–100 ms, so the GPU path
is for drawing on screen, not a faster `derringer render`.

**Continuous zoom**, `gpu_bench zoom --view 2360x1720` (the app's window at 2x), fit-width to
8x about the page's middle in 120 steps, ranges over three to five runs:

| File | Scene, once (list + encode) | GPU frame p50 / p95 | CPU time to sharp at a new zoom | GPU exact-scale scene (background) |
|---|---:|---:|---:|---:|
| USGS map | 100–310 ms | 6–11 / 8–39 ms | 190–400 ms | 140–370 ms |
| Yosemite map | 120–430 ms | 3–7 / 3–30 ms | 90–390 ms | 80–420 ms |
| CAD sheet (DoD 421-80-08 p3) | 30–60 ms | 2.4–4 / 3.3–22 ms | 21–44 ms | 19–76 ms |
| Paper (attention p1) | 3–6 ms | 1.7–2.5 / 1.9–8 ms | 6–24 ms | 2–4 ms |

Full screen (3024x1964), ten runs: USGS p50 4–10 ms, Yosemite 3–9 ms, no frame had to be redrawn
for running out of GPU memory.

The CPU path is never sharp *during* a zoom (it scales the tiles it has) and is sharp
90–400 ms after it settles on maps. The GPU path is sharp every frame from one scene, at
60–120 Hz on maps when the machine is quiet; on a loaded machine p95 frames on the USGS map
reach 30–40 ms, so 120 Hz isn't held there. Its exact-scale scene costs about what the CPU's
re-record costs, but nothing waits for it.

In the app (headless, `scripts/pinch.py 3 1.5`: a 1.5 s pinch to 3x at 120 Hz, then settle):
- **CPU**: during the pinch the existing tiles are scaled (soft), then sharp **112 ms** after the
  zoom commits on the USGS map (Yosemite: provisional tiles from the old scale's list first),
  17 ms on the paper.
- **GPU**: sharp on every pinch frame; after the commit the page is already sharp, and the
  exact-scale scene (image resolution, hinting) lands 73–78 ms later in the background.
- Frame CPU on the main thread: p50 0.15 ms, p99 5.7 ms on the USGS map (CPU mode: 0.04 /
  3.1 ms); the GPU's own time per frame is in the table above.

Where it isn't better:
- **First page.** A page shows on the GPU once its scene is recorded (one interpretation, the
  same as the CPU's first tile) plus a first frame that sizes the work buffers (60–100 ms on
  the maps). The CPU path shows its preview first either way, so time to first image is the
  same; time to the first *sharp* map view is no better.
- **Text pages.** CPU tiles are already 0.1–0.6 ms; the GPU adds nothing visible.
- **Heavy pages at rest** cost GPU time on every redraw (scrolling a map: 5–10 ms a frame of GPU),
  where CPU tiles cost nothing once drawn. The compositor only re-renders when a page moves.
- **Memory** (below).
- **Power**: not measured (`powermetrics` needs root here). Expect more GPU power while
  zooming and scrolling heavy pages, less CPU.

## Memory

Windowed app, physical footprint (includes GPU memory on Apple silicon), 5 s after opening:

| File | CPU mode at rest | GPU mode at rest | Peak, CPU / GPU mode |
|---|---:|---:|---:|
| attention.pdf | 301 MB | 317 MB | 626 / 663 MB |
| USGS map | 379 MB | 416 MB | 573 MB / 1.1 GB |
| Yosemite map | 375 MB | 430 MB | 569 / 889 MB |

- GPU work buffers, settled: 24 MB on text pages, 36–46 MB on Yosemite and CAD, 140–230 MB on
  the USGS map (larger windows need more). The first frame of a heavy page grows them past that
  (USGS: ~370 MB) before trimming to 2x what the frame used; that and recording the list are the
  higher peaks.
- Before the trim, GPU mode sat at 450–745 MB at rest: vello keeps every buffer it allocated
  for reuse; the patch adds `free_pooled_buffers`.
- Scenes are small next to the lists they come from (USGS: 8.6 MB of encoding; its images are
  shared with the core's list). In GPU mode the CPU tiles of GPU pages aren't rendered, so the
  pixel cache holds only previews.
- Rune's wgpu backend itself costs about the same as its native Metal one (307 vs 302 MB on the
  paper, CPU mode).

## First page (M4, quiet, 2026-11-27)

Real windows, process age from the app's trace, 5 runs per mode alternating, saved pipeline cache.
"View sharp": every page on screen drawn at the current zoom (GPU scene, or all CPU tiles).

| File | GPU sharp | CPU sharp | First image GPU / CPU |
|---|---:|---:|---:|
| USGS map | 117 ms | 117 ms | 73 / 117 ms |
| Yosemite map | 128 ms | 113 ms | 71 / 100 ms |
| CAD sheet | 88 ms | 75 ms | 65 / 75 ms |
| attention.pdf | 85 ms | 74 ms | 73 / 74 ms |
| PDF reference | 85 ms | 67 ms | 73 / 67 ms |

A first launch of a new build (cold Metal compile): pipelines 397 ms, CPU tiles meanwhile,
pages on the GPU at 0.94 s.

Where a heavy page's scene build goes (`gpu_bench profile --gpu-only`, sampled, USGS): reading
the page (content-stream lexing 37%, zlib 16%, graphics state 7%, allocation 7%), recording 14%,
vello encoding 6%, geometry 5%, glyph outlines 3%. Recording with glyph outlines costs more than
the CPU's list with glyph bitmaps on label-heavy pages (Yosemite 126 vs 92 ms). The remaining
10-15 ms on light pages: the first frame waits ~6 ms for the pipelines (Rune hands out its
device only inside a frame) and ~6 ms for the GPU to finish the frame.

## Robustness (2026-11-27, Rune `601102fc`, native Metal)

- **Bounded shaders** (`vendor/vello_shaders.patch`): vello's fine stage can no longer loop on a
  command list or segment count it can't trust. Under the conditions of the hang seen earlier
  (segments smaller than the segment counts, nothing growing; `READER_GPU_FAULT=undersize`) both
  maps finish each frame in milliseconds on wgpu and on native Metal; a 60-frame zoom where
  every frame overflows ends in 8 s.
- **Memory cap:** work buffers stop growing at 1 GB; a page needing more is drawn by the CPU
  (`READER_GPU_FAULT=undersize` would otherwise have grown them to 5 GB). Real pages: 24–232 MB.
- **Watchdog:** every wait for the GPU has a 2 s deadline (`reader_render_gpu::WATCHDOG`), and a
  frame submitted without waiting counts as stalled once it's 2 s old. A stalled or failed frame
  sends the documents it drew to CPU tiles (`gpu::Scenes::fail`); the app keeps going. Checked
  with `READER_GPU_FAULT=timeout:N`: on the first frame, and mid-pinch at frame 20. In a real
  window the CPU tiles replace the GPU page and match CPU mode exactly (0 differing pixels).
- **Device loss:** Rune drops and recreates its device; the compositor rebuilds its renderer on
  the new one, and after a second loss draws everything with the CPU. Not exercised (no way to
  lose the device on purpose here).
- **Broken files** (`corpus/bench/broken`, 13): no hang or GPU failure; the flate bomb and the
  2M x 2M image fall back to the CPU per page as designed. One core bug found, not GPU-specific:
  `cyclic_page_tree.pdf` panics a render worker at `pdf.pages()[req.page]` (raster.rs) in CPU
  mode too.

## Fallbacks

- **Per page, no display list** (the core can't record it: soft masks, pattern-filled
  stencil images, past the list size or drawing budget): the app keeps CPU tiles for that page;
  `PageScene::build` (CLI path) renders it with the CPU renderer into an image. In the sweep:
  2 of 99 pages (`pdfjs_perf_transparency_soft_masks`, `pdfjs_perf_transparency_group_stacks`).
- **Whole GPU path**: no adapter, or the renderer fails to build: one line on stderr and every
  page uses CPU tiles.
- **Not drawn on the GPU** inside a recorded page: image paints from external textures (the
  renderer never makes them; counted in `PageScene::dropped`). Ignored: per-draw aliasing
  thresholds (hayro asks for aliased edges on image stencils; vello anti-aliases them).
- **Blend modes** inside clipped groups: vello's clip layers aren't isolated for blending
  (vello issue 1198); none of the pdf.js blend files showed a difference.

## Core changes (additive)

- `reader_core::display`: `PageList` (a recorded page: size, scale, ops, bytes, `replay`),
  the `Sink` trait (17 calls mirroring the recorder's operations), `ListOptions`
  (`annotations`, `vector_glyphs`), and a re-export of `vello_cpu` for the paint types.
- `Document::display_list(page, scale, opts)` and `Backend::display_list` (default `None`).
- `raster.rs`: the list cache key has `vector` (outline glyphs: recorded with hayro's glyph
  bitmap cache off); `page_list` takes exact lists only. `record.rs`: `DisplayList::visit`,
  the replay loop without the tile offset. `hayro/mod.rs`: `render` is `pub(crate)`.
- Nothing changes for the CPU path; core still builds for iOS and Android.

When the scale-independent list (`architecture-scheduling-memory.md`, #1 and #3) lands, the
`Sink` grows a glyph-run call (outlines resolved at replay) and image references; `encode.rs`
follows. The GPU path wants that list: one recording per page for every zoom.

## Rune

What was used: `El::effect` + `Compositor` + `Renderer::draw_with` (`EffectSite`), unchanged,
on Rune `7a7ed14` (= `dev` for these files). Limits found are in `docs/rune-gaps.md` (item 4).

## Risks

- Classic vello upstream is now "research"; vendored with a patch (above).
- GPU memory: work buffers reach 140 MB settled on the USGS map (370 MB while the first frame
  grows them); vello keeps an image atlas sized to the largest images.
- First use compiles vello's shaders: 1.3 s cold, 20–250 ms with the system's shader cache.
  A wgpu `PipelineCache` would help on Vulkan/DX12; Metal caches itself.
- A frame drawn during a zoom that overflows the work buffers shows incomplete for one frame
  before the redraw (frames with new pages wait instead). Not seen after the first frame on
  the corpus.
- **Sizing the work buffers wrongly can hang the GPU.** vello's shaders don't bounds-check every
  buffer: path tiling writes `segments` where path counting reserved `seg_counts`, and the
  command list has a fixed part per 16x16 tile that the GPU doesn't report. During development a
  trim that left `segments` smaller than `seg_counts` hung a zoom in the GPU for minutes. The
  sizing now keeps `segments ≥ seg_counts`, adds the fixed command-list part per frame and keeps
  2–3x headroom; ten full-screen zoom runs on both maps and the 98-page sweep ran clean. This is
  the strongest argument for upstream's robust memory (or for `vello_gpu`, whose CPU side
  allocates exactly).
- Only tested on Apple M5 Max (Metal through wgpu). Vulkan, DX12 and iOS are untested.
