//! The app's log (docs/logging.md): started first thing in `main`, with the debug switch
//! Settings shows (saved in Rune's prefs) and the file Settings reveals.

use crate::brand;

/// The debug switch's key in Rune's prefs.
const DEBUG: &str = "debug_logs";

/// The log file's name in the app's log folder (Rune's `AppDirs::logs`).
pub const FILE: &str = "app.log";

pub fn init() {
    let pages = if crate::gpu::enabled() { "GPU" } else { "CPU" };
    reader_log::init(reader_log::Config {
        dir: rune::dirs::AppDirs::new(brand::BUNDLE_ID).map(|d| d.logs().to_path_buf()),
        file: FILE,
        header: format!(
            "{} {} ({}), pages drawn on the {pages}{}",
            brand::NAME,
            env!("CARGO_PKG_VERSION"),
            reader_log::COMMIT,
            if rune::is_headless() { ", headless" } else { "" }
        ),
        targets: vec!["reader"],
        env: brand::env_var("LOG"),
        stderr: Some("warn"),
        eager: true,
        // On until the owner says otherwise.
        debug: true,
        saved: Some(|| rune::prefs::Prefs::open(brand::BUNDLE_ID).get(DEBUG)),
    });
}

/// Settings' switch: on or off at once, and saved for the next launch.
pub fn set_debug(on: bool) {
    reader_log::set_debug(on);
    if let Err(e) = rune::prefs::Prefs::open(brand::BUNDLE_ID).set(DEBUG, &on) {
        tracing::warn!("can't save the debug logs switch: {e}");
    }
}
