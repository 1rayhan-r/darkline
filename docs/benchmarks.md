# Benchmarks

How fast the reader is, how much memory it uses, and how it compares with the readers people
already have, measured so that the numbers can be trusted and rerun. Everything here comes from
`bench/`: the harness (`bench/run.py`), the scoreboard (`bench/scoreboard.py`), the heavy corpus
(`bench/corpus/`) and small tools (`bench/tools/`). Results are JSON in `out/bench/` (gitignored);
the tables below are copied from runs on 27 November 2026.

**Machine:** Apple M5 Max (6 performance + 12 efficiency cores), 48 GB, macOS 26.7.1, on AC power,
no thermal limit recorded. The window opens on the main display, an external 5K Retina panel at
**60 Hz**; the built-in 120 Hz panel is the secondary display (see "What is not measured").

<!-- summary:start -->
## Summary (first version, 27 November 2026)

**Faster than every reader we have to the first thing on screen, by 3-21×; leaner than every
reader on long documents and many tabs; but memory explodes on maps with mesh shadings, and we
lose to Preview on memory for small documents and scans.** The scoreboard at the end has every
cell; the headline:

- **Startup.** Launch to the window on screen: ours 88-133 ms; Preview 421-2,038 ms (and no window
  within 6-10 s for the 17,150-page Arm manual and the 9,277-page US Code title); Chrome 315-387 ms;
  Firefox 615-919 ms.
- **The claimed startup numbers were optimistic.** Launch to the first page *on screen* is
  111-121 ms for text documents and scans (median), not 86-94 ms: the old number was the moment the
  page's pixels entered the app's state, before the frame was built and the window shown. Open to
  first page on screen is 71-79 ms, not 51-58 ms. Rune puts the window on screen at 93 ms with no
  document (not "about 80 ms": that was its first frame *encoded*).
- **Memory explodes on mesh-shaded maps.** The Tisséo transit map: 3.5 GB at rest, 4.6-5.3 GB
  peak (Preview 0.5 GB, Chrome 0.8 GB). The USGS SIM 3267 geologic map: 3.6 GB peak. Cause:
  hayro tessellates tensor-product mesh shadings at a fixed density whatever the output size
  (2 GB for a 607 px render), never caches it, those pages get no display list, so every tile
  re-interprets the page, on eight workers at once. Bottleneck 1 below.
- **Memory elsewhere.** Better than all three readers on long documents (Arm manual 402 MB vs 835,
  1,208 and 1,776 MB) and on ten heavy tabs (1.13 GB vs 1.68, 3.16 and 4.70 GB). Worse than
  Preview on the paper (312 vs 225 MB at rest, 636 vs 387 MB peak) and on scans (Codex Gigas 439 vs
  140 MB). Closing all tabs does not give memory back: six tabs closed leave 723 MB against 55 MB
  for an empty window.
- **Search** is one thread from page 1 with no text kept between queries: 1.0 s on 1,310 pages,
  2.2 s on 3,120, and the same again for every keystroke or repeat (PDFKit repeats in 12 ms).
- **Scrolling** drops 6-7 frames per 2 s fling at 60 Hz on long text documents (present-to-present,
  in a real window); the headless "1 frame over budget" figure did not show it.
- **Zoom to sharp** on maps is 138-185 ms on screen (claimed 215-260 ms), above the 100 ms bar;
  text pages 29-68 ms.
- **OCR** per page: 683 ms median (Vision, accurate), 401 ms with `--fast`, as claimed.
<!-- summary:end -->

## How to run

