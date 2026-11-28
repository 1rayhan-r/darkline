//! Settings (⌘, on macOS, Ctrl+, elsewhere): a dialog over the window with the keyboard
//! shortcuts (`shortcuts.rs`), the debug logs switch and the log file, shown in the file manager
//! (docs/logging.md). Rows as Deadbolt's Settings: a label over a faint line, the control at the
//! end.

use crate::app::App;
use crate::shortcuts::{self, Taken};
use reader_i18n::t;
use rune::{El, Key, KeyEvent, ScrollSpec, Shortcut, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, IconButton, IconButtonVariant, Keybind, Kit, Switch, TextInput};

#[derive(Default)]
pub struct Settings {
    pub open: bool,
    /// The shortcuts' search field.
    search: TextEdit,
    /// The command whose new chord is being typed.
    recording: Option<&'static str>,
    /// Under that command: why a chord was refused, or whose it is (to swap).
    notice: Option<Notice>,
}

struct Notice {
    id: &'static str,
    text: String,
    /// The other command holding the chord, and the chord.
    swap: Option<(&'static str, Shortcut)>,
}

pub fn open(s: &mut App, _tx: &mut Tx) {
    s.settings.open = true;
}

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

pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.settings.open {
        return;
    }
    let switch = Switch::new(reader_log::debug())
        .label(t::debug_logs())
        .hide_label()
        .on_toggle(|_: &mut App| crate::logs::set_debug(!reader_log::debug()))
        .build(k)
        .key("debug-logs-switch");
    let language = Button::new(crate::i18n::choice_name())
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .on_press_tx(|_: &mut App, tx: &mut Tx| crate::i18n::menu(tx))
        .build(k)
        .key("language");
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
    let where_ = file.map_or_else(|| t::log_not_written().to_string(), shown);
    let body = col()
        .key("settings-body")
        .w_full()
        .px(16.0)
        .pb(16.0)
        .child(text(t::general()).font(k.ty.small_medium).color(k.c.text_faint).pb(4.0))
        .child(setting(k, "language", t::language(), text(t::language_about()).font(k.ty.small).color(k.c.text_faint).wrap().w_full(), language))
        .child(shortcuts_section(s, k))
        .child(text(t::troubleshooting()).font(k.ty.small_medium).color(k.c.text_faint).pb(4.0))
        .child(setting(k, "debug-logs", t::debug_logs(), text(t::debug_logs_about()).font(k.ty.small).color(k.c.text_faint).wrap().w_full(), switch))
        .child(setting(k, "logs", t::log_file(), text(where_).font(k.ty.small).color(k.c.text_faint).wrap_anywhere().selectable(true).w_full(), show));
    Dialog::new("settings", t::settings()).close_label(t::close()).width(520.0).fit().open(true).on_close(|s: &mut App| {
        // Esc while a chord is being typed cancels it; the next one closes Settings.
        if s.settings.recording.take().is_none() {
            s.settings.open = false;
            s.settings.notice = None;
        }
    }).child(body).build(k, layer);
}

/// The commands that take a shortcut here. On macOS the pop-up's own items (Undo, Redo, Copy,
/// Select All, Quit) are AppKit's standard Edit and app menu items, with their chords there, so
/// they show but don't change.
fn locked(e: &crate::menu::Entry) -> bool {
    cfg!(target_os = "macos") && e.is_popup_only()
}

/// Keyboard Shortcuts: every command, by menu, with its chord; click one and type a new chord.
fn shortcuts_section(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let q = s.settings.search.text.trim().to_lowercase();
    let mut list = col().key("shortcuts-list").w_full().gap(0.0);
    let mut last_menu = "";
    let mut shown = 0;
    for e in crate::menu::entries().iter().filter(|e| e.is_command()) {
        let keys = shortcuts::label(e.id());
        if !q.is_empty() && !e.name().to_lowercase().contains(&q) && !crate::menu::menu_name(e.menu()).to_lowercase().contains(&q) && !keys.to_lowercase().contains(&q) {
            continue;
        }
        if e.menu() != last_menu {
            last_menu = e.menu();
            list = list.child(text(crate::menu::menu_name(last_menu)).font(k.ty.small_medium).color(c.text_faint).pt(if shown == 0 { 4.0 } else { 12.0 }).pb(2.0));
        }
        shown += 1;
        list = list.child(shortcut_row(s, k, e));
    }
    if shown == 0 {
        list = list.child(text(t::shortcuts_no_match()).font(k.ty.small).color(c.text_faint).py(12.0));
    }
    let search = TextInput::new(&s.settings.search)
        .placeholder(t::shortcuts_search())
        .label(t::shortcuts_search())
        .leading_icon(k.glyph.search)
        .clear_button()
        .width(None)
        .on_edit(|s: &mut App| &mut s.settings.search)
        .build(k)
        .key("shortcuts-search");
    let reset_all = Button::new(t::shortcuts_reset_all())
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .disabled(!shortcuts::any_changed())
        .on_press(|s: &mut App| {
            shortcuts::reset_all();
            s.settings.notice = None;
            s.settings.recording = None;
        })
        .build(k)
        .key("shortcuts-reset-all")
        .preserve_focus_on_press(true);
    col()
        .key("set-shortcuts")
        .w_full()
        .pb(12.0)
        .gap(8.0)
        .on_key_preview(capture)
        .child(row().w_full().gap(8.0).center_y().child(text(t::shortcuts_title()).font(k.ty.small_medium).color(c.text_faint).grow(1.0)).child(reset_all))
        .child(search)
        .child(col().key("shortcuts-scroll").w_full().h(300.0).radius(8.0).border(1.0, c.border_muted).px(10.0).pb(8.0).scroll(ScrollSpec::default()).child(list))
}

