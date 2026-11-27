# Agent rules

- **Core stays portable.** `crates/core` and `crates/ocr` must not depend on Rune, winit, wgpu or any UI crate. They must build for `aarch64-apple-darwin`, `aarch64-apple-ios` and `aarch64-linux-android` (check with `cargo check -p <crate> --target <triple>`). Platform code goes behind `cfg` and a backend trait.
- **The app is thin.** `apps/desktop` turns core output into Rune views and input into core calls. PDF logic does not live in the app.
- **Headless first.** Everything the app can do must be callable without a UI, through `reader-core`, and reachable from the CLI (`apps/cli`, no Rune dependency). CLI conventions (JSON schemas, page ranges, exit codes) are in `docs/cli.md`.
- **No AI features** in the product: no summarising, no chat, no model calls.
- **Speed is the product.** Measure open time, first-page time, render time and memory, and keep the numbers in `docs/perf.md` (`scripts/perf.sh`). No regression without saying so.
- **Rust only.** Native libraries are allowed only behind a backend trait, with the reason written down in `docs/decisions.md`.
- **Licences:** permissive only (MIT, Apache-2.0, BSD, Zlib). No GPL or AGPL dependencies.
- **Toolchain:** `rust-toolchain.toml` pins Rust to Rune's version; build with rustup's `cargo`, not Homebrew's.

## Naming

The product's working name is **Ossuary**, and it appears only in these places:

1. `apps/desktop/src/brand.rs`: `NAME` (window title, app name) and `BUNDLE_ID` (macOS bundle
   identifier and the folder id for config, state and caches); `brand::env_var` derives
   environment variable names (`OSSUARY_TRACE`) from `NAME`.
2. `apps/cli/Cargo.toml`: `[[bin]] name = "ossuary"`.
3. `README.md`: the title.
4. User-facing docs that show commands or variables (`docs/cli.md`, `docs/perf.md`, `README.md`).

Everything else stays generic and technical: crates are `reader-*`, modules and types say what
they are (`Document`, `PageRenderer`, `TextPage`), JSON schemas are `reader.<name>/<n>`,
error codes are plain words. Scripts read the name from `brand.rs` instead of spelling it.

**Rename checklist:** change `NAME` and `BUNDLE_ID` in `brand.rs`, the `[[bin]] name`, the
README title, and the command and variable names in `docs/cli.md`, `docs/perf.md` and `README.md`; then
`rg -i ossuary` should find nothing else.
