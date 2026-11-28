# Benchmarks

How fast the reader is, how much memory it uses, and how it compares with the readers people
already have, measured so that the numbers can be trusted and rerun. Everything here comes from
`bench/`: the harness (`bench/run.py`), the scoreboard (`bench/scoreboard.py`), the heavy corpus
(`bench/corpus/`) and small tools (`bench/tools/`). Results are JSON in `out/bench/` (gitignored);
the tables below are copied from runs on 27 November 2026.

**Reference machine (from 27 November, 11:15): `macbook-m4`**, Apple M4 Max (14 cores), 36 GB,
macOS 27.2.1, on AC power, built-in Liquid Retina XDR display at 2x and **120 Hz** (ProMotion).
It runs nothing but measurements. It has no compiler, git or credentials: binaries are built on
the M5 with `--profile perf`, packed by `bench/tools/pack.sh` with the harness, the other engines
and the corpus, copied over, and run by `bench/tools/benchhost.sh` (a standalone Python 3.12 and
Node 26 in `~/bench`; Chrome 158.0.8127.89 and Firefox 161.0 installed from their DMGs into
`~/Applications`; Brave 158.1.100.59 and Preview from the system). It holds its own
`/tmp/reader-bench.lock`: at most 9 minutes per hold, then at least 2 minutes free.

**Secondary machine:** the M5 Max (6 performance + 12 efficiency cores, 48 GB, macOS 26.7.1) where
the first version of these tables was measured, shared with five other agents; its window opens on
an external 5K panel at 60 Hz. M5 numbers below are labelled as such and kept for comparison only.

**Background daemons.** A fresh Mac spends its first day on photo analysis (`mediaanalysisd`,
300-350% CPU) and Apple Intelligence model compilation (`ANECompilerService`, one core for 15+
hours on the M4). The harness samples the busiest non-benchmark processes at every repetition,
waits (without the lock) until the known daemons are idle before each hold, and marks every
metric **noisy** whose repetitions saw them above 25% CPU (`--daemon-max`); the samples are in the
result's `background` field, and noisy rows say so in the tables.

<!-- summary:start -->
## Status (28 November, 00:35)

- **Scoreboard re-measured on the M4 on current `main` (`44c1d03`)**, 27 November 22:23 to 28
  November 00:32: readers (ours with GPU pages and with CPU tiles, Preview, Chrome, Firefox) on nine
  heavy documents and ten tabs, the engines on thirteen, `gpu_ab` and the memory scenarios. Daemons
  were idle before every hold; rows where `ANECompilerService` woke up mid-run carry the noisy mark
  (its samples are in each result's `background` field).
- **Build.** The scoreboard run used the lead's `target/release` app and CLI (16 codegen units) and a
  `perf` `reader-bench`; the previous M4 run was all `perf`. Everything the comparison flagged for our
  app was measured again on a `perf` build of the same commit (28 November 00:09-00:32): it
  reproduces the release numbers (window on screen within 8 ms, memory within 8%), so the
  regressions below come from the code, not the profile.
- **Against the other readers:** better in 239, worse in 101, the same in 7 of 347 comparisons (the
  previous M4 run, scored the same way: 230 / 113 / 4). Details in the scoreboard below.
- **Not measured:** scrolling and zooming in the other readers (`--suite motion` needs Screen
  Recording, which only the M5 grants); Acrobat, Skim and PDF Expert (not installed on the M4).

## Against the previous M4 run (main `760d2aa`, 27 November 13:21-16:05)

`bench/run.py --compare` on the merged runs (`bench/tools/merge.py`). Three runs a side cannot reach
the rank test's p < 0.01, so a change now also counts when every new run lies outside the
baseline's range by more than the noise (5%, or twice the baseline's CV). Calibration: the same
test flags 12 of 416 rows of the other readers and engines, whose binaries did not change (2.9%,
5-12% each, one PDFKit open at +35%); it flags 85 of our 224 rows. Changes under ~10% below are
within that band.

**Regressions** (both builds agree):

1. **GPU path: window on screen 10-21 ms later.** Paper 99 → 111 ms, book3120 87 → 109, Arm manual
   95 → 110, US Code Title 42 101 → 112, Codex Gigas 106 → 116. The CPU path did not move (89-109
   ms on all nine documents), so the GPU renderer now puts the window on screen 10-30 ms after the
   CPU tiles on eight of nine documents; in the previous run they were level.
2. **Codex Gigas (scans) holds much more.** At the end of the window 683 → 1,039 MB with GPU pages
   (+52%), 575 → 834 MB with CPU tiles (+45%); peaks +26-32% (1,104 → 1,454 MB); CPU settles
   1.9 → 2.2-2.3 s. Preview ends at 175 MB.
3. **Large documents at rest.** Arm manual in the reader: end +14% (GPU) / +20% (CPU), peak
   +11-13%, CPU-path settle 257 → 357 ms; memory scenarios: Arm opened and at rest 378 → 436 MB
   (+15%), the 1 GB file 776 → 898 MB (+16%).
4. **Empty window** 61.8 → 68.9 MB (+12%).
5. **Zoom loop on USGS SIM 3267: growth from cycle 1 to 3** 122 → 222 MB (release) and 525 MB
   (perf). One loop per build, so watch rather than proof; its peak fell 29% (4.4 → 3.1 GB).
6. Inside the noise band: USGS map end +6%, ten tabs peak +6-9%, ten tabs CPU-path settle
   732 → 882 ms (n=2), `gpu_ab` PDF Reference first run +6% (n=2).

**Gains:**

- **Mesh-shading maps no longer explode.** Tisséo in the reader: peak 12.8 GB → 440 MB, end
  11.6 GB → 229 MB, both renderers; in the core its first page at 2x 575 → 217 ms, the 8x tile
  1,793 → 508 ms, peak 2.7 GB → 257 MB. USGS SIM 3267: peak 4.2 → 2.2 GB (GPU), 2.7 → 2.0 GB (CPU);
  the zoom loop's peak 4.4 → 3.1 GB.
- **Ten heavy tabs:** 12.9 → 3.6 GB while switching; after closing them all 10.9 GB → 0.6 GB
  (517-534 MB retained over an empty window, was 10.9 GB).
- **Scroll-through memory** 28-35% lower (Arm manual peak 3.5 → 2.3 GB, Intel SDM 2.3 → 1.7 GB).
- **Settling after open:** paper 1.73 → 0.15 s, Intel SDM 1.76 → 0.45 s, Tisséo 1.3 → 0.23 s,
  SIM 3267 2.4 → 0.44 s, with either renderer.
