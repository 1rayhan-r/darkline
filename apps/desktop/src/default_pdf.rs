//! Windows: once, a small card offering to open PDFs with the app, which opens Default apps on it
//! (Windows lets only the person choose a default). Shown when the setup registered the app as a
//! PDF reader and it isn't the default yet; closing it, or using it, hides it for good.

use rune::El;
use rune_kit::Kit;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// Rune's prefs: the card was shown and answered (or closed).
const PREF: &str = "pdf-default-offered";

fn show() -> &'static AtomicBool {
    static SHOW: OnceLock<AtomicBool> = OnceLock::new();
    SHOW.get_or_init(|| AtomicBool::new(wanted()))
}

#[cfg(windows)]
fn wanted() -> bool {
    use crate::brand::{BUNDLE_ID, NAME};
    if rune::is_headless() || rune::prefs::Prefs::open(BUNDLE_ID).get::<bool>(PREF).unwrap_or(false) {
        return false;
    }
    let reg = windows_registry::CURRENT_USER;
    let registered = reg.open(r"Software\RegisteredApplications").and_then(|k| k.get_string(NAME)).is_ok();
    let default = reg
        .open(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.pdf\UserChoice")
        .and_then(|k| k.get_string("ProgId"))
        .is_ok_and(|p| p == format!("{BUNDLE_ID}.pdf"));
    registered && !default
}

#[cfg(not(windows))]
fn wanted() -> bool {
    false
}

fn dismiss() {
    show().store(false, Ordering::Relaxed);
    if let Err(e) = rune::prefs::Prefs::open(crate::brand::BUNDLE_ID).set(PREF, &true) {
        tracing::warn!("couldn't keep that the PDF card was answered: {e:?}");
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn open_default_apps() {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    let uri = HSTRING::from(format!("ms-settings:defaultapps?registeredAppUser={}", crate::brand::NAME));
    // SAFETY: opens a settings URI with the shell; the strings outlive the call.
    unsafe { ShellExecuteW(None, w!("open"), &uri, None, None, SW_SHOWNORMAL) };
}

#[cfg(not(windows))]
fn open_default_apps() {}

/// The card, as a pill that takes input (as the repaired-file notice): the words, the action, close.
pub fn card(k: &Kit) -> Option<El> {
    use reader_i18n::t;
    use rune::{row, text};
    use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};
    use rune_theme_opencode::icons as ic;
    if !show().load(Ordering::Relaxed) {
        return None;
    }
    let c = &k.c;
    let p = row()
        .key("pdf-default")
        .h(28.0)
        .pl(12.0)
        .pr(4.0)
        .gap(6.0)
        .radius(14.0)
        .center()
        .fill(c.bg_base)
        .child(text(t::pdf_default_note()).font(k.ty.small_medium).color(c.text_muted))
        .child(
            Button::new(t::pdf_default_button(crate::brand::NAME))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Small)
                .on_press(|_: &mut crate::app::App| {
                    open_default_apps();
                    dismiss();
                })
                .build(k)
                .key("pdf-default-open"),
        )
        .child(IconButton::new(&ic::XMARK_SMALL).variant(IconButtonVariant::GhostMuted).help(t::close()).on_press(|_: &mut crate::app::App| dismiss()).build(k).key("pdf-default-close"));
    Some(row().justify_center().child(k.elevate(p, &k.elevation.floating)))
}
