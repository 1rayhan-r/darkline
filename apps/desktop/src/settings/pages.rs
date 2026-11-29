//! Settings' pages besides Keyboard shortcuts: General (language, the default PDF reader), Text
//! recognition (Windows: its models), Troubleshooting (debug logs, the log file) and About.

use super::{Page, section, setting};
use crate::app::App;
use reader_i18n::t;
use rune::{El, Tx, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Switch};
use rune_theme_opencode::icons as ic;

pub(super) const GENERAL: Page = Page { id: "general", title: t::general, icon: &ic::SLIDERS, shown: |_| true, view: general };
pub(super) const TEXT_RECOGNITION: Page = Page { id: "text-recognition", title: t::ocr_models, icon: &ic::OUTLINE_TEXT, shown: |_| cfg!(windows), view: text_recognition };
pub(super) const TROUBLESHOOTING: Page = Page { id: "troubleshooting", title: t::troubleshooting, icon: &ic::HELP, shown: |_| true, view: troubleshooting };
pub(super) const ABOUT: Page = Page { id: "about", title: t::about_back, icon: &ic::INFO, shown: |_| true, view: about };

/// What showing a file is called here (as the tab's menu says it).
pub(crate) fn reveal_words() -> &'static str {
    match () {
        _ if cfg!(target_os = "macos") => t::reveal_finder(),
        _ if cfg!(target_os = "windows") => t::reveal_explorer(),
        _ => t::reveal_folder(),
    }
}

/// The log file as the person knows it: `~/Library/Logs/…/app.log`.
fn shown(path: &std::path::Path) -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(std::path::PathBuf::from);
    match home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

/// The default PDF reader: whether it's this app, else the button that makes it so (and what
/// came of it). Not shown where this copy can't be chosen.
fn default_app(k: &Kit) -> Option<El> {
    use crate::default_app::{Note, Status, state};
    let (status, busy, note) = state();
    let about = |words: String, color| text(words).font(k.ty.small).color(color).wrap().w_full();
    let (about, button) = match (status?, note) {
        (Status::Unavailable, _) => return None,
        (Status::Default, _) => (about(t::default_app_is(crate::brand::NAME), k.c.text_muted), false),
        (Status::Other, Some(Note::Failed(why))) => (about(t::default_app_failed(crate::brand::NAME, why), k.c.danger.fg), true),
        (Status::Other, Some(Note::Choose)) => (about(t::default_app_choose(crate::brand::NAME), k.c.text_muted), true),
        // Windows: why the button opens its settings rather than setting it.
        (Status::Other, None) => (about(if cfg!(windows) { t::default_app_other_windows() } else { t::default_app_other() }.to_string(), k.c.text_muted), true),
    };
    // A running action keeps its button, with a spinner.
    let control = button.then(|| {
        let b = Button::new(t::default_app_set()).control_size(ControlSize::Regular);
        let b = if busy { b.variant(ButtonVariant::Loading) } else { b.variant(ButtonVariant::Neutral).on_press(crate::default_app::set) };
        b.build(k).key("default-app-set")
    });
    Some(super::setting_with(k, "default-app", t::default_app(), Some(about), control))
}

/// Windows: text recognition's models, fetched when a scan first needs them, or here.
#[cfg(windows)]
fn ocr_models(k: &Kit) -> Option<El> {
    use crate::ocr_models::{Status, start, status};
    let button = |label: String| Button::new(label).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|_: &mut App| start()).build(k).key("ocr-models-get");
    let (about, control) = match status() {
        Status::Ready => (t::ocr_models_about().to_string(), text(t::ocr_models_ready()).font(k.ty.ui).color(k.c.text_muted)),
        Status::Missing => (t::ocr_models_about().to_string(), button(t::ocr_models_download().to_string())),
        // A running action keeps its button, with a spinner and how far it is.
        Status::Downloading(n) => (t::ocr_models_about().to_string(), Button::new(t::ocr_models_percent(Status::percent(n))).variant(ButtonVariant::Loading).control_size(ControlSize::Regular).build(k).key("ocr-models-get")),
        Status::Failed(why) => (t::ocr_models_row_failed(why), button(t::ocr_models_try_again().to_string())),
    };
    let color = if matches!(status(), Status::Failed(_)) { k.c.danger.fg } else { k.c.text_muted };
    Some(super::setting_with(k, "ocr-models", t::ocr_models_row_title(), Some(text(about).font(k.ty.small).color(color).wrap().w_full()), Some(control)))
}

#[cfg(not(windows))]
fn ocr_models(_: &Kit) -> Option<El> {
    None
}

fn general(_: &App, k: &Kit) -> El {
    let language = Button::new(crate::i18n::choice_name())
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .on_press_tx(|_: &mut App, tx: &mut Tx| crate::i18n::menu(tx))
        .build(k)
        .key("language");
    let mut rows = vec![setting(k, "language", t::language(), Some(t::language_about()), Some(language))];
    rows.extend(default_app(k));
    section(k, "general", None, rows)
}

fn troubleshooting(_: &App, k: &Kit) -> El {
    let switch = Switch::new(reader_log::debug())
        .label(t::debug_logs())
        .hide_label()
        .on_toggle(|_: &mut App| crate::logs::set_debug(!reader_log::debug()))
        .build(k)
        .key("debug-logs-switch");
    let file = reader_log::file();
    let show = Button::new(reveal_words())
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .on_press_tx(|_: &mut App, tx: &mut Tx| {
            if let Some(f) = reader_log::file() {
                tracing::debug!("showing {} in the file manager", f.display());
                if let Err(e) = tx.reveal_path(f) {
                    tracing::warn!("can't show {}: {e:?}", f.display());
                }
            }
        })
        .build(k)
        .key("show-logs");
    let where_ = file.map_or_else(|| t::log_not_written().to_string(), shown);
    // Show in folder once there's a file to show (DESIGN.md: no greyed-out buttons).
    let log = super::setting_with(k, "logs", t::log_file(), Some(text(where_).font(k.ty.small).color(k.c.text_muted).wrap_anywhere().selectable(true).w_full()), file.is_some().then_some(show));
    section(k, "troubleshooting", None, vec![setting(k, "debug-logs", t::debug_logs(), Some(t::debug_logs_about()), Some(switch)), log])
}

fn text_recognition(_: &App, k: &Kit) -> El {
    section(k, "text-recognition", None, ocr_models(k).into_iter().collect())
}

/// The version and the commit it was built from (Copy version puts both on the clipboard, for a
/// bug report), and the About card's links: the website, the source, the licence and the crates.
fn about(s: &App, k: &Kit) -> El {
    let copy = crate::about::copy_button(s, k);
    let version = super::setting_with(k, "version", &crate::about::version_title(), Some(crate::about::build_line(k)), Some(copy));
    let links = super::setting_with(k, "links", crate::brand::NAME, Some(text(t::about_tagline()).font(k.ty.small).color(k.c.text_muted).wrap().w_full()), None);
    section(k, "about", None, vec![version, links, crate::about::links(k).key("about-links").py(12.0)])
}