- **Memory at rest after open:** paper 260 → 119 MB, US Code Title 42 242 → 156 MB, the omnibus
  bill 188 → 117 MB.

**Not a regression:** with ten tabs on the GPU path, one rep in two sometimes keeps the CPU busy for
~23 s instead of settling in 0.9 s (24.0 s in the previous run, 22.9 s in the perf rerun, not in the
release run; never on the CPU path; no daemon above 4% in those reps). It predates this build.
*Explained (gpu-regress, M4):* Vision preparing its text-recognition models on its first use after
the machine has been idle (12.6-24.7 s, mostly waiting on the ANE compiler; the scan tab asks for
OCR at once), on either renderer: with the CPU path launched first, the CPU rep was the slow one.
The GPU reps run first, so they always took it. The readers suite now warms Vision up with one
launch on the scan right before each ten-tab rep (`warm_vision`).

**Where we win and lose against the other readers (this run):**

- **Launch to window on screen: better on all 27** (ours 100-123 ms against Preview 434-2,642 ms or
  nothing within the window, Chrome 294-322, Firefox 806-820).
- **Settling: better or level on all 30** (ours 0.1-0.45 s on eight documents; Codex Gigas 2.3 s,
  level with Preview; ten tabs 0.9 s against 20-25 s).
- **Memory at the end: better on 25 of 30.** We lose on SIM 3267 to all three (1,814 MB against
  Preview 249, Chrome 438, Firefox 1,305), on Codex Gigas to Preview (1,045 against 175) and on the
  USGS map to Chrome (542 against 445). Ten tabs: 589 MB against 1.7, 3.3 and 4.9 GB.
- **Peak memory: worse than Preview on six of ten** (×1.1-1.4 on text, ×3.4 on Codex Gigas, ×4.1
  on SIM 3267) and than Chrome on SIM 3267 (×2.4).
- **Engines:** open plus first page at 2x better than every engine on 12 of 13 documents (not the
  CJK white paper: 353 ms against 60-155 in PDFium, CoreGraphics, PDFKit and MuPDF); every search metric better. **The 8x zoom tile is worse
  than PDFium on all 13** and than CoreGraphics and PDFKit on 11 (bottleneck 3); the engine's peak
  footprint is worse than PDFium, CoreGraphics, PDFKit and MuPDF on 9-12 of 13.

## Summary (first version, 27 November 2026, M5)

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
- **Search** (at the time) was one thread from page 1 with no text kept between queries: 1.0 s on
  1,310 pages, 2.2 s on 3,120, the same again for every keystroke. **Since fixed on `main`** by the
  text index: the 17,150-page Arm manual in 0.89 s cold, 0.24 ms again (bottleneck 5).
- **Scrolling** drops 6-7 frames per 2 s fling at 60 Hz on long text documents (present-to-present,
  in a real window); the headless "1 frame over budget" figure did not show it.
- **Zoom to sharp** on maps is 138-185 ms on screen (claimed 215-260 ms);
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


**Benchmarking another branch** (the `search` branch, the GPU renderer): the core, CLI, open and
render suites work on any branch whose `reader-core` keeps `Document::open`, `render`,
`text_page` and `search`; the window suites need the app's trace hooks
(`apps/desktop/src/frames.rs` and about twenty trace lines in `app.rs` and `tiles.rs`, all behind
`READER_TRACE`). Merge `bench` into the branch (they are small and conflict-free so far), build
with `--profile perf`, run the same suites, and compare:

```sh
git worktree add ../reader-search origin/search && cd ../reader-search && git merge origin/bench
cargo build --profile perf -p reader-desktop -p reader-cli -p reader-bench
bench/run.py --suite search_huge,startup && bench/run.py --compare ../pdf-reader-bench/bench/baseline.json out/bench/latest.json
```

`bench/` is a workspace member (`reader-bench`) rather than a standalone crate so that it measures
the `reader-core` the app ships: same compiler, lockfile and `perf` profile, no second build of
hayro. It has no dependency besides `reader-core` and `libc` (for the footprint).

## What is measured, and how

### Launch and first page (`--suite startup`)

A real launch of the app in a window, not an in-process timer. An external launcher
(`bench/tools/launch.swift`) spawns the app, timestamps the spawn, timestamps every line the app
writes as it arrives, and polls the window server (`CGWindowListCopyWindowInfo`, every 2 ms) for the
moment the app's window is on screen. The app, with `READER_TRACE=1` and `READER_FRAMES=FILE`,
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
- The window server reports the window on screen when it is ordered in; its first composited
  frame can follow by up to one refresh (16.7 ms here), so "on screen" for frames drawn before the
  window appeared is good to about one frame.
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
repetition a fresh process. OCR is the shipped CLI (its `ocr FILE -p N --json` command): its own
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
**Firefox on macOS 27** is started through Launch Services (`open -n -F -a Firefox --args -no-remote
-profile DIR`), with a fresh profile and `user.js` per run, and the enterprise policies in its
macOS defaults domain (`bench/tools/firefox-policies.sh`: no first run, welcome, onboarding,
default-browser check, telemetry, studies or updates; the app bundle stays untouched and signed).
Started as our child it inherits our privacy identity, which macOS 27 does not let create
`~/Library/Application Support/Firefox`, and it stops at a "profile missing" alert. Memory and CPU
are summed over every Firefox process started after the launch.

- **Engine level** (`--suite engines`): each engine in a fresh process on the same file and page:
  open plus the first page at 2x, the first 512 px tile at 8x after the page was shown at 2x (the
  zoom), the process's peak footprint, and search. PDFium (chromium/8179) is Chrome's engine;
  CoreGraphics and PDFKit are Preview's; pdf.js 4.10 (run under Node with @napi-rs/canvas) is
  Firefox's; MuPDF 1.26 (via mupdf-rs, AGPL, reference build only) is the engine of sioyek, Zathura
  and others. "Ours" is `reader-core` at this commit. The harness is the engine benchmark's
  (`origin/engine-bench:bench/engines`), built by `bench/tools/setup-engines.sh`.

### Scrolling and zoom in other readers (`--suite motion`)

The same input for every reader, observed the same way from outside:

- **Observer** (`bench/tools/observe.swift`): ScreenCaptureKit records the reader's window and logs
  every frame with a hash of its pixels over the middle of the document area (sidebars and
  toolbars excluded); a frame whose hash differs from the one before is new content. SCK reports a
  frame at every refresh whether or not anything changed, so the hash, not its status, decides.
