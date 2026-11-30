//! Settings › Keyboard shortcuts: every command, by menu, with its chord; click one and type a
//! new chord (a chord another command has offers Swap, one the system has says whose it is).

use crate::app::App;
use crate::shortcuts::{self, Taken};
use reader_i18n::t;
use rune::{El, Key, KeyEvent, Shortcut, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Keybind, Kit, TextInput};

use super::{Notice, Page};

pub(super) const PAGE: Page = Page { id: "shortcuts", title: t::shortcuts_title, icon: &rune_theme_opencode::icons::KEYBOARD, shown: |_| true, view };

/// The commands that take a shortcut here. On macOS the pop-up's own items (Undo, Redo, Copy,
/// Select All, Quit) are AppKit's standard Edit and app menu items, with their chords there, so
/// they show but don't change.
fn locked(e: &crate::menu::Entry) -> bool {
    cfg!(target_os = "macos") && e.is_popup_only()
}

/// Keyboard shortcuts: every command, by menu, with its chord; click one and type a new chord.
/// The page's full width, the whole screen scrolling it.
pub(super) fn view(s: &App, k: &Kit) -> El {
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
            list = list.child(text(crate::menu::menu_name(last_menu)).font(k.ty.small_medium).color(c.text_faint).pt(12.0).pb(2.0));
        }
        shown += 1;
        list = list.child(shortcut_row(s, k, e));
    }
    if shown == 0 {
        list = list.child(text(t::shortcuts_no_match()).font(k.ty.small).color(c.text_faint).py(12.0));
    }
    let mut search = TextInput::new(&s.settings.search).placeholder(t::shortcuts_search()).label(t::shortcuts_search()).leading_icon(k.glyph.search);
    // The × only with something to clear.
    if !s.settings.search.text.is_empty() {
        search = search.clear_button();
    }
    let search = search.width(None).on_edit(|s: &mut App| &mut s.settings.search).build(k).key("shortcuts-search");
    let reset_all = Button::new(t::shortcuts_reset_all())
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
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
        .gap(16.0)
        .on_key_preview(capture)
        .child(row().w_full().gap(8.0).center_y().child(search.grow(1.0)).children(shortcuts::any_changed().then_some(reset_all)))
        .child(super::card(k, "shortcuts-list-card", vec![list.pb(8.0)]))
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
