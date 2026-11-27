# Logging

The app and the CLI write a log that someone can hand over when something goes wrong: errors
with everything they say, panics on any thread with their backtraces, and what the run was
(version, commit, OS, GPU). Logging never costs the reader anything: nothing logs per frame, tile,
glyph, scroll step or zoom step, and a log call never waits on the disk.

## What the references do

Hex (`anomalyco/hex` at `f627b3a`), Deadbolt (`9e76cf2`) and OpenCode (Rune) (`f45cd04c`):

| | Hex | Deadbolt | OpenCode (Rune) |
|---|---|---|---|
| Crates | `tracing`, `tracing-subscriber` (`fmt`, `EnvFilter`) | `tracing`, `tracing-subscriber` (`fmt`, `EnvFilter`) | none: `eprintln!` and files of its own (`motion.jsonl`, `last-exit.bin`, `last-fault.txt`) |
| Where | `<data>/hex/logs/process.log`; on Windows `%LOCALAPPDATA%\hex\logs` | the daemon's stderr, sent to `$XDG_STATE_HOME/deadbolt/daemon.log` | Rune's `AppDirs::logs`: `~/Library/Logs/<id>`, `%LOCALAPPDATA%\<id>\Logs`, `$XDG_STATE_HOME/<id>/logs` |
| Size | trimmed in place past 10 MB down to 5 MB, hourly, on a thread | unbounded | unbounded; Export Logs takes a file's last 50 MB |
| Levels | `RUST_LOG`, else `hex=info`; its MCP CLI `HEX_MCP_LOG`, else `warn` | `RUST_LOG`, else `warn` (the daemon `warn,deadbolt=info`) | none |
| Debug switch | none (the environment) | none (the environment) | none for logs (Settings › Experimental has a Developer section, not a log level) |
| Panics | hook: `error!` with the thread's name and `Backtrace::force_capture`, then the previous hook | Rust's default (into the daemon log through stderr) | hook records the reason in `last-exit.bin` and chains; on Windows the faulting frames go to `last-fault.txt`; the next launch offers Export logs |
| Kept out | personal text (dictations, meeting titles, scripts' output; older logs were cleared once); folder 0700, files 0600 | secrets, never logged; its runtime folder checked 0700 | page URLs (origins only) |
| Off hot paths | a blocking writer (stderr and a `Mutex<File>`), kept off hot paths by convention | stderr, the same | the memory and page logs write on their own threads |
| Settings | no log controls (Reveal exists, for the meeting folder) | none | Export Logs… in the app menu and the crash notice: a zip in Downloads, then revealed |
| Bundle | none | none | `opencode-debug-<stamp>.zip`: `manifest.json` (version, OS, paths) and the last day's logs |

Two of three use `tracing` with `tracing-subscriber`'s `EnvFilter` and an environment variable over
the defaults, write to stderr as well as a file, and chain a panic hook. Rune's log folder is
OpenCode's, and it matches the other two where they agree (XDG state on Linux, `LOCALAPPDATA` on
Windows). Only Hex caps its size; the cap is its 10 MB. None has a debug switch, Copy log path or a
dev mode for logs (Hex's developer builds are a build setting, OpenCode's Developer section holds
Rewind), so there's the switch the owner asked for and nothing more.

## What we do

`crates/log` (`reader-log`) is shared by the app (`apps/desktop/src/logs.rs`) and the CLI:

- **Where:** Rune's `AppDirs::logs` for `brand::BUNDLE_ID` (`RUNE_DIRS_ROOT` moves it, as it
  moves every other folder). The app writes `app.log`, the CLI `cli.log`:

  | | Folder |
  |---|---|
  | macOS | `~/Library/Logs/dev.kommander.derringer/` |
  | Linux | `$XDG_STATE_HOME/dev.kommander.derringer/logs/` (`~/.local/state/…`) |
  | Windows | `%LOCALAPPDATA%\dev.kommander.derringer\Logs\` |

  The folder is 0700 and the files 0600 (they name the documents read). The CLI has no Rune, so
  `reader_log::logs_dir` resolves the same folder (`the_log_folder_is_runes`).
- **Size:** past 10 MB a file moves to `app.1.log` (replacing the one there) and a new one starts,
  so each program keeps at most 20 MB.
- **Each run** starts with a line saying what it is: `Derringer 0.1.0 (8ba35090e9), pages drawn on
  the GPU; macOS 26.7.1 (aarch64, 18 threads); pid 73748`. The commit comes from
  `crates/log/build.rs` (`READER_COMMIT` overrides it for a build without git). The GPU's adapter
  follows once the GPU renderer is up (`pages drawn on the GPU: Apple M5 Max`).
- **Levels:** our crates (`reader*`) log `debug` with the switch on and `info` with it off;
  everything else, Rune and wgpu included (their `log` records come through `tracing-log`), only
  warnings and errors. `READER_LOG` replaces the filters (`READER_LOG=reader_core=trace,info`), as
  `RUST_LOG` does in Hex and Deadbolt; while it's set the switch changes nothing. `READER_TRACE`
  stays what it was: the timing trace on stderr that `scripts/launch.sh` and the benchmarks read.
- **Stderr:** the app prints warnings and errors there as well (a terminal launch shows them). The
  CLI prints logs on stderr only when `READER_LOG` asks: its stderr belongs to its own error
  reports (`docs/cli.md`: one JSON object with `--json`).
- **Errors** are logged where they're met, with what failed and every cause (`reader_log::chain`
  for a `std::error::Error`; a core error is already one message with its code). Failures that
  shouldn't happen (a save, a redaction) use `reader_log::error!`, which adds the stack it was
  called from. Printing a stack takes about 9 ms the first time (the symbol tables load), about
  50 µs after.
- **Panics**, on any thread: the thread's name, where, the message and the full backtrace go to
  the log, which is flushed, then Rust's own report runs. A render that stops at its drawing budget
  unwinds with `resume_unwind` (`docs/decisions.md`, "Limits"), which runs no hook, so it's never
  logged as a panic.
- **What's logged:** documents that don't open, session files that don't read or save, saves and
  redactions that fail, OCR failures, the GPU renderer failing, documents falling back to CPU tiles
  (the GPU watchdog included), a lost device, a CLI command's failure with its command line; at
  debug, every document opened (path, pages, ms) and the tabs restored.
- **What's kept out:** the documents' text. No search query, copied text or text left under a
  redaction is logged, and the CLI's command lines leave out every password. File paths stay in:
  they're what makes a report useful.

### Off the hot paths

- A line is formatted where it's logged and handed to the `log` thread over a bounded queue (8192
  lines); that thread does all the file work. A full queue drops lines (and says how many) instead
  of making a caller wait.
- `EnvFilter` without span or field filters decides once per call site, so a disabled `debug!` costs
  a relaxed atomic load. The switch reloads the filter and rebuilds those decisions once.
- `log` records are capped at warn through `log::max_level`, so wgpu's and Rune's debug calls stay a
  level check.
- Starting costs the main thread the filter and a thread spawn: opening the file, reading the OS
  version and loading the saved switch happen on the `log` thread. The CLI starts that thread only
  at its first line: a run that goes well opens and writes nothing.

## The switch, and getting the logs

Settings (⌘, from the app menu or the keys on macOS; Ctrl+, on Linux and Windows) is a rune-kit
`Dialog` (`apps/desktop/src/settings.rs`), rows as Deadbolt's Settings:

- **Debug logs**, a `Switch`: on by default for now, saved in Rune's prefs (`debug_logs` in
  `prefs.json`), taking effect at once.
- **Log file:** where it is (`~/Library/Logs/dev.kommander.derringer/app.log`, selectable), and Show
  in Finder (Show in Explorer, Show in Folder), which selects the file in the file manager through
  `Tx::reveal_path` (on Linux FileManager1, then the portal's `OpenDirectory`, then `xdg-open`).

To send logs: Settings › Show in Finder, then attach `app.log` (and `app.1.log` if it's there).
From a terminal: `open ~/Library/Logs/dev.kommander.derringer`.

**Mobile, later:** there's no file manager to reveal into, so Settings would share the files
instead (the share sheet, or a download). What that needs is there: `reader_log::file()` is the
current file, `app.1.log` sits beside it, and `reader_log::flush()` writes out what's queued. A
bundle like OpenCode's Export Logs (the files and a manifest, zipped) would sit on the same calls.

## What it costs

Measured on the M5 (macOS 26.7.1, release builds, `main` at `8ba3509` against this branch on it),
12 interleaved rounds each under `bench/run.py`'s lock, launcher and frame stats (medians, p95 in
brackets):

| | `main` | logging |
|---|---|---|
| `logs::init` on the main thread (`main.entered` → `logs.started`) | | 0.1 ms (0.2) |
| Process start to Rune's init | 34.6 ms (38.0) | 34.1 ms (36.6) |
| Launch to first page on screen (`attention.pdf`) | 108.8 ms (118.6) | 107.3 ms (112.0) |
| Scroll, present to present (3120-page book, 2 s fling, 60 Hz) | 16.67 ms (16.67) | 16.67 ms (16.67) |
| Scroll, frame CPU | 0.87 ms (1.80) | 0.93 ms (1.89) |
| Dropped frames per fling | 0 (1) | 0 (1) |

The frame CPU difference is inside the run-to-run spread: nothing logs while scrolling (the log of a
scroll run holds three lines: the header, the open, the GPU adapter). A second set of rounds ran
while the machine was busy (Rune's init 121 ms instead of 35 for `main`) and isn't counted.

Printing a stack (`reader_log::error!`, a panic) takes about 9 ms the first time a process does it
(the symbol tables load) and about 50 µs after; it happens only where something failed.

## Not done

- **File and line numbers in backtraces.** Shipped builds have no debug info, so a backtrace names
  functions but not lines. Hex builds releases with `debug = "line-tables-only"`; on Linux that
  puts line tables in the binary, on macOS they'd also need a dSYM. It's a size question for the
  release profiles.
- **Backtraces of core errors.** A core `Error` is a kind and a message; capturing a stack where one
  is made would walk the stack on every cancelled render, so it isn't done.
- **Crashes that aren't panics** (a signal, an abort) aren't logged. OpenCode's last-exit record is
  the model if that's wanted.