```sh
cargo build --profile perf -p reader-desktop -p reader-cli -p reader-bench   # what is measured
scripts/fetch-corpus.sh                       # the default documents (corpus/)
bench/corpus/fetch.sh                         # the heavy corpus (bench/corpus/files/, ~2.6 GB, sha256-checked)
bench/tools/setup-engines.sh                  # other engines: PDFium, CoreGraphics, PDFKit, pdf.js, MuPDF (reference)

bench/run.py                                  # every suite on the default documents, warm (~15 min)
bench/run.py --suite startup,zoom --reps 21   # some suites, more repetitions
bench/run.py --mode cold                      # file pages not in the page cache (see "Cold")
bench/run.py --set heavy                      # the same suites on the heavy corpus
bench/run.py --suite readers                  # us vs Preview, Chrome, Firefox: real launches
bench/run.py --suite engines                  # us vs PDFium, CoreGraphics, PDFKit, pdf.js, MuPDF
bench/run.py --suite memory_scenarios         # 10k-page scroll-through, zoom loops, 10 heavy tabs, close-all
bench/run.py --suite search_huge              # search on 2,000-17,000-page documents, cold and warm, per keystroke
bench/scoreboard.py out/bench/<readers>.json out/bench/<engines>.json --write   # refresh the scoreboard below

bench/run.py --compare bench/baseline.json out/bench/latest.json   # regressions beyond noise (exit 1)
bench/tools/profile.sh /tmp/p.trace -- target/perf/reader-bench open corpus/map_sf_north.pdf   # hottest functions
```

Each run writes `out/bench/<time>-<set>-<mode>.json` (every sample, statistics, machine state,
commit) and a markdown summary next to it, after every suite, so an interrupted run keeps what it
measured. `--compare` flags a metric as a regression when its median moved by more than 5% *and*
more than twice the baseline's coefficient of variation, *and* a Mann-Whitney U test gives p < 0.01;
it exits non-zero if any did. `bench/baseline.json` is the run these tables come from.

`bench/` is a workspace member (`reader-bench`) rather than a standalone crate so that it measures
the `reader-core` the app ships: same compiler, lockfile and `perf` profile, no second build of
hayro. It has no dependency besides `reader-core` and `libc` (for the footprint).

## What is measured, and how

### Launch and first page (`--suite startup`)

A real launch of the app in a window, not an in-process timer. An external launcher
(`bench/tools/launch.swift`) spawns the app, timestamps the spawn, timestamps every line the app
writes as it arrives, and polls the window server (`CGWindowListCopyWindowInfo`, every 2 ms) for the
moment the app's window is on screen. The app, with `OSSUARY_TRACE=1` and `OSSUARY_FRAMES=FILE`,
reports every frame it draws and when Metal says that frame reached the screen
(`apps/desktop/src/frames.rs`, from Rune's `on_frame_encoded` and `on_frame_presented`, i.e.
`MTLDrawable.presentedTime`), plus Rune's own launch marks.

| Metric | Definition |
|---|---|
| `init` | Process start to the app's `init` (Rune has made the event loop) |
| `first_frame_encoded` | Rune's first frame encoded (empty chrome) |
| `window_on_screen` | The window server lists the window as on screen (external clock) |
| `first_page_ready` | The app has the first page's pixels in its view state: the number `docs/perf.md` used to report |
| `first_page_on_screen` | The frame that first shows the page reached the screen (see below) |
| `view_sharp_on_screen` | The frame in which every on-screen tile at the final scale is shown reached the screen |
| `open_to_first_page_on_screen` | `first_page_on_screen` minus `init` (the open starts in `init`) |

**What "on screen" means, and how it was checked.** Metal reports no present time (it reports
`presentedTime = 0`) for frames drawn before the window is ordered in: Rune marks the window
`frame.occluded` until `window.uncovered`. On this machine the first page is usually ready
*before* the window is on screen, so its frame is one of those. For such a frame the harness uses
the later of the frame's encode time and the window server's first sight of the window; for a
frame drawn later it uses Metal's present time. Screen capture would be the stronger check but the
benchmark has no Screen Recording permission (`screencapture` fails), and Accessibility automation
is not granted either; the window server and Metal timestamps are the best evidence available
without them. Checks that the clocks agree:

- The app's process age (from the kernel's process start time) and the external launcher's clock
  differ by 0.08-0.2 ms (`trace_clock_offset`, median over every line of every launch).
- The window server's first sight of the window and Rune's `window.uncovered` mark agree within
  3 ms.
- Before this harness, "first page visible" was logged when the page's pixels entered the view
  state. That is 12-20 ms before the page is on screen for text documents, and up to 40 ms for maps
  (the frame still has to be built, uploaded and presented, and the window shown).

