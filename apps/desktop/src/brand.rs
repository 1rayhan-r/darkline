//! The product's name and identifiers: the one place they are spelled. Everything else
//! (window title, state folders, bundle scripts) derives from these. See AGENTS.md before
//! renaming.

/// Display name: window title, app menu, bundle name.
pub const NAME: &str = "Ossuary";

/// Reverse-DNS identifier: the macOS bundle identifier, the Linux app id (Wayland `app_id`,
/// X11 `WM_CLASS`, the .desktop file and icon names), and the folder id for config, state and
/// caches (`rune::dirs::AppDirs`).
pub const BUNDLE_ID: &str = "dev.kommander.ossuary";

/// Prefix for environment variables the app reads (`<PREFIX>_TRACE`), derived from the name.
pub fn env_var(suffix: &str) -> String {
    format!("{}_{suffix}", NAME.to_ascii_uppercase())
}