/// A command, its chord (a button: click, then type the new one), and Reset when it's changed.
fn shortcut_row(s: &App, k: &Kit, e: &'static crate::menu::Entry) -> El {
    let c = &k.c;
    let id = e.id();
    let recording = s.settings.recording == Some(id);
    let noticed = s.settings.notice.as_ref().is_some_and(|n| n.id == id);
    let current = shortcuts::of(id);
    let shown: El = if recording {
        text(t::shortcuts_type()).font(k.ty.small_medium).color(c.text_accent)
    } else {
        match &current {
            // A chord reads left to right in every language, as Windows writes it in Arabic.
            Some(sc) => Keybind::new(&shortcuts::keycaps(sc)).build(k).dir(rune::Direction::Ltr),
            None => text(t::shortcuts_none()).font(k.ty.small).color(c.text_faint),
        }
    };
    let mut chord = row()
        .key(format!("sc-{id}"))
        .min_w(96.0)
        .h(28.0)
        .px(8.0)
        .radius(k.radius.md)
        .center()
        .border(1.0, if recording { c.border_focus } else { c.border_muted })
        .child(shown)
        .role("button")
        .label(t::shortcuts_row_label(e.name(), current.as_ref().map(shortcuts::caps).unwrap_or_else(|| t::shortcuts_none().into())));
    if locked(e) {
        chord = chord.opacity(0.6).help(if cfg!(target_os = "macos") { t::shortcuts_set_by_macos() } else { "" });
    } else {
        chord = chord
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .hover_fill(c.hover)
            // No tooltip while it records or has a notice: the pointer is usually still on it, and
            // the tooltip would cover the hint, or Swap and Cancel.
            .help(if recording || noticed { "" } else { t::shortcuts_click_to_change() })
            .on_press_tx(move |s: &mut App, tx: &mut Tx| {
                s.settings.recording = if s.settings.recording == Some(id) { None } else { Some(id) };
                s.settings.notice = None;
                tx.focus(format!("sc-{id}"), true);
            });
    }
    let reset: El = if shortcuts::is_changed(id) {
        IconButton::new(&rune_theme_opencode::icons::RESET)
            .variant(IconButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .help(t::shortcuts_reset_one())
            .on_press(move |s: &mut App| {
                shortcuts::set(id, default_of(id).as_ref());
                s.settings.notice = None;
            })
            .build(k)
            .key(format!("sc-reset-{id}"))
            .preserve_focus_on_press(true)
    } else {
        el().size(24.0, 24.0)
    };
    let line = row().key(format!("scrow-{id}")).w_full().h(36.0).gap(8.0).center_y().child(text(e.name().to_string()).font(k.ty.ui).color(c.text_base).grow(1.0).shrink().min_w(0.0).truncate()).child(chord).child(reset);
    // Always a column, so the chord keeps its place in the tree (and its focus) as a notice comes.
    match s.settings.notice.as_ref().filter(|n| n.id == id) {
        // While typing a chord, how to get out, under the row (a tooltip would cover the next).
        None if recording => col()
            .w_full()
            .child(line)
            .child(text(t::shortcuts_hint(crate::i18n::keycap("Esc"), if cfg!(target_os = "macos") { "⌫" } else { crate::i18n::keycap("Backspace") })).font(k.ty.small).color(c.text_faint).pb(6.0).key(format!("sc-hint-{id}"))),
        None => col().w_full().child(line),
        Some(n) => {
            let mut note = row().key(format!("sc-note-{id}")).w_full().gap(8.0).pb(6.0).center_y().child(text(n.text.clone()).font(k.ty.small).color(c.text_muted).grow(1.0).wrap());
            if let Some((other, sc)) = n.swap.clone() {
                note = note
                    .child(Button::new(t::shortcuts_swap()).variant(ButtonVariant::Neutral).control_size(ControlSize::Small).on_press(move |s: &mut App| {
                        let mine = shortcuts::of(id);
                        shortcuts::set(other, mine.as_ref());
                        shortcuts::set(id, Some(&sc));
                        s.settings.notice = None;
                    }).build(k).key("sc-swap"))
                    .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.settings.notice = None).build(k).key("sc-cancel"));
            }
            col().w_full().child(line).child(note)
        }
    }
}

