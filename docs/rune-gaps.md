# Rune gaps

What the reader needed from Rune (rev `7a7ed14e`; the gpu branch pins `601102fc` on `embedded-gpu-renderers`) that it doesn't have, and how the app works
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
4. **In-frame GPU drawing (the optional GPU renderer, `docs/gpu.md`).** Rune has it:
   `El::effect` slots plus a `Compositor` that draws the frame with `Renderer::draw_with`, whose
   hook runs at each slot in painter order inside Rune's pass, scissored to the slot's clip,
   with its device rect (live transforms applied) in `Frame::rt.instances` beforehand. The GPU
   pages use exactly that, unchanged. Limits met, as general capabilities:
   - **Compute with indirect dispatch on the native Metal backend.** Rune's Metal backend
     implements compute pipelines but panics on `dispatch_workgroups_indirect`; any embedded
     compute renderer that sizes its work on the GPU (vello does) needs it. Meanwhile the app
     opts into `App::gpu_backend(GpuBackend::Wgpu)` when the GPU renderer is on.
   - **The device and queue outside a compositor** (Rune issue #230): scenes are encoded on
     worker threads, but every GPU upload (scene buffers, images) happens on the main thread in
     `Compositor::render`; uploading ahead from workers would take that off the frame.
   - **A slot's layer origin before drawing.** Inside an isolated layer the pass target has
     another origin, known only in the hook (`EffectSite::origin`); per-draw values can then
     only travel as immediates. A slot's target origin (or layer membership) in the instance
     record would let a compositor prepare uniforms ahead. The pages are never in a layer today,
     so they skip that case.
   - **Asking for another frame from a compositor** goes through `animating()` (the display
     link keeps running while true); a one-shot "draw again" would be lighter for a renderer
     that needs one more frame after a GPU readback.
5. **Page zoom while pinching shows only what was built.** The pinch scales the built pages with
   `live_scale`; pinching out shows background where pages weren't built until the pinch ends.
   This is the app's choice (rebuilding mid-pinch would commit every frame), but a cheap way
   to add children to a live-scaled subtree without a full commit would fix it.
6. **Startup cost before the app runs.** About 35 ms from exec to `init` and 45 ms more to the
   first poll (window and GPU), on a busy machine. Most of the reader's time-to-first-page is
   now Rune's start.

### Linux (Ubuntu 26.04, GNOME 50 on Wayland, NVIDIA RTX 5090; numbers in `docs/perf.md`)

7. **A glyph outside the embedded fonts loads the system's fallback fonts before the first
   frame**, on the UI thread: fontconfig parses ~120 config files and scans the font directories
   (12 ms, `text.fallback.*` marks), and a worker thread does the same again. The toolbar's ☰ and ▣
   did this; the app now draws them (first page 33 → 22 ms). Wanted: fallback loaded off the UI
   thread (or lazily for the glyphs that need it), and once.
8. **Copy needs Xwayland on GNOME.** Rune copies through arboard, whose Wayland path is the
   data-control protocol; Mutter offers only `wl_data_device_manager` and primary selection, so
   arboard falls back to X11. With `DISPLAY` set (the normal GNOME session) the text reaches the
   Wayland clipboard; in a Wayland-only session the copy is silently lost. Wanted: set the
   selection with `wl_data_device` on the window's own connection, seat and last input serial.
9. **No presentation feedback off macOS.** `App::on_frame_presented` never runs on Linux, though
   Wayland has `wp_presentation`; the app's launch trace ends at the encoded frame there.
10. **`process_age` counts in 10 ms ticks on Linux** (`/proc/self/stat` and `/proc/uptime`).
    The launch scripts pass the exec time instead (`<NAME>_EXEC_TIME`).
11. **`prewarm_gpu` does nothing on Linux.** Vulkan starts when the window exists (13–30 ms) and
    NVIDIA then needs about 115 ms (adapter 34 ms, device 70 ms) before the GPU draws; Rune's CPU
    path paints the first frames meanwhile, so the first page doesn't wait, but sharp GPU frames
    do. Wanted: create the instance and load the compositor's driver from `main`.
12. **`std::process::exit` during the GPU warm-up crashes in NVIDIA's driver**: exit handlers
    unload the driver while `rune-gpu-warm` is inside `vkCreateDevice` (SIGSEGV or SIGABRT).
    Closing the window that early is fine (Rune shuts the warm-up down first); the launch harness,
    which exits from the app, uses `_exit`. Wanted: a Rune call that quits cleanly from anywhere.
13. **X11: a missing `libxkbcommon-x11.so.0` panics** in `xkbcommon-dl` at start instead of an
    error that names the package (`libxkbcommon-x11-0`, not installed by default next to
    `libxkbcommon0`). And on a hybrid machine Rune tries the AMD iGPU first, fails to configure the
    surface, and falls back to the NVIDIA GPU that drives the display (it logs this).
14. **Headless GNOME paces Rune windows at about 7 frames a second** (`gnome-shell --headless
    --virtual-monitor`): `--window-script` drags take seconds. The real session runs at full rate.

Things that worked well: `live_offset`/`live_scale` with `Tx::live_only` for scrolling and
pinching (0.1 ms median frame CPU), `on_wheel`/`on_magnify`, `Drag::clicks` for word and line
selection, `virtual_rows` for a 1000-entry outline, `on_drop_files`, `open_files`, `set_title`,
and headless `--script`/`--snap`/`--tree` for checking the UI.
