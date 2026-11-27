//! Settings (⌘, on macOS, Ctrl+, elsewhere): a dialog over the window with the debug logs
//! switch and the log file, shown in the file manager (docs/logging.md). Rows as Deadbolt's
//! Settings: a label over a faint line, the control at the end.

use crate::app::App;
use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Kit, Switch};

#[derive(Default)]
pub struct Settings {
    pub open: bool,
}

pub fn open(s: &mut App, _tx: &mut Tx) {
    s.settings.open = true;
}

/// What showing a file is called here (as the tab's menu says it).
fn reveal_words() -> &'static str {
    match () {
        _ if cfg!(target_os = "macos") => "Show in Finder",
        _ if cfg!(target_os = "windows") => "Show in Explorer",
        _ => "Show in Folder",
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

pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.settings.open {
        return;
    }
    let switch = Switch::new(reader_log::debug())
        .label("Debug logs")
        .hide_label()
        .on_toggle(|_: &mut App| crate::logs::set_debug(!reader_log::debug()))
        .build(k)
        .key("debug-logs-switch");
    let file = reader_log::file();
    let show = Button::new(reveal_words())
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .disabled(file.is_none())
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
    let where_ = file.map_or_else(|| "Not written: there's no log folder".to_string(), shown);
    let body = col()
        .key("settings-body")
        .w_full()
        .px(16.0)
        .pb(16.0)
        .child(text("Troubleshooting").font(k.ty.small_medium).color(k.c.text_faint).pb(4.0))
        .child(setting(k, "debug-logs", "Debug logs", text("More detail in the log, to help find a problem").font(k.ty.small).color(k.c.text_faint).wrap().w_full(), switch))
        .child(setting(k, "logs", "Log file", text(where_).font(k.ty.small).color(k.c.text_faint).wrap_anywhere().selectable(true).w_full(), show));
    Dialog::new("settings", "Settings").width(460.0).fit().open(true).on_close(|s: &mut App| s.settings.open = false).child(body).build(k, layer);
}

/// A row: its label over what it does, the control at its end.
fn setting(k: &Kit, key: &str, label: &str, about: El, control: El) -> El {
    row()
        .key(format!("set-{key}"))
        .w_full()
        .min_h(52.0)
        .py(8.0)
        .gap(16.0)
        .center_y()
        .child(col().key("words").gap(2.0).grow(1.0).shrink().min_w(0.0).child(text(label.to_owned()).font(k.ty.ui_medium).color(k.c.text_strong)).child(about))
        .child(control)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Key, KeyEvent};

    fn press(rt: &mut rune::Runtime<App>, key: &str, t: f64) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key} shows"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(t);
    }

    #[test]
    fn command_comma_opens_settings_and_show_reveals_the_log() {
        let dir = std::env::temp_dir().join(format!("reader-settings-test-{}", std::process::id()));
        reader_log::init(reader_log::Config {
            dir: Some(dir.clone()),
            file: crate::logs::FILE,
            header: "settings test".into(),
            targets: vec!["reader"],
            env: "READER_LOG_TEST_UNSET".into(),
            stderr: None,
            eager: true,
            debug: true,
            saved: None,
        });
        let mut rt = rune::Runtime::new(crate::app::init(), crate::view, crate::WINDOW, rune::Env::new(true, 2.0));
        rt.frame(0.0);
        assert!(rt.find("show-logs").is_none());
        // ⌘, as `keys::on_key` (the window's hook) gets it.
        rt.update(|s, tx| {
            assert!(crate::keys::on_key(s, &KeyEvent { key: Key::Command(','), mods: Default::default() }, tx));
        });
        rt.frame(0.1);
        assert!(rt.find("debug-logs-switch").is_some());
        press(&mut rt, "show-logs", 0.2);
        let asked = rt.take_path_requests();
        assert!(asked.iter().any(|r| r.path == dir.join(crate::logs::FILE) && r.action == rune::PathAction::Reveal), "{asked:?}");
        rt.key(KeyEvent { key: Key::Escape, mods: Default::default() });
        rt.frame(0.3);
        rt.frame(1.0);
        assert!(rt.find("show-logs").is_none(), "Esc closes Settings");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_path_starts_at_home() {
        let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) else { return };
        let p = std::path::PathBuf::from(home).join("Logs").join("app.log");
        assert_eq!(shown(&p), format!("~{0}Logs{0}app.log", std::path::MAIN_SEPARATOR));
    }
}