fn default_of(id: &str) -> Option<Shortcut> {
    let p = rune::KeyPlatform::current();
    crate::menu::entries().iter().find(|e| e.id() == id).and_then(|e| shortcuts::parse(e.default_keys().on(p), p))
}

/// The chord a press makes, by the character it types (as menus match them), or why it can't
/// be one.
fn chord(ev: &KeyEvent) -> Result<Shortcut, String> {
    const SHIFTED: &str = "!@#$%^&*()_+{}|:\"<>?~";
    const BASE: &str = "1234567890-=[]\\;',./`";
    let m = ev.mods;
    let mut shift = m.shift;
    let key = match &ev.key {
        Key::Command(ch) => Some(*ch),
        Key::Text(t) if t.chars().count() == 1 => t.chars().next(),
        _ => None,
    };
    let name: String = match (&ev.key, key) {
        (_, Some(ch)) if ch.is_ascii_alphanumeric() => ch.to_ascii_lowercase().to_string(),
        (_, Some(ch)) if SHIFTED.contains(ch) => {
            shift = true;
            let i = SHIFTED.chars().position(|x| x == ch).unwrap_or(0);
            punctuation(BASE.chars().nth(i).unwrap_or('-'))
        }
        (_, Some(ch)) if BASE.contains(ch) => punctuation(ch),
        (_, Some(' ')) => "space".into(),
        (_, Some(_)) => return Err(t::shortcuts_bad_key().into()),
        (Key::Function(n), _) => format!("f{n}"),
        (Key::Tab, _) => "tab".into(),
        (Key::Left, _) => "left".into(),
        (Key::Right, _) => "right".into(),
        (Key::Up, _) => "up".into(),
        (Key::Down, _) => "down".into(),
        (Key::Home, _) => "home".into(),
        (Key::End, _) => "end".into(),
        (Key::PageUp, _) => "pageup".into(),
        (Key::PageDown, _) => "pagedown".into(),
        (Key::Enter, _) => "enter".into(),
        _ => return Err(t::shortcuts_cant().into()),
    };
    let function = name.starts_with('f') && name.len() > 1 && name[1..].chars().all(|d| d.is_ascii_digit());
    let mac = cfg!(target_os = "macos");
    // ⌘ (Ctrl elsewhere), ⌃ or ⌥, unless it's a function key: Shift alone would take a key from typing.
    if !function && !(m.cmd || m.ctrl || m.alt) {
        return Err(if mac { t::shortcuts_add_mods_mac().into() } else { t::shortcuts_add_mods(crate::i18n::keycap("Ctrl"), crate::i18n::keycap("Alt")) });
    }
    let mut parts = Vec::new();
    if m.ctrl {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if shift {
        parts.push("shift");
    }
    if mac && m.cmd {
        parts.push("cmd");
    }
    if m.logo && !mac {
        parts.push("super");
    }
    let spec = format!("{}+{name}", parts.join("+"));
    let spec = spec.trim_start_matches('+');
    spec.parse::<Shortcut>().map_err(|_| t::shortcuts_cant().to_string())
}

fn punctuation(ch: char) -> String {
    match ch {
        '-' => "minus",
        '=' => "equal",
        '[' => "bracketleft",
        ']' => "bracketright",
        '\\' => "backslash",
        ';' => "semicolon",
        '\'' => "quote",
        ',' => "comma",
        '.' => "period",
        '/' => "slash",
        '`' => "backquote",
        d => return d.to_string(),
    }
    .to_string()
}

/// Keys while a chord is being recorded: Esc cancels, ⌫ clears, anything else is the chord,
/// taken unless the system or another command has it.
fn capture(s: &mut App, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    let Some(id) = s.settings.recording else { return false };
    let bare = !(ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.shift);
    match ev.key {
        Key::Escape if bare => {
            s.settings.recording = None;
            return true;
        }
        Key::Backspace | Key::Delete if bare => {
            shortcuts::set(id, None);
            s.settings.recording = None;
            return true;
        }
        _ => {}
    }
    let notice = |text: String, swap| Some(Notice { id, text, swap });
    match chord(ev) {
        Err(why) => s.settings.notice = notice(why, None),
        Ok(sc) => match shortcuts::taken(&sc, id) {
            None => {
                shortcuts::set(id, Some(&sc));
                s.settings.recording = None;
                s.settings.notice = None;
            }
            Some(Taken::System(who)) => s.settings.notice = notice(t::shortcuts_taken_system(shortcuts::caps(&sc), who), None),
            Some(Taken::Fixed(what)) => s.settings.notice = notice(t::shortcuts_taken_fixed(shortcuts::caps(&sc), what), None),
            Some(Taken::Command(other, name)) => {
                s.settings.recording = None;
                s.settings.notice = notice(t::shortcuts_taken_command(shortcuts::caps(&sc), name), Some((other, sc)));
            }
        },
    }
    true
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
        // ⌘, (Ctrl+, elsewhere) as `keys::on_key` (the window's hook) gets it.
        rt.update(|s, tx| {
            let mut mods = rune::Mods { cmd: true, ..Default::default() };
            mods.ctrl = !cfg!(target_os = "macos");
            assert!(crate::keys::on_key(s, &KeyEvent { key: Key::Command(','), mods }, tx));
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

    /// Types `q` in the shortcuts' search field, so the rows wanted are in view.
    fn search(rt: &mut rune::Runtime<App>, q: &str, t: f64) {
        let q = q.to_string();
        rt.update(move |s, _| s.settings.search = TextEdit::new(q));
        rt.frame(t);
    }

    /// ⌘ and the key (Ctrl elsewhere), as a window reports it.
    fn primary(c: char, shift: bool) -> KeyEvent {
        let mods = rune::Mods { cmd: true, ctrl: !cfg!(target_os = "macos"), shift, ..Default::default() };
        KeyEvent { key: Key::Command(c), mods }
    }

    #[test]
    fn shortcuts_record_swap_refuse_and_apply_at_once() {
        let mut rt = rune::Runtime::new(crate::app::init(), crate::view, crate::WINDOW, rune::Env::new(true, 2.0));
        rt.update(open);
        rt.frame(0.0);
        rt.frame(0.1);
        let before = shortcuts::of("rotate-left");
        // Record ⌘J (Ctrl+J) for Rotate Left: free, so it's taken at once.
        search(&mut rt, "rotate", 0.15);
        press(&mut rt, "sc-rotate-left", 0.2);
        assert_eq!(rt.state.settings.recording, Some("rotate-left"));
        rt.key(primary('j', false));
        rt.frame(0.3);
        assert_eq!(rt.state.settings.recording, None);
        let j: Shortcut = "mod+j".parse().unwrap();
        assert_eq!(shortcuts::of("rotate-left"), Some(j.clone()));
        assert!(shortcuts::is_changed("rotate-left"));
        assert!(shortcuts::command_for(&primary('j', false)).is_some_and(|e| e.id() == "rotate-left"), "the key handler has it at once");
        if let Some(old) = &before {
            assert!(shortcuts::command_for(&KeyEvent { key: Key::Command('l'), mods: rune::Mods { cmd: true, ctrl: !cfg!(target_os = "macos"), ..Default::default() } }).is_none_or(|e| e.id() != "rotate-left"), "{old} no longer rotates");
        }
        // The same chord for Rotate Right: whose it is, and a swap.
        let right = shortcuts::of("rotate-right");
        press(&mut rt, "sc-rotate-right", 0.4);
        rt.key(primary('j', false));
        rt.frame(0.5);
        assert!(rt.state.settings.notice.as_ref().is_some_and(|n| n.swap.is_some() && n.text.contains("Rotate Left")), "names who has it");
        press(&mut rt, "sc-swap", 0.6);
        assert_eq!(shortcuts::of("rotate-right"), Some(j));
        assert_eq!(shortcuts::of("rotate-left"), right, "Rotate Left takes Rotate Right's");
        // A system chord is refused, and recording goes on; Esc ends it, unchanged.
        search(&mut rt, "zoom", 0.65);
        press(&mut rt, "sc-zoom-in", 0.7);
        let system = if cfg!(target_os = "macos") { primary('h', false) } else { KeyEvent { key: Key::Function(4), mods: rune::Mods { alt: true, ..Default::default() } } };
        rt.key(system);
        rt.frame(0.8);
        assert!(rt.state.settings.notice.as_ref().is_some_and(|n| n.text.contains("system")), "refused");
        assert_eq!(rt.state.settings.recording, Some("zoom-in"));
        rt.key(KeyEvent::from(Key::Escape));
        rt.frame(0.9);
        assert_eq!(rt.state.settings.recording, None);
        assert!(rt.state.settings.open, "Esc while recording doesn't close Settings");
        // ⌫ clears; Reset All puts every default back.
        press(&mut rt, "sc-zoom-in", 1.0);
        rt.key(KeyEvent::from(Key::Backspace));
        rt.frame(1.1);
        assert_eq!(shortcuts::of("zoom-in"), None);
        press(&mut rt, "shortcuts-reset-all", 1.2);
        assert_eq!(shortcuts::of("rotate-left"), before);
        assert!(!shortcuts::any_changed());
    }
}