### Opening and rendering (`open`, `render`)

`reader-bench`, a fresh process per repetition: open, page sizes, the ~640 px preview the app shows
first, the first 512 px tile at 2x, the whole page at 2x with 8 raster threads. Rendering at 1x and
2x is the whole page, first (parses the page) and again; at 4x and 8x it is the app's zoom path:
the first 512 px tile at the page's centre (records the page's display list at that scale), the
next five from the list, and one tile drawn directly.

### Scrolling and zoom (`scroll`, `zoom`)

A real window replays a fixed script (Rune's `--window-script`, wall clock): 2 s of 120 Hz wheel
events at 4,200 pt/s (2,400 on maps), or three ⌘= zoom steps 1-2 s apart. Frame times are
**present-to-present intervals** from Metal, so they include GPU work and presentation, plus each
frame's CPU time (Rune's update + encode). A dropped frame is a present interval longer than 1.5
refresh periods, counted in periods. Zoom-to-sharp runs from the moment the app applies the new
scale (`scale changed` trace) to the presented frame in which every on-screen tile at that scale
is shown.

### Text, search, OCR, CLI

Text layer per page and whole-document search through `reader-core` (`reader-bench`), each
repetition a fresh process. OCR is the shipped CLI (`ossuary ocr FILE -p N --json`): its own
`ms` field (render at 300 dpi plus recognition) and the process wall time. CLI cold start is the
wall time of the shipped binary per command.

### Memory

