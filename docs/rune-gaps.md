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

### rune-kit `WindowTitlebar` and `TabStrip` (real windows, GNOME 50 at 1.5, Wayland and X11)

Checked with `scripts/linux-nested/titlebar.sh`. What works: tabs keep clear of Rune's caption
buttons and share their centre line, shrink then scroll, the active tab scrolls into view, empty
titlebar space moves the window and a double click maximises (Wayland and X11), the maximise
button turns into restore, full screen drops the buttons, tabs reorder by drag.

15. **Without `viewport_width` a horizontal strip never shrinks.** The tabs take their widest
    (224 pt) and the strip scrolls from the fourth or fifth tab; the default overflow policy says
    "shrink then scroll" but needs the app to read the strip's last width back with
    `cx.layout_size(key)` and pass it in. Our app missed it and so would the next one. Wanted: the
    strip measures its own width, or a debug warning when the policy can't apply.
16. **A vertical mouse wheel doesn't scroll a horizontal strip.** Only a horizontal axis (touchpad,
    tilt wheel) moves it; with 40 tabs a plain mouse can reach the hidden tabs only by keyboard.
    (Synthetic Shift+wheel didn't scroll it either.) Browsers' tab strips take the vertical wheel.
17. **The band is 44 pt under a native frame.** `WindowTitlebar::from_insets` falls back to 44 when
    `ChromeInsets::height` is 0 (X11, KDE), so an app sized for its declared titlebar (36 here) is
    8 pt off unless it sets `.height`. And on X11 the window manager's title bar sits above the
    band, two bars with the title twice; collapsing the band to the tabs alone there would help.
18. **Full screen has no way out by mouse.** The caption buttons go (right), but nothing replaces
    them; GNOME apps show a restore button. Small.
19. **The tab row must be shorter than the band.** `TabStrip::row_height` equal to the band's height
    (our first try) made tabs run into the window's top edge, and Rune's 5 pt top resize edge then
    covers the band above them. Worth a note in `WindowTitlebar`'s docs.

Things that worked well: `live_offset`/`live_scale` with `Tx::live_only` for scrolling and
pinching (0.1 ms median frame CPU), `on_wheel`/`on_magnify`, `Drag::clicks` for word and line
selection, `virtual_rows` for a 1000-entry outline, `on_drop_files`, `open_files`, `set_title`,
and headless `--script`/`--snap`/`--tree` for checking the UI.
