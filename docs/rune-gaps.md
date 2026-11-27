# Rune gaps

What the reader needed from Rune (rev `7a7ed14e`) that it doesn't have, and how the app works
around it. None of these block v1.

1. **Shown images are copied several times.** A rendered tile is our RGBA buffer, then the
   `Pixels` buffer (`Pixels::set` takes a `Vec`, so the core cache's copy is cloned), then a
   copy in Rune's CPU-side image atlas, then the GPU texture. For a reader showing 30–60 tiles
   of 1 MB that is the largest part of its memory. Wanted: a `Pixels` mode (or an
   external-texture element) that uploads once and keeps no CPU copy, ideally taking
   `Arc<[u8]>` so the producer's cache and the view share one buffer.
2. **Headless snapshots don't wait for an app's background work.** `--snap --settle` settles
   layout callbacks, not work on the app's threads. The app blocks in its render sync when
   `rune::is_headless()` (and a bench switch turns that off). Wanted: a way for an app to say
   it's busy (an `AppSpec` hook or `Tx::hold_frame`) so `--settle` waits for it.
3. **No display scale before the first frame.** The first view is planned before the window
   exists (to render while it's made); the app assumes 2x until `Tx::scale` reports. Wanted: the
   scale the window will open at, from `init`.
4. **In-frame GPU drawing for a future GPU page renderer.** Today the reader draws pages as
   `Pixels`. To draw pages with wgpu inside Rune's frame it would need:
   - access to Rune's `wgpu::Device` and `Queue` outside a compositor (to upload glyph atlases
     and display lists from worker threads ahead of time);
   - an element that shows a wgpu texture the app owns, positioned, clipped and scaled like
     `pixels`, with no copy (`NativeSurface` does this for IOSurface/CVPixelBuffer on macOS only);
   - or a paint callback inside Rune's render pass with the element's device rect, clip and
     transform, so a page could be drawn straight into the frame (`Compositor` gives device,
     queue, encoder and target view, but runs over the whole frame after Rune draws, finds
     elements only through `El::mark` and `presented`, and on macOS needs
     `App::gpu_backend(GpuBackend::Wgpu)` because the default path is native Metal).
5. **Page zoom while pinching shows only what was built.** The pinch scales the built pages with
   `live_scale`; pinching out shows background where pages weren't built until the pinch ends.
   This is the app's choice (rebuilding mid-pinch would commit every frame), but a cheap way
   to add children to a live-scaled subtree without a full commit would fix it.
6. **Startup cost before the app runs.** About 35 ms from exec to `init` and 45 ms more to the
   first poll (window and GPU), on a busy machine. Most of the reader's time-to-first-page is
   now Rune's start.

Things that worked well: `live_offset`/`live_scale` with `Tx::live_only` for scrolling and
pinching (0.1 ms median frame CPU), `on_wheel`/`on_magnify`, `Drag::clicks` for word and line
selection, `virtual_rows` for a 1000-entry outline, `on_drop_files`, `open_files`, `set_title`,
and headless `--script`/`--snap`/`--tree` for checking the UI.
