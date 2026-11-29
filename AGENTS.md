# Agent rules

- **Core stays portable.** `crates/core`, `crates/ocr` and `crates/export` must not depend on Rune, winit, wgpu or any UI crate. They must build for `aarch64-apple-darwin`, `aarch64-apple-ios` and `aarch64-linux-android` (check with `cargo check -p <crate> --target <triple>`). Platform code goes behind `cfg` and a backend trait.
- **UI work follows `DESIGN.md`.**
- **The app is thin.** `apps/desktop` turns core output into Rune views and input into core calls. PDF logic does not live in the app.
- **No spec files or technical documentation in the repo; the code is the spec.** Plans go in `docs/plans.md`. Explain non-obvious code with comments at the code. Document only what the code can't say (the why, a non-obvious constraint, a measured trade-off), as a comment where it's implemented, with the key number where it matters; never a separate decisions file.
- **Headless first.** Everything the app can do must be callable without a UI, through `reader-core`, and reachable from the CLI (`apps/cli`, no Rune dependency). CLI conventions (JSON schemas `reader.<name>/<n>`, page ranges, exit codes) live in `apps/cli`.
- **No AI features** in the product: no summarising, no chat, no model calls.
- **Speed is the product.** Measure open time, first-page time, render time and memory and put the numbers in the commit message. No regression without saying so.
- **Rust only.** Native libraries are allowed only behind a backend trait, with the reason in a comment where it's used.
- **Deferred on purpose:** when something is deliberately left for later, add a line to `docs/plans.md` (what, why, the date, what would bring it back); remove it when it's done.
- **Toolchain:** `rust-toolchain.toml` pins Rust to Rune's version; build with rustup's `cargo`, not Homebrew's. On the M5 a non-interactive shell finds Homebrew's `cargo` (1.95, which ignores `rust-toolchain.toml`) first: run `export PATH=$HOME/.cargo/bin:$PATH` or call `~/.cargo/bin/cargo`, and check `cargo --version` says 1.99. The workspace's `rust-version` (1.99.1) makes an older cargo stop with an error rather than build and lint with its own version.

## Tests

- Tests exist only for (1) a proven security finding: the failing test first, then the fix, and the test stays as its guard; (2) the critical paths, end to end through the CLI or ops: open, render, text and search, save and incremental save, repair, encrypted save, redaction, form filling, the OCR text layer, print layout, the MCP surface, recovery, scanning against the fake; (3) a real bug that shipped or was found, when a cheap end-to-end test catches it.
- Nothing else: no unit tests of internals, mocks, golden or snapshot files, timing, motion or stress tests, or a test for every case. Verify everything else by building and running the app.
- Every test is cheap: milliseconds, no sleeps or timing races, no network, no big fixtures; the whole `cargo test` takes seconds. Anything system-dependent is opt-in by an env var and never runs by default.
- Don't spend time writing, fixing or running tests beyond that.

## Benchmarks

- No benchmarks, perf harnesses, A/B scripts, measurement results or evaluation tools in this repo, and no mention of where they live.

## Before pushing

`scripts/guardrails.sh`, then `cargo clippy --workspace --all-targets --release -- -D warnings`, `cargo test --workspace --release`, and `cargo check --release -p reader-core -p reader-ops -p reader-ocr -p reader-export -p derringer-ffi --target aarch64-apple-ios` (and `--target aarch64-linux-android`), on the M5 and on Linux. That is the whole merge gate.

## Naming

The product's name is **Derringer**, and it appears only in these places:

1. `apps/desktop/src/brand.rs`: `NAME` (window title, app menu, bundle and package names) and
   `BUNDLE_ID` (macOS bundle identifier, Linux app id, and the folder id for config, state and
   caches).
2. `apps/cli/Cargo.toml`: `[[bin]] name = "derringer"`; `crates/ffi/Cargo.toml`: the package
   `derringer-ffi` and its library `derringer` (`libderringer.so`, `libderringer.a`, the iOS
   framework); its C symbols stay generic (`reader_*`).
3. `README.md`: the title, and the command in its examples.

Everything else stays generic and technical: crates are `reader-*`, modules and types say what
they are (`Document`, `PageRenderer`, `TextPage`), JSON schemas are `reader.<name>/<n>`,
error codes are plain words, and environment variables use the fixed prefix `READER_`
(`brand::ENV_PREFIX`: `READER_TRACE`, `READER_GPU`). Scripts read the name from `brand.rs`
instead of spelling it.

**Rename checklist:** change `NAME` and `BUNDLE_ID` in `brand.rs`, the `[[bin]] name`, the FFI
crate's package and library names, and the README; then `rg -i <old name>` should find nothing else.