- **Driver** (`bench/tools/drive.mjs`), each app's own channel, no system-wide input: ours replays
  a `--window-script`; Chrome gets `Input.synthesizeScrollGesture` (the gesture Chrome's own
  scrolling benchmarks use: wheel events through DevTools are acknowledged one at a time, p50
  ~100 ms, and pile up) and a press of its PDF viewer's own "Zoom in" button (it takes no ⌘= from
  DevTools key events); Firefox gets one WebDriver BiDi wheel action with a duration (Firefox
  interpolates the wheel events itself) and ⌘= key actions. Preview has no such channel and is
  left out.
- **Fair start:** the input waits until the window has shown no new content for 1.5 s after it
  first changed (a blank page while loading is quiet too), up to 30 s; runs where the reader was
  still drawing when the input came are dropped and counted.
- **Figures** (`bench/tools/motion.py`): during a 2 s fling at 4,200 pt/s, the share of refreshes
  that show new content, refreshes missed, the longest stall, and the time for the view to stop
  changing afterwards; for each zoom step, the first visible change and the time until the view
  stops changing (sharp).
- **Not equal, and said so:** the input paths differ (in-process script, DevTools, BiDi), so
  first-response times are not compared; Chrome's gesture and Firefox's interpolated wheel move
  at their own pace within the same distance and duration.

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

While it measures, the harness holds `/tmp/reader-bench.lock` (its PID, start time and what it is
doing, as JSON); other agents pause heavy builds while it exists. It holds the lock for at most 9
minutes at a time, then releases it for 45 s. After taking the lock it waits (up to 5 minutes) for
two consecutive one-second samples with at least 75% idle CPU, and records what it got.
`bench/corpus/gen.py` refuses to run while the lock is held.

The machine never gets quieter than about 4 busy cores: `coreaudiod` uses 1.8-1.9 cores
continuously and two `CGPDFService` processes about one core each, none of them ours. Another agent's
run hung the GPU from about 10:04 to 10:23 on 27 November; reader comparisons taken in that
window were measured again afterwards (the core and engine numbers are CPU work and unaffected). During the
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
## Results on the default documents (warm, 27 November 2026)

Medians of 11 launches or processes unless noted; p95 and the 95% confidence interval of the
median are in `bench/baseline.json` and `out/bench/`. Commit `9949211` (app at `main` `b8f8908` plus
the trace hooks, which cost nothing when off).

### Launch to first page

| Document | init | First frame encoded | Window on screen | First page ready (old metric) | **First page on screen** | View sharp on screen | Open to first page on screen |
|---|---:|---:|---:|---:|---:|---:|---:|
| (no document) | 36 | 75 | 93 | | | | |
| Paper, 15 pages | 38 | 80 | 106 | 99 | **116** | 116 | 78 |
| Book, 501 pages | 41 | 82 | 113 | 101 | **116** | 116 | 78 |
| Spec, 1,310 pages | 41 | 79 | 109 | 98 | **113** | 113 | 71 |
| Book, 3,120 pages | 40 | 78 | 106 | 96 | **111** | 111 | 72 |
| Scan | 40 | 88 | 121 | 109 | **121** | 121 | 79 |
| NPS Yosemite map | 43 | 90 | 119 | 149 | **173** | 200 | 128 |