Physical footprint (`phys_footprint`: what Activity Monitor shows and what the system's memory
limits act on), not RSS. Read with `proc_pid_rusage` every 100 ms (current and lifetime peak), by
`vmmap` at rest, and for short-lived engine processes by `/usr/bin/time -l` ("peak memory
footprint"). For browsers and Preview the footprint is summed over **every process** of that
reader: the browser's own child processes (renderer, GPU, utility), and for Preview the
`CGPDFService` render services started for it.

### Other readers (`readers`, `engines`)

- **App level** (`--suite readers`): Ours, Preview, Chrome and Firefox launched on the same file,
  each watched for the same time (6 s, 10 s for maps, CAD and the biggest files). Measured from the
  outside: launch to window on screen, launch to **CPU settled** (the last 50 ms in which the
  reader's processes used more than a quarter of a core: a proxy for "done drawing", the only
  signal available for apps that report nothing), and physical footprint over all of the reader's
  processes at the end and at the peak. Chrome and Firefox get their own profiles in a temporary
  directory (warmed by an untimed first launch) and a 1180×860 window, the same as ours; Preview
  is started through Launch Services (`open -n -F`), the way Finder starts it, and opens at its own
  window size. Ours is started directly. Only reader instances the harness started are stopped.
- **Engine level** (`--suite engines`): each engine in a fresh process on the same file and page:
  open plus the first page at 2x, the first 512 px tile at 8x after the page was shown at 2x (the
  zoom), the process's peak footprint, and search. PDFium (chromium/8179) is Chrome's engine;
  CoreGraphics and PDFKit are Preview's; pdf.js 4.10 (run under Node with @napi-rs/canvas) is
  Firefox's; MuPDF 1.26 (via mupdf-rs, AGPL, reference build only) is the engine of sioyek, Zathura
  and others. "Ours" is `reader-core` at this commit. The harness is the engine benchmark's
  (`origin/engine-bench:bench/engines`), built by `bench/tools/setup-engines.sh`.

### Rigour

- Warm-up runs before every case (default 2), 11 repetitions by default (3-5 for the slow window
  scenarios), median, p95, p99, bootstrap 95% confidence interval of the median (2,000 resamples,
  fixed seed), coefficient of variation, and outliers flagged by modified z-score > 3.5 (kept, not
  dropped).
- Machine state recorded before and after every suite: load average, idle CPU over one second,
  thermal state (`pmset -g therm`), power source, low-power mode, free memory, the five busiest
  processes. CPU frequency is not available without root (`powermetrics`) and is recorded as such.
- Fixed scripts and seeds: the window scripts are generated from fixed parameters, the corpus is
  pinned by sha256.

### Quiet windows on a shared machine

While it measures, the harness holds `/tmp/ossuary-bench.lock` (its PID, start time and what it is
doing, as JSON); other agents pause heavy builds while it exists. It holds the lock for at most 9
minutes at a time, then releases it for 45 s. After taking the lock it waits (up to 5 minutes) for
two consecutive one-second samples with at least 75% idle CPU, and records what it got.
`bench/corpus/gen.py` refuses to run while the lock is held.

The machine never gets quieter than about 4 busy cores: `coreaudiod` uses 1.8-1.9 cores
continuously and two `CGPDFService` processes about one core each, none of them ours. During the
runs below idle CPU was 75-87% and the load average 5-13; other agents' compiles still ran
during some windows. See "How noisy" for what that does to each metric.

### Cold

`purge` needs root and `sudo` asks for a password, so there is no true cold cache. `--mode cold`
gets as close as it can without one: every repetition opens a fresh copy of the file at a new
path, written with `F_NOCACHE` so that its pages do not enter the page cache (checked with
`mincore`: the share of the copy's pages resident when it is opened is in the run's JSON), in a
fresh process, with fresh app directories (`RUNE_DIRS_ROOT`: no session, no caches). The app
binary and the system libraries stay warm. Separately, the **first launch of a newly built or
installed binary** costs 0.4-0.9 s before `main` (the system's code-signature and malware checks on
first execution); warm-ups absorb it, and it is reported once below.

<!-- results:start -->
<!-- results:end -->


## The heavy and hostile corpus

`bench/corpus/manifest.toml` lists every file with its source, licence, sha256, what it stresses
and, where there is one, the public report of another reader struggling with it.
`bench/corpus/fetch.sh` downloads them (2.6 GB, sha256-checked) and `gen.py` makes the generated
variants (`qpdf` for joins, linearization and object streams). Nothing is redistributed.

First contact with each file: `reader-bench open` in a fresh process (warm file cache): open, the
~640 px preview the app shows first, the first 512 px tile at 2x, the whole page at 2x on 8 threads.

| File | Pages | Size | Open | Preview | First tile 2x | Page 2x | Others struggle? |
|---|---:|---:|---:|---:|---:|---:|---|
| Arm ARM DDI0487 M.d | 17,150 | 129 MB | **489 ms** | 14 ms | 0.7 ms | 2.9 ms | |
| US Code Title 42 (2022) | 9,277 | 37 MB | 60 ms | 4.5 ms | 3.6 ms | 4.9 ms | |
| same, xref destroyed (generated) | 9,277 | 37 MB | **332 ms** | 5.3 ms | 4.3 ms | 8.7 ms | |
| same, linearized (generated) | 9,277 | 37 MB | 114 ms | 4.5 ms | 4.0 ms | 18 ms | |
| same, object streams (generated) | 9,277 | 35 MB | 81 ms | 4.4 ms | 4.9 ms | 5.9 ms | |
| Intel SDM, combined volumes | 5,057 | 25 MB | **178 ms** | 4.9 ms | 3.0 ms | 3.3 ms | |
| US Code Title 26 (2023) | 4,211 | 17 MB | 27 ms | 6.3 ms | 5.0 ms | 5.8 ms | |
| Gigabyte scan archive (generated: Codex Gigas + Britannica 31, 32) | 3,010 | 1.07 GB | 59 ms | 75 ms | 107 ms | 169 ms | |
| Consolidated Appropriations Act 2021 | 2,124 | 5 MB | 9.6 ms | 3.4 ms | 3.4 ms | 4.0 ms | |
| Britannica 1922 vol. 32 (scan, OCR layer) | 1,209 | 307 MB | 4.2 ms | 155 ms | 228 ms | 253 ms | |
| Codex Gigas (colour scans) | 612 | 508 MB | 3.0 ms | 95 ms | 98 ms | 119 ms | |
| MIC white paper 2023 (Japanese fonts) | 307 | 22 MB | 27 ms | 192 ms | 163 ms | **871 ms** | |
| Hastings bid set (CAD sheets) | 77 | 22 MB | 2.3 ms | 56 ms | 47 ms | 155 ms | |
| Providence plan set (CAD) | 87 | 29 MB | 10 ms | 217 ms | 115 ms | 256 ms | |
| Tisséo transit map | 1 | 3.2 MB | 0.7 ms | **811 ms** | **434 ms** | 1,028 ms | Firefox: [bug 1791583](https://bugzilla.mozilla.org/show_bug.cgi?id=1791583); in Firefox's Talos PDF performance set |
| VRR Wuppertal transit map | 1 | 5.6 MB | 0.6 ms | **975 ms** | **890 ms** | 842 ms | pdf.js: [#2541 "Huge PDF renders slow"](https://github.com/mozilla/pdf.js/issues/2541) |
| USGS SIM 3267 geologic map | 1 | 33 MB | 0.7 ms | **863 ms** | **1,207 ms** | 1,314 ms | |
| USGS SIM 3437 geologic map | 1 | 7.8 MB | 0.6 ms | 265 ms | **4,572 ms** | 4,507 ms | |
| pdf.js perf: mesh patches | 1 | 24 KB | 0.4 ms | 165 ms | **780 ms** | 924 ms | Talos set |
| pdf.js perf: soft masks | 1 | 134 KB | 0.4 ms | 153 ms | 159 ms | 230 ms | Talos set |
| pdf.js perf: group stacks | 1 | 158 KB | 0.5 ms | 85 ms | 33 ms | 217 ms | Talos set |
| pdf.js perf: JPX | 1 | 525 KB | 0.4 ms | 88 ms | 244 ms | 230 ms | Talos set |
| pdf.js perf: Type3 bitmap fonts | 1 | 30 KB | 0.4 ms | 112 ms | 98 ms | 79 ms | Talos set |
| 20,000 annotations (generated) | 100 | 3.8 MB | 11 ms | 2.2 ms | 1.4 ms | 5.3 ms | |
| 5,000 form fields (generated) | 100 | 2.5 MB | 11 ms | 1.9 ms | 1.4 ms | 3.7 ms | |

Every file opened and rendered; none crashed, hung or hit a budget (no `truncated` output).

**Other readers on these files, with evidence.**
- **Preview** (measured here, `--suite readers`): peaks above 2 GB and stays busy for more than
  8 s on the USGS map, which it draws with the hidden orthoimage layer on. Public reports of the
  same pattern: [Preview beachballs on a 2,000-page PDF](https://forums.macrumors.com/threads/preview-and-large-pdfs.2408889/),
  [Preview struggles with CAD drawings](https://forums.macrumors.com/threads/preview-struggles-with-large-pdf-files.2017437/),
  [lag scrolling large PDFs](https://apple.stackexchange.com/questions/26357/how-to-reduce-lag-when-scrolling-in-preview).
- **Firefox (pdf.js)**: the Tisséo map is in Firefox's own performance test set (Talos, see
  pdf.js `test/test_manifest.json`) after [bug 1791583](https://bugzilla.mozilla.org/show_bug.cgi?id=1791583);
  [#2541](https://github.com/mozilla/pdf.js/issues/2541) (the Wuppertal map) and
  [#5102 "zoomed vectors slow"](https://github.com/mozilla/pdf.js/issues/5102) (up to 30 s to draw a CAD drawing at 270%) are the classic reports.
- **Chrome (PDFium)**: [PDFium issue 723](https://groups.google.com/g/pdfium-bugs/c/izTos6B566Q)
  (severely slow rendering of CAD-converted vector content), and a
  [2026 macOS scrolling regression in Chrome 146](https://issuetracker.google.com/issues/499717573).
  The engine benchmark measured PDFium at 1.4-2.1 s for the USGS map's first page.
- **MuPDF** draws the hidden map layers too and took 2.9 s on the USGS map in the engine benchmark.

## Scoreboard: us against the other readers

### How fair each comparison is

- **Launch to window on screen: fair, with one caveat.** Preview is started through Launch
  Services (`open -n`, as Finder does), which adds a round trip ours and the browsers do not pay
  (ours and the browsers are exec'd directly); the gap is far larger than that round trip.
  Chrome and Firefox start with warm private profiles; the owner's own browser instances are not
  touched.
- **CPU settled: a rough proxy, unfair in both directions.** It is the only "done drawing" signal
  without screen capture. Browsers do unrelated background work after launch (Firefox never goes
  quiet within 6 s), which inflates theirs; our app runs OCR on images in the background (Codex
  Gigas, the paper's figure), which inflates ours. Use it for large gaps only.
- **Memory: fair for what the user pays, not for engine efficiency.** Browsers are summed over
  every process (GPU, network, utility processes included), Preview over itself and its
  `CGPDFService` render services. Preview opens a larger window than the 1180×860 the others
  get, so it draws more pixels.
- **Engine level: fair.** Same file, page, scale and tile size in a fresh process for every
  engine. pdf.js runs under Node with a Skia canvas, not inside Firefox, so it is an engine number,
  not Firefox's.
- **Not compared, plainly:** scroll smoothness, zoom-to-sharp, in-app search, close-all and the
  10k-page scroll-through in the other readers. Driving them needs Accessibility or Screen
  Recording permission, which this machine does not grant to the benchmark. Engine-level search,
  zoom tiles and memory stand in where they can.

<!-- scoreboard:start -->

Generated by `bench/scoreboard.py` from `20261127T095504-default-warm.json`.
Each cell shows the other reader's median, then whether **we** are better or worse and by what factor (theirs ÷ ours for
times and memory; lower is better). Within 5% counts as the same.

**Tally: better in 96, worse in 19, the same in 2 of 117 comparisons.**

**Over 1 GB, ours:** map_tisseo 3,461 MB at rest; tabs10 1,133 MB at rest; map_tisseo 4,589 MB peak; map_usgs_sim3267 3,554 MB peak; tabs10 1,467 MB peak.
**Over 1 GB, others** (documents): Chrome 5 (arm_arm, codex_gigas, intel_sdm, tabs10, uscode_t42); Firefox 10 (arm_arm, book3120, codex_gigas, intel_sdm, map_tisseo, map_usgs, map_usgs_sim3267, paper, tabs10, uscode_t42); Preview 2 (map_usgs, tabs10).

### App level: real launches, same files, same observation window

**Launch to window on screen (ms)**

| document | Ours | Preview | Chrome | Firefox |
|---|---:|---:|---:|---:|
| arm_arm | 88.4 | none within the window · better | 315 · better ×3.6 | 620 · better ×7.0 |
| book3120 | 98.5 | 1,304 · better ×13.2 | 340 · better ×3.5 | 617 · better ×6.3 |
| codex_gigas | 133 | 579 · better ×4.4 | 370 · better ×2.8 | 820 · better ×6.2 |
| intel_sdm | 94.9 | 2,038 · better ×21.5 | 329 · better ×3.5 | 616 · better ×6.5 |
| map_tisseo | 130 | 760 · better ×5.8 | 387 · better ×3.0 | 875 · better ×6.7 |
| map_usgs | 94.4 | 651 · better ×6.9 | 343 · better ×3.6 | 624 · better ×6.6 |
| map_usgs_sim3267 | 111 | 717 · better ×6.5 | 377 · better ×3.4 | 919 · better ×8.3 |
| paper | 109 | 421 · better ×3.9 | 324 · better ×3.0 | 615 · better ×5.7 |
| uscode_t42 | 132 | none within the window · better | 380 · better ×2.9 | 769 · better ×5.8 |

**Launch to CPU settled, the 'done drawing' proxy (ms)**

| document | Ours | Preview | Chrome | Firefox |
|---|---:|---:|---:|---:|
| arm_arm | 294 | 9,998 · better ×34.0 | 2,543 · better ×8.6 | 9,973 · better ×33.9 |
| book3120 | 140 | 1,595 · better ×11.4 | 2,458 · better ×17.6 | 5,990 · better ×42.9 |
| codex_gigas | 4,052 | 1,431 · **worse ×2.8** | 4,137 · same | 9,591 · better ×2.4 |
| intel_sdm | 486 | 2,918 · better ×6.0 | 2,416 · better ×5.0 | 5,933 · better ×12.2 |
| map_tisseo | 2,560 | 10,010 · better ×3.9 | 2,399 · **worse ×1.1** | 9,543 · better ×3.7 |
| map_usgs | 166 | 8,614 · better ×51.8 | 3,306 · better ×19.9 | 10,028 · better ×60.3 |
| map_usgs_sim3267 | 7,821 | 2,061 · **worse ×3.8** | 3,625 · **worse ×2.2** | 9,465 · better ×1.2 |
| paper | 464 | 1,683 · better ×3.6 | 2,404 · better ×5.2 | 5,882 · better ×12.7 |
| uscode_t42 | 192 | 5,998 · better ×31.3 | 2,474 · better ×12.9 | 5,893 · better ×30.8 |
| tabs10 | 771 | 25,018 · better ×32.5 | 19,434 · better ×25.2 | 24,780 · better ×32.1 |

**Physical footprint at the end of the window (MB, all processes)**

| document | Ours | Preview | Chrome | Firefox |
|---|---:|---:|---:|---:|
| arm_arm | 402 | 835 · better ×2.1 | 1,208 · better ×3.0 | 1,776 · better ×4.4 |
| book3120 | 173 | 214 · better ×1.2 | 482 · better ×2.8 | 1,552 · better ×9.0 |
| codex_gigas | 439 | 140 · **worse ×3.1** | 1,774 · better ×4.0 | 1,871 · better ×4.3 |
| intel_sdm | 345 | 463 · better ×1.3 | 635 · better ×1.8 | 1,562 · better ×4.5 |
| map_tisseo | 3,461 | 456 · **worse ×7.6** | 335 · **worse ×10.3** | 1,323 · **worse ×2.6** |
| map_usgs | 384 | 432 · better ×1.1 | 430 · better ×1.1 | 1,741 · better ×4.5 |
| map_usgs_sim3267 | 870 | 277 · **worse ×3.1** | 423 · **worse ×2.1** | 1,260 · better ×1.4 |
| paper | 312 | 225 · **worse ×1.4** | 380 · better ×1.2 | 1,387 · better ×4.4 |
| uscode_t42 | 197 | 263 · better ×1.3 | 635 · better ×3.2 | 1,541 · better ×7.8 |
| tabs10 | 1,133 | 1,679 · better ×1.5 | 3,162 · better ×2.8 | 4,703 · better ×4.2 |

**Peak physical footprint (MB, all processes)**

| document | Ours | Preview | Chrome | Firefox |
|---|---:|---:|---:|---:|
| arm_arm | 597 | 835 · better ×1.4 | 1,638 · better ×2.7 | 1,884 · better ×3.2 |
| book3120 | 367 | 388 · better ×1.1 | 926 · better ×2.5 | 1,635 · better ×4.5 |
| codex_gigas | 904 | 407 · **worse ×2.2** | 2,197 · better ×2.4 | 2,099 · better ×2.3 |
| intel_sdm | 668 | 651 · same | 1,064 · better ×1.6 | 1,644 · better ×2.5 |
| map_tisseo | 4,589 | 529 · **worse ×8.7** | 763 · **worse ×6.0** | 1,637 · **worse ×2.8** |
| map_usgs | 583 | 2,048 · better ×3.5 | 861 · better ×1.5 | 3,575 · better ×6.1 |
| map_usgs_sim3267 | 3,554 | 701 · **worse ×5.1** | 854 · **worse ×4.2** | 7,047 · better ×2.0 |
| paper | 636 | 387 · **worse ×1.6** | 813 · better ×1.3 | 1,432 · better ×2.3 |
| uscode_t42 | 392 | 263 · **worse ×1.5** | 1,053 · better ×2.7 | 1,632 · better ×4.2 |
| tabs10 | 1,467 | 1,767 · better ×1.2 | 3,960 · better ×2.7 | 8,646 · better ×5.9 |

### Engine level: each engine in a fresh process, same file, page and scale

<!-- scoreboard:end -->
