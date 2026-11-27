# Agent rules

- **Core stays portable.** `crates/core` and `crates/ocr` must not depend on Rune, winit, wgpu or any UI crate. They must build for `aarch64-apple-darwin`, `aarch64-apple-ios` and `aarch64-linux-android` (check with `cargo check -p <crate> --target <triple>`). Platform code goes behind `cfg` and a backend trait.
- **The app is thin.** `apps/desktop` turns core output into Rune views and input into core calls. PDF logic does not live in the app.
- **Speed is the product.** Measure open time, first-page time, render time and memory, and keep the numbers in `docs/perf.md`. No regression without saying so.
- **Rust only.** Native libraries are allowed only behind a backend trait, with the reason written down in `docs/decisions.md`.
- **Licences:** permissive only (MIT, Apache-2.0, BSD, Zlib). No GPL or AGPL dependencies.
- Working name only: crates are prefixed `reader-` so the final product name can be swapped in later.