All in ms; CV 6-13%. The USGS map, the CAD set and the 300 dpi scan ran while the heavy corpus was
downloading (CV 37-75%) and are re-measured below. Where the time goes on a text document
(Rune's marks, paper): process start to the event loop 30 ms, AppKit launch 15 ms, **native window
creation 49-52 ms** (`window.create` to `window.native`), first frame 6 ms, then 23-44 ms of GPU
work on the first frame (`frame.first.gpu_done`) and the window ordered in. The document is open
and its first page rendered long before the window exists: the first tile lands 7 ms after
`init`. **Startup is Rune's window path, not the reader.**

**First launch of a new binary:** 0.4-0.9 s before `main` (seen on every fresh build: `init` at
935-976 ms), the system's first-execution checks. Users see it once after installing or updating.

### Opening and rendering (core, fresh process)

| Document | Open | Preview (~640 px) | First tile 2x | Page 2x (8 threads) | Tile 8x: first (records list) | from list | direct |
|---|---:|---:|---:|---:|---:|---:|---:|
| Paper | 0.16 | 3.0 | 2.0 | 1.8 | 5.9 | 0.16 | 0.70 |
| Book, 501 pages | 1.1 | 6.4 | 5.3 | 6.4 | | | |
| Spec, 1,310 pages | 9.2 | 0.63 | 0.45 | 0.74 | 4.0 | 0.11 | 0.40 |
| Book, 3,120 pages | 5.9 | 0.54 | 0.33 | 1.2 | | | |
| Scan | 0.18 | 18 | 25 | 23 | | | |
| USGS map | 0.15 | 102 | 59 | 75 | 86 | 2.6 | 43 |
| NPS map | 0.11 | 87 | 86 | 86 | 78 | 1.4 | 59 |
| CAD set | 0.27 | 2.1 | 1.3 | 8.7 | 3.5 | 0.12 | 1.7 |

ms. **Open time grows with page count** (page tree walked at open): 9 ms for 1,310 pages, 60 ms for
9,277, 178 ms for the 5,057-page Intel SDM and **489 ms for the 17,150-page Arm manual**; a
destroyed xref costs 332 ms on 9,277 pages (heavy corpus table below).

### Zoom to sharp (real window, ⌘= steps, on screen)

| Document | Step 1 | Step 2 | Step 3 |
|---|---:|---:|---:|
| Paper | 29 | 63 | 68 |
| USGS map | 138 | 150 | 149 |
| NPS map | 151 | 164 | 185 |

ms, median of 5, CV 6-20%.

### Scrolling (real window, 2 s of 120 Hz wheel events, 60 Hz display)

| Document | Present interval p50 / p95 / p99 | Dropped frames per run | Frame CPU p50 / p95 |
|---|---|---:|---|
| Spec, 1,310 pages (4,200 pt/s) | 16.7 / 33.3 / 33.3 ms | 7 | 1.2 / 7.1 ms |
| Book, 3,120 pages (4,200 pt/s) | 16.7 / 16.7 / 33.3 ms | 6 | 1.4 / 7.1 ms |
| USGS map (2,400 pt/s) | 16.7 / 16.7 / 31.0 ms | 2 | 0.2 / 0.4 ms |
| Scan (4,200 pt/s) | 16.7 / 16.7 / 16.7 ms | 1 | 0.3 / 3.2 ms |

Median of 5 runs, ~120 frames each. Frame CPU stays under the 8.3 ms budget of 120 Hz at p95, so
the drops are not the app's CPU time: see bottleneck 4.

### Text, search, OCR, CLI

| What | Median |
|---|---:|
| Text layer per page: paper / 501-page book / spec / 3,120-page book | 1.3 / 0.32 / 0.80 / 0.75 ms |
| Whole-document search, core (one thread): paper / 501 p / 1,310 p / 3,120 p | 24 ms / 191 ms / **1,016 ms** / **2,198 ms** |
| First hit | 1.2-9.4 ms |
| OCR, 300 dpi scan page (Vision, accurate / `--fast`) | 683 / 401 ms (p95 830 / 498) |
| CLI `--version` | 3.6 ms |
| CLI `info`: paper / 1,310 p / 3,120 p / USGS map | 11.5 / 229 / 527 / 83 ms |
| CLI `text -p 1-50`: paper / 1,310 p / 3,120 p | 3.9 / 31 / 34 ms |
| CLI `search` (parallel): paper / 1,310 p / 3,120 p | 12 / 242 / 513 ms |
| CLI `render --scale 1`, USGS map | 116 ms |

### Memory (app, physical footprint)

| Document | At rest (3.5 s) | Peak |
|---|---:|---:|
| Empty window | 55 MB | |
| Paper, 15 pages | 308 MB | 633 MB |
| Spec, 1,310 pages | 185 MB | 379 MB |
| Book, 3,120 pages | 186 MB | 381 MB |
| USGS map | 403 MB | 597 MB |
| NPS map | 375 MB | 569 MB |
| Scan | 426 MB | 766 MB |
| Six tabs open | 816 MB | |
| **Six tabs, all closed** | **723 MB** | |

CV under 3% except the tabs (9%).

### How noisy, and which metrics to trust

| Metric | CV here | Trust |
|---|---|---|
| Clock agreement (process age vs external) | offset 0.08-0.2 ms | **High.** The in-app trace and the external clock agree. |
| Launch, first page, window (text documents) | 6-13% | **Good for differences above ~15 ms.** Window creation varies with the window server. |
| Launch on heavy files (maps, CAD) | 6-10% quiet, up to 75% under load | **Only in a quiet window.** It needs eight cores; other agents' builds double it. |
| Core open, render, tiles (≥ 1 ms) | 1-5% | **High.** Sub-millisecond numbers carry timer and scheduling noise (CV 10-40%). |
| Search, text layer | 1-6% | **High.** |
| OCR | 10% | Good. |
| CLI | 2-15% | Good. |
| Zoom to sharp | 6-20% | Good for differences above ~20%. |
| Scroll: present intervals | quantised to 16.7 ms | Good for p50/p95. **Dropped-frame counts vary 20-80% run to run**: trust "drops happen", not the exact count. |
| Memory footprint | 0.3-3% | **High**, except right after a heavy page (10-20%). |
| Readers: window on screen | 1-16% | Good. |
| Readers: CPU settled | up to 80% | **Low**; a proxy, large gaps only. |
| Readers: memory | 0.5-3% | High (the tabs scenario 1-16%). |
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


## Where we lose, and the bottlenecks behind it

Ranked by how much they cost the user, with the evidence. Profiles are Time Profiler traces
(`bench/tools/profile.sh`, summarised by `bench/tools/xctrace_top.py`); raw files in
`out/bench/diag/`.

1. **Memory explodes on pages with mesh shadings (3.5-5.3 GB).** *Mostly fixed on `main` `44c1d03` (M4, 27 November): Tisséo peaks at 440 MB in the reader (was 12.8 GB) and its 8x tile takes 508 ms in the core (was 1.8 s); USGS SIM 3267 still peaks at 2.0-2.2 GB against Preview's 528 MB.* Earlier: Tisséo map: 3.5 GB at rest,
   4.6-5.3 GB peak in the app; USGS SIM 3267: 3.6 GB peak; Preview and Chrome stay under 0.9 GB on
   both. In the core alone, *one* whole-page render of the Tisséo map at 607×643 px peaks at
   2.0 GB, at 3568×3780 px 2.1 GB: memory does not depend on output size. The profile of that render:
   90% of the time under `ShadingPattern::encode`, in hayro-interpret's
   `TensorProductPatch::to_triangles` (26%), `SmallVec::clone` of the triangles (23%),
   `encode::sample_triangles` (20%) and `TensorProductPatch::interpolate` (16%). The page has no
   raster images, but 37 shadings, 339 transparency groups and 17 soft masks. Each mesh patch is
   tessellated at a fixed density on every render, never cached, and these pages get **no display
   list** (`list_mb 0`: soft masks are not recorded), so every 512 px tile re-interprets the whole
   page (0.7-0.8 s each) and the app's eight workers do it at once. What would fix it: tessellate
   to the device resolution of the tile, cache the tessellation per shading object, record soft
   masks and mesh shadings into display lists, and let one worker interpret a page that cannot be
   listed while the others wait.
2. **~~Open time grows with page count.~~ Fixed on `main` (lazy page tree).** Re-measured on the M4
   (noisy, but CV 0.2-5%): the Arm manual opens in 13.7 ms (was 489 ms), the Intel SDM in 5.1 ms
   (178), US Code Title 42 in 0.77 ms (60), with its xref destroyed in 5.4 ms (332); linearized and
   object-stream variants 0.7-1.0 ms. The first page renders in 1-2.4 ms after that.
3. **Zoom re-interprets the page at every new scale.** The first tile at a new scale records the
   page's display list at that scale: 1-7 ms on text pages where PDFium, CoreGraphics and PDFKit
   draw the same 8x tile in 0.1-0.7 ms, and 86-108 ms on the USGS map where PDFium takes 5.3 ms
   (it keeps the parsed page and culls). In the app this is 138-185 ms to sharp on maps. Fix: a scale-independent list (page space, transformed at replay), recorded once per
   page.
4. **Startup is Rune's window path.** Launch to first page on screen is 111-121 ms; the page is
   ready ~15 ms before the window is on screen. Rune's marks: native window creation 49-52 ms
   (`window.create` → `window.native`), the first frame's GPU work 23-44 ms, then the window is
   ordered in; frames drawn before that are reported unpresented by Metal. The reader's own work
   (open, plan, first tile) finishes by 50 ms. Fix belongs in Rune: create the native window and
   GPU surface earlier (in parallel with `init`), and present the first content frame as the
   window appears rather than one frame later. We are still 3-21× faster than the other readers.
5. **~~Search does a full pass per query.~~ Fixed on `main` (text index, all cores, from the page on
   screen, narrowing while typing).** On the M4: the Arm manual cold 0.89 s for the whole document
   (was 14.3 s), first hit 9.5 ms, the same search again 0.24 ms; US Code Title 42 cold 1.29 s,
   again 0.23 ms; the first keystroke on a just-opened document 1.2-1.5 s on the biggest files
   (it extracts what it must), every later key 0.1-6 ms; in the app the full query is done
   0.75-2.7 ms after its last key. PDFKit (Preview) takes 3.4-10.5 s for a whole-document search
   on the same files and peaks at 2.2-6.3 GB; pdf.js 1.4-4.6 s.
6. **Memory on small documents and scans is above Preview's.** Paper 312 MB at rest vs 225 MB,
   Codex Gigas 439 vs 140 MB, peaks 636 and 904 MB; an empty window is 55 MB. Each shown tile
   exists up to four times (core cache, `Pixels`, Rune's CPU atlas, the GPU texture), prefetch fills
   the 256 MB render budget, and OCR loads Vision's models for image pages. The
   `vmmap` breakdowns in `out/bench/diag/` split it by region.
7. **Closing tabs keeps the memory.** *Mostly fixed on `44c1d03` (M4): ten heavy tabs closed leave 517-534 MB over an empty window (69 MB), was 10.9 GB.* Earlier: Six tabs closed: 723 MB against 55 MB for an empty window.
   `close_tab` clears the shown tiles and the renderer's cache, but a document's display lists and
   caches go only when the last `Document` clone drops, and background holders (text prefetch, OCR,
   queued jobs) keep clones. Fix: drop every holder on close and call `forget_lists` explicitly.
8. **Scrolling drops frames that the CPU does not explain.** 6-7 dropped frames per 2 s fling at
   60 Hz with frame CPU p95 7.1 ms: the drops line up with frames that upload new tiles (the frame
   logs in `out/bench/diag/` have per-frame update and encode times). Tile uploads go through
   `Pixels` into Rune's atlas and then to the GPU in the frame that shows them.


### GPU renderer: fidelity (the GPU agent's sweep)

`crates/render-gpu/scripts/fidelity.sh` on `origin/gpu` (`45e4d97` with the bench hooks), 98 pages
of the default corpus and the pdf.js feature files, GPU render against the CPU render at 2x
(measured on the M5; pixels, not timings):

| | |
|---|---|
| SSIM, minimum / 10th percentile / median | **0.962** / 0.981 / 0.999 |
| Pages that fall back to the CPU | 2 of 98 |

Per page, GPU frame against the CPU render (median, ms; "list + encode" is the display list
recording and scene encoding the GPU path needs first):

| Document | CPU render | GPU, first frame | GPU, later frames | List + encode | Scene |
|---|---:|---:|---:|---:|---:|
| USGS map | 275 | 102 | 35 | 103 | 8.6 MB |
| NPS map | 214 | 52 | 8.1 | 115 | 2.2 MB |
| CAD set | 30 | 23 | 7.2 | 8.3 | 0.9 MB |
| Paper | 5.7 | 5.0 | 2.9 | 3.4 | 1.0 MB |
| Scan | 39 | 4.4 | 1.8 | 35 | 0 MB |
| 3,120-page book | 2.5 | 9.3 | 2.1 | 0.9 | 0.5 MB |

The GPU draws heavy pages 5-26× faster once the scene exists; recording the list is then the cost
(100-115 ms on the maps), which is bottleneck 3's scale-independent list again. The app-level
CPU-against-GPU comparison (startup, scrolling, zoom, pinch, memory, GPU use) is in the scoreboard.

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
- **Scrolling and zoom in Chrome and Firefox:** measured from outside with screen capture and
  driven through each browser's automation protocol (see "Scrolling and zoom in other readers");
  the input paths differ from ours, so only what reaches the screen is compared. It needs Screen
  Recording on the bench machine, so those rows are still empty.
- **Not compared, plainly:** anything in Preview beyond launch and memory (it has no automation
  channel short of system-wide synthetic input, which the benchmark does not send); in-app
  search, close-all and the 10k-page scroll-through in the other readers. Engine-level search,
  zoom tiles and memory stand in where they can.

<!-- scoreboard:start -->

Generated by `bench/scoreboard.py` from `new.json`.
Each cell shows the other reader's median, then whether **we** are better or worse and by what factor (theirs ÷ ours for
times and memory; lower is better). Within 5% counts as the same. The tally counts the other readers and engines
only, not our CPU path against our GPU path.

**Tally: better in 239, worse in 101, the same in 7 of 347 comparisons.**

### App level: real launches, same files, same observation window

**Launch to window on screen (ms)**

| document | Ours | Ours, CPU tiles | Preview | Chrome | Firefox |
|---|---:|---:|---:|---:|---:|
| arm_arm | 109 | 94.8 · **worse ×1.2** | none within the window · better | 304 · better ×2.8 | 812 · better ×7.4 |
| book3120 (noisy) | 113 | 93.8 · **worse ×1.2** | 1,552 · better ×13.7 | 322 · better ×2.9 | 813 · better ×7.2 |
| codex_gigas (noisy) | 123 | 99.1 · **worse ×1.2** | 506 · better ×4.1 | 312 · better ×2.5 | 815 · better ×6.6 |
| intel_sdm (noisy) | 107 | 93.5 · **worse ×1.1** | 2,642 · better ×24.7 | 318 · better ×3.0 | 818 · better ×7.6 |
| map_tisseo (noisy) | 100 | 109 · better ×1.1 | 649 · better ×6.5 | 315 · better ×3.1 | 820 · better ×8.2 |
| map_usgs (noisy) | 123 | 92.2 · **worse ×1.3** | 649 · better ×5.3 | 294 · better ×2.4 | 810 · better ×6.6 |
| map_usgs_sim3267 (noisy) | 101 | 89.0 · **worse ×1.1** | 643 · better ×6.4 | 309 · better ×3.1 | 806 · better ×8.0 |
| paper (noisy) | 110 | 99.8 · **worse ×1.1** | 434 · better ×3.9 | 319 · better ×2.9 | 813 · better ×7.4 |
| uscode_t42 | 112 | 98.1 · **worse ×1.1** | none within the window · better | 304 · better ×2.7 | 811 · better ×7.3 |

**Launch to CPU settled, the 'done drawing' proxy (ms)**

| document | Ours | Ours, CPU tiles | Preview | Chrome | Firefox |
|---|---:|---:|---:|---:|---:|
| arm_arm | 375 | 365 · same | 9,994 · better ×26.6 | 3,011 · better ×8.0 | 8,687 · better ×23.1 |
| book3120 (noisy) | 108 | 89.2 · **worse ×1.2** | 3,217 · better ×29.9 | 2,532 · better ×23.5 | 5,943 · better ×55.2 |
| codex_gigas (noisy) | 2,295 | 2,325 · same | 2,343 · same | 2,851 · better ×1.2 | 9,997 · better ×4.4 |
| intel_sdm (noisy) | 454 | 431 · **worse ×1.1** | 4,332 · better ×9.6 | 2,601 · better ×5.7 | 5,937 · better ×13.1 |
| map_tisseo (noisy) | 233 | 178 · **worse ×1.3** | 10,019 · better ×43.1 | 2,595 · better ×11.2 | 9,791 · better ×42.1 |
| map_usgs (noisy) | 220 | 260 · better ×1.2 | 8,630 · better ×39.2 | 3,270 · better ×14.9 | 9,074 · better ×41.2 |
| map_usgs_sim3267 (noisy) | 436 | 443 · same | 2,893 · better ×6.6 | 2,546 · better ×5.8 | 8,609 · better ×19.8 |
| paper (noisy) | 154 | 149 · same | 2,098 · better ×13.6 | 2,591 · better ×16.8 | 5,961 · better ×38.7 |
| uscode_t42 | 107 | 138 · better ×1.3 | 5,992 · better ×56.2 | 5,953 · better ×55.8 | 5,924 · better ×55.5 |
| tabs10 | 904 | 929 · same | 24,995 · better ×27.6 | 19,694 · better ×21.8 | 24,956 · better ×27.6 |

**Physical footprint at the end of the window (MB, all processes)**

| document | Ours | Ours, CPU tiles | Preview | Chrome | Firefox |
|---|---:|---:|---:|---:|---:|
| arm_arm | 425 | 429 · same | 740 · better ×1.7 | 1,221 · better ×2.9 | 1,574 · better ×3.7 |
| book3120 (noisy) | 146 | 147 · same | 205 · better ×1.4 | 494 · better ×3.4 | 1,611 · better ×11.1 |
| codex_gigas (noisy) | 1,045 | 845 · **worse ×1.2** | 175 · **worse ×6.0** | 1,787 · better ×1.7 | 2,063 · better ×2.0 |
| intel_sdm (noisy) | 226 | 198 · **worse ×1.1** | 413 · better ×1.8 | 651 · better ×2.9 | 1,498 · better ×6.6 |
| map_tisseo (noisy) | 229 | 226 · same | 437 · better ×1.9 | 350 · better ×1.5 | 1,540 · better ×6.7 |
| map_usgs (noisy) | 542 | 379 · **worse ×1.4** | 1,178 · better ×2.2 | 445 · **worse ×1.2** | 2,707 · better ×5.0 |
| map_usgs_sim3267 (noisy) | 1,814 | 1,783 · same | 249 · **worse ×7.3** | 438 · **worse ×4.1** | 1,305 · **worse ×1.4** |
| paper (noisy) | 128 | 154 · better ×1.2 | 146 · better ×1.1 | 393 · better ×3.1 | 1,327 · better ×10.4 |
| uscode_t42 | 166 | 177 · better ×1.1 | 425 · better ×2.6 | 629 · better ×3.8 | 1,509 · better ×9.1 |
| tabs10 | 589 | 535 · **worse ×1.1** | 1,698 · better ×2.9 | 3,272 · better ×5.6 | 4,936 · better ×8.4 |

**Peak physical footprint (MB, all processes)**

| document | Ours | Ours, CPU tiles | Preview | Chrome | Firefox |
|---|---:|---:|---:|---:|---:|
| arm_arm | 796 | 671 · **worse ×1.2** | 744 · **worse ×1.1** | 1,675 · better ×2.1 | 2,084 · better ×2.6 |
| book3120 (noisy) | 517 | 357 · **worse ×1.4** | 410 · **worse ×1.3** | 948 · better ×1.8 | 1,915 · better ×3.7 |
| codex_gigas (noisy) | 1,453 | 1,235 · **worse ×1.2** | 424 · **worse ×3.4** | 2,232 · better ×1.5 | 3,247 · better ×2.2 |
| intel_sdm (noisy) | 597 | 424 · **worse ×1.4** | 638 · better ×1.1 | 1,095 · better ×1.8 | 1,816 · better ×3.0 |
| map_tisseo (noisy) | 440 | 437 · same | 461 · same | 797 · better ×1.8 | 2,097 · better ×4.8 |
| map_usgs (noisy) | 913 | 589 · **worse ×1.6** | 3,011 · better ×3.3 | 904 · same | 4,113 · better ×4.5 |
| map_usgs_sim3267 (noisy) | 2,185 | 2,000 · **worse ×1.1** | 528 · **worse ×4.1** | 895 · **worse ×2.4** | 4,690 · better ×2.1 |
| paper (noisy) | 499 | 364 · **worse ×1.4** | 351 · **worse ×1.4** | 848 · better ×1.7 | 1,613 · better ×3.2 |
| uscode_t42 | 539 | 397 · **worse ×1.4** | 425 · **worse ×1.3** | 1,083 · better ×2.0 | 1,803 · better ×3.3 |
| tabs10 | 1,244 | 1,056 · **worse ×1.2** | 1,723 · better ×1.4 | 3,799 · better ×3.1 | 6,702 · better ×5.4 |

### Our app: CPU renderer against the GPU renderer

The app with `READER_GPU=0` (CPU tiles) and `=1` (GPU pages, the default).
The last column says whether the GPU path is better than the CPU path (lower is better).

| suite | case | metric | default | CPU tiles | GPU pages | GPU vs CPU |
|---|---|---|---:|---:|---:|---|
| gpu_ab | attention [main-44c1d03] (cached) | first_image_age_ms | – | 78.2 | 76.4 | same |
| gpu_ab | attention [main-44c1d03] (cached) | view_sharp_age_ms | – | – | 84.2 | – |
| gpu_ab | attention [main-44c1d03] (first-run) | first_image_age_ms | – | – | 541 | – |
| gpu_ab | attention [main-44c1d03] (first-run) | view_sharp_age_ms | – | – | 606 | – |
| gpu_ab | cad_dod_421-80-08_drawings [main-44c1d03] (cached) | first_image_age_ms | – | 76.1 | 74.6 | same |
| gpu_ab | cad_dod_421-80-08_drawings [main-44c1d03] (cached) | view_sharp_age_ms | – | 76.2 | 93.9 | **worse ×1.2** |
| gpu_ab | cad_dod_421-80-08_drawings [main-44c1d03] (first-run) | first_image_age_ms | – | – | 80.7 | – |
| gpu_ab | cad_dod_421-80-08_drawings [main-44c1d03] (first-run) | view_sharp_age_ms | – | – | 99.5 | – |
| gpu_ab | map_nps_yosemite [main-44c1d03] (cached) | first_image_age_ms | – | 120 | 76.2 | better ×1.6 |
| gpu_ab | map_nps_yosemite [main-44c1d03] (cached) | view_sharp_age_ms | – | – | 137 | – |
| gpu_ab | map_nps_yosemite [main-44c1d03] (first-run) | first_image_age_ms | – | – | 79.4 | – |
| gpu_ab | map_nps_yosemite [main-44c1d03] (first-run) | view_sharp_age_ms | – | – | 146 | – |
| gpu_ab | map_sf_north [main-44c1d03] (cached) | first_image_age_ms | – | 124 | 74.7 | better ×1.7 |
| gpu_ab | map_sf_north [main-44c1d03] (cached) | view_sharp_age_ms | – | – | 139 | – |
| gpu_ab | map_sf_north [main-44c1d03] (first-run) | first_image_age_ms | – | – | 78.7 | – |
| gpu_ab | map_sf_north [main-44c1d03] (first-run) | view_sharp_age_ms | – | – | 154 | – |
| gpu_ab | pdf_reference_1-7 [main-44c1d03] (cached) | first_image_age_ms | – | 73.2 | 72.8 | same |
| gpu_ab | pdf_reference_1-7 [main-44c1d03] (cached) | view_sharp_age_ms | – | – | 80.7 | – |
| gpu_ab | pdf_reference_1-7 [main-44c1d03] (first-run) | first_image_age_ms | – | – | 81.9 | – |
| gpu_ab | pdf_reference_1-7 [main-44c1d03] (first-run) | view_sharp_age_ms | – | – | 89.3 | – |

### Engine level: each engine in a fresh process, same file, page and scale

**Open + first page at 2x, fresh process (ms)**

| document | Ours | PDFium (Chrome) | CoreGraphics (Preview) | PDFKit (Preview) | pdf.js (Firefox) | MuPDF (ref.) |
|---|---:|---:|---:|---:|---:|---:|
| arm_arm | 15.8 | 179 · better ×11.3 | 25.9 · better ×1.6 | 39.2 · better ×2.5 | 136 · better ×8.6 | 78.5 · better ×5.0 |
| book3120 | 1.66 | 14.7 · better ×8.8 | 7.28 · better ×4.4 | 20.2 · better ×12.1 | 56.5 · better ×34.0 | 14.4 · better ×8.6 |
| broken_t42 | 14.7 | 70.9 · better ×4.8 | 72.1 · better ×4.9 | 88.9 · better ×6.0 | 277 · better ×18.8 | 64.7 · better ×4.4 |
| cad_hastings | 26.8 | 33.1 · better ×1.2 | 77.5 · better ×2.9 | 85.2 · better ×3.2 | 139 · better ×5.2 | 94.4 · better ×3.5 |
| cjk_whitepaper | 353 | 59.5 · **worse ×5.9** | 98.9 · **worse ×3.6** | 112 · **worse ×3.2** | 405 · better ×1.1 | 155 · **worse ×2.3** |
| codex_gigas | 39.5 | 93.7 · better ×2.4 | 74.2 · better ×1.9 | 82.4 · better ×2.1 | 262 · better ×6.6 | 59.8 · better ×1.5 |
| intel_sdm | 6.91 | 69.1 · better ×10.0 | 10.8 · better ×1.6 | 31.5 · better ×4.6 | 106 · better ×15.4 | 43.0 · better ×6.2 |
| map_tisseo | 217 | 261 · better ×1.2 | 882 · better ×4.1 | 892 · better ×4.1 | 2,354 · better ×10.9 | 504 · better ×2.3 |
| map_usgs | 77.7 | 933 · better ×12.0 | 1,772 · better ×22.8 | 1,792 · better ×23.0 | 4,018 · better ×51.7 | 3,283 · better ×42.2 |
| map_usgs_sim3267 | 296 | 710 · better ×2.4 | 859 · better ×2.9 | 904 · better ×3.1 | – | 1,219 · better ×4.1 |
| map_wuppertal | 203 | 906 · better ×4.5 | 1,610 · better ×7.9 | 1,627 · better ×8.0 | 1,191 · better ×5.9 | 2,126 · better ×10.5 |
| paper | 1.88 | 15.9 · better ×8.4 | 11.4 · better ×6.1 | 23.1 · better ×12.3 | 54.1 · better ×28.8 | 10.3 · better ×5.5 |
| uscode_t42 | 3.84 | 9.67 · better ×2.5 | 8.82 · better ×2.3 | 25.3 · better ×6.6 | 108 · better ×28.2 | 26.8 · better ×7.0 |

**First 512 px tile at 8x, the zoom (ms)**

| document | Ours | PDFium (Chrome) | CoreGraphics (Preview) | PDFKit (Preview) | MuPDF (ref.) |
|---|---:|---:|---:|---:|---:|
| arm_arm | 1.41 | 0.10 · **worse ×14.5** | 0.13 · **worse ×10.8** | 0.13 · **worse ×10.9** | 1.22 · **worse ×1.2** |
| book3120 | 0.78 | 0.09 · **worse ×8.9** | 0.07 · **worse ×10.5** | 0.08 · **worse ×9.6** | 0.81 · same |
| broken_t42 | 3.28 | 0.40 · **worse ×8.3** | 1.05 · **worse ×3.1** | 1.25 · **worse ×2.6** | 2.14 · **worse ×1.5** |
| cad_hastings | 13.0 | 0.09 · **worse ×144.4** | 1.00 · **worse ×13.0** | 1.01 · **worse ×12.9** | 5.81 · **worse ×2.2** |
| cjk_whitepaper | 61.2 | 2.64 · **worse ×23.2** | 6.04 · **worse ×10.1** | 6.07 · **worse ×10.1** | 15.3 · **worse ×4.0** |
| codex_gigas | 32.8 | 0.29 · **worse ×113.1** | 43.7 · better ×1.3 | 43.9 · better ×1.3 | 43.7 · better ×1.3 |
| intel_sdm | 2.67 | 0.40 · **worse ×6.7** | 0.74 · **worse ×3.6** | 0.65 · **worse ×4.1** | 3.16 · better ×1.2 |
| map_tisseo | 508 | 9.01 · **worse ×56.4** | 202 · **worse ×2.5** | 201 · **worse ×2.5** | 130 · **worse ×3.9** |
| map_usgs | 81.4 | 4.15 · **worse ×19.6** | 460 · better ×5.6 | 586 · better ×7.2 | 465 · better ×5.7 |
| map_usgs_sim3267 | 721 | 52.6 · **worse ×13.7** | 94.6 · **worse ×7.6** | 98.8 · **worse ×7.3** | 283 · **worse ×2.5** |
| map_wuppertal | 271 | 5.29 · **worse ×51.2** | 211 · **worse ×1.3** | 211 · **worse ×1.3** | 576 · better ×2.1 |
| paper | 5.65 | 0.56 · **worse ×10.1** | 0.67 · **worse ×8.5** | 0.67 · **worse ×8.5** | 4.55 · **worse ×1.2** |
| uscode_t42 | 3.40 | 0.46 · **worse ×7.5** | 1.10 · **worse ×3.1** | 1.28 · **worse ×2.7** | 2.21 · **worse ×1.5** |

**Peak footprint of that process (MB)**

| document | Ours | PDFium (Chrome) | CoreGraphics (Preview) | PDFKit (Preview) | pdf.js (Firefox) | MuPDF (ref.) |
|---|---:|---:|---:|---:|---:|---:|
| arm_arm | 177 | 88.4 · **worse ×2.0** | 74.9 · **worse ×2.4** | 78.0 · **worse ×2.3** | 418 · better ×2.4 | 68.2 · **worse ×2.6** |
| book3120 | 34.5 | 32.6 · **worse ×1.1** | 24.0 · **worse ×1.4** | 26.1 · **worse ×1.3** | 105 · better ×3.0 | 29.2 · **worse ×1.2** |
| broken_t42 | 56.1 | 29.9 · **worse ×1.9** | 23.6 · **worse ×2.4** | 27.0 · **worse ×2.1** | 271 · better ×4.8 | 36.6 · **worse ×1.5** |
| cad_hastings | 287 | 332 · better ×1.2 | 238 · **worse ×1.2** | 240 · **worse ×1.2** | 155 · **worse ×1.9** | 306 · better ×1.1 |
| cjk_whitepaper | 335 | 90.9 · **worse ×3.7** | 84.3 · **worse ×4.0** | 85.7 · **worse ×3.9** | 840 · better ×2.5 | 79.2 · **worse ×4.2** |
| codex_gigas | 99.6 | 86.0 · **worse ×1.2** | 60.2 · **worse ×1.7** | 61.8 · **worse ×1.6** | 1,200 · better ×12.0 | 59.9 · **worse ×1.7** |
| intel_sdm | 64.7 | 45.6 · **worse ×1.4** | 37.6 · **worse ×1.7** | 48.3 · **worse ×1.3** | 162 · better ×2.5 | 44.2 · **worse ×1.5** |
| map_tisseo | 257 | 297 · better ×1.2 | 238 · **worse ×1.1** | 266 · same | 977 · better ×3.8 | 308 · better ×1.2 |
| map_usgs | 315 | 267 · **worse ×1.2** | 269 · **worse ×1.2** | 349 · better ×1.1 | 1,804 · better ×5.7 | 597 · better ×1.9 |
| map_usgs_sim3267 | 1,172 | 615 · **worse ×1.9** | 368 · **worse ×3.2** | 382 · **worse ×3.1** | 345 · **worse ×3.4** | 628 · **worse ×1.9** |
| map_wuppertal | 513 | 882 · better ×1.7 | 604 · better ×1.2 | 802 · better ×1.6 | 1,334 · better ×2.6 | 778 · better ×1.5 |
| paper | 30.0 | 30.8 · same | 23.0 · **worse ×1.3** | 24.6 · **worse ×1.2** | 67.3 · better ×2.2 | 25.1 · **worse ×1.2** |
| uscode_t42 | 57.1 | 30.1 · **worse ×1.9** | 23.4 · **worse ×2.4** | 26.8 · **worse ×2.1** | 177 · better ×3.1 | 32.5 · **worse ×1.8** |

**Search the whole document (ms)**

| document | Ours | PDFKit (Preview) | pdf.js (Firefox) |
|---|---:|---:|---:|
| arm_arm | 767 | 36,425 · better ×47.5 | 27,037 · better ×35.3 |
| book3120 | 197 | 6,003 · better ×30.4 | 3,915 · better ×19.8 |
| broken_t42 | 1,042 | 104,675 · better ×100.5 | 23,516 · better ×22.6 |
| cjk_whitepaper | 57.8 | 1,841 · better ×31.8 | 4,134 · better ×71.5 |
| intel_sdm | 223 | 10,216 · better ×45.8 | 4,616 · better ×20.7 |
| paper | 7.83 | 51.2 · better ×6.5 | 111 · better ×14.2 |
| uscode_t42 | 1,044 | 104,826 · better ×100.4 | 23,736 · better ×22.7 |

**Same search again in the same process (ms)**

| document | Ours | PDFKit (Preview) |
|---|---:|---:|
| arm_arm | 0.23 | 138 · better ×597.4 |
| book3120 | 0.12 | 30.6 · better ×244.4 |
| broken_t42 | 0.22 | 252 · better ×1125.8 |
| cjk_whitepaper | 0.14 | 9.41 · better ×65.8 |
| intel_sdm | 0.05 | 58.4 · better ×1144.8 |
| paper | 0.03 | 0.28 · better ×8.4 |
| uscode_t42 | 0.23 | 253 · better ×1113.8 |

**Time to the first hit (ms)**

| document | Ours | PDFKit (Preview) | pdf.js (Firefox) |
|---|---:|---:|---:|
| arm_arm | 7.65 | 26.8 · better ×3.5 | 39.6 · better ×5.2 |
| book3120 | 8.47 | 38.4 · better ×4.5 | 54.3 · better ×6.4 |
| broken_t42 | 81.3 | 315 · better ×3.9 | 104 · better ×1.3 |
| cjk_whitepaper | 9.25 | 8.96 · same | 79.2 · better ×8.6 |
| intel_sdm | 18.6 | 377 · better ×20.2 | 191 · better ×10.2 |
| paper | 2.59 | 5.17 · better ×2.0 | 23.1 · better ×8.9 |
| uscode_t42 | 80.3 | 317 · better ×4.0 | 105 · better ×1.3 |

**Peak footprint while searching (MB)**

| document | Ours | PDFKit (Preview) | pdf.js (Firefox) |
|---|---:|---:|---:|
| arm_arm | 359 | 6,331 · better ×17.7 | 1,441 · better ×4.0 |
| book3120 | 50.6 | 1,173 · better ×23.2 | 298 · better ×5.9 |
| broken_t42 | 131 | 7,747 · better ×59.0 | 1,136 · better ×8.7 |
| cjk_whitepaper | 111 | 249 · better ×2.2 | 629 · better ×5.7 |
| intel_sdm | 122 | 2,204 · better ×18.1 | 493 · better ×4.0 |
| paper | 14.6 | 28.9 · better ×2.0 | 109 · better ×7.5 |
| uscode_t42 | 132 | 7,746 · better ×58.7 | 1,138 · better ×8.6 |

<!-- scoreboard:end -->
