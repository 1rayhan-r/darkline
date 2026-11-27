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

<!-- scoreboard:start -->
<!-- scoreboard:end -->
