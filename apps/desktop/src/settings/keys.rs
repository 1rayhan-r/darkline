//! Settings › Keyboard shortcuts: every command, by scope, with its chord; click one and type a
//! new chord (a chord another command has offers Swap, one the system has says whose it is).

use crate::app::App;
use crate::commands::Command;
use crate::keymap::{self, Layer, Scope, Taken};
use reader_i18n::t;
use rune::{El, Key, KeyEvent, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Keybind, Kit, TextInput};

use super::{Notice, Page};

pub(super) const PAGE: Page = Page { id: "shortcuts", title: t::shortcuts_title, icon: &rune_theme_opencode::icons::KEYBOARD, shown: |_| true, view };

/// On macOS the pop-up's own items (Undo, Redo, Copy, Select All, Quit) are AppKit's standard
/// Edit and app menu items, with their chords there, so they show but don't change.
fn locked(c: &Command) -> bool {
    cfg!(target_os = "macos") && c.is_popup_only()
}

/// Keyboard shortcuts: every command, by scope, with its chord; click one and type a new chord.
/// The page's full width, the whole screen scrolling it.
pub(super) fn view(s: &App, k: &Kit) -> El {
    let c = &k.c;
    let q = s.settings.search.text.trim().to_lowercase();
    let mut list = col().key("shortcuts-list").w_full().gap(0.0);
    let mut shown = 0;
    for scope in Scope::ALL {
        let mut header = false;
        for e in crate::commands::all().iter().filter(|e| e.is_command() && e.layer().scope() == scope) {
            let keys = keymap::label(e.id());
            if !q.is_empty() && !e.name().to_lowercase().contains(&q) && !scope.name().to_lowercase().contains(&q) && !keys.to_lowercase().contains(&q) {
                continue;
            }
            if !header {
                header = true;
                list = list.child(text(scope.name()).font(k.ty.small_medium).color(c.text_faint).pt(12.0).pb(2.0));
            }
            shown += 1;
            list = list.child(shortcut_row(s, k, e));
        }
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
            keymap::reset_all();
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
        .child(row().w_full().gap(8.0).center_y().child(search.grow(1.0)).children(keymap::any_changed().then_some(reset_all)))
        .child(super::card(k, "shortcuts-list-card", vec![list.pb(8.0)]))
}

/// A command, its chord (a button: click, then type the new one), and Reset when it's changed.
fn shortcut_row(s: &App, k: &Kit, e: &'static Command) -> El {
    let c = &k.c;
    let id = e.id();
    let recording = s.settings.recording == Some(id);
    let noticed = s.settings.notice.as_ref().is_some_and(|n| n.id == id);
    let current = keymap::chords(id);
    let shown: El = if recording {
        text(t::shortcuts_type()).font(k.ty.small_medium).color(c.text_accent)
    } else {
        match current.first() {
            // A chord reads left to right in every language, as Windows writes it in Arabic.
            Some(sc) => Keybind::new(&keymap::keycaps(sc)).build(k).dir(rune::Direction::Ltr),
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
        .label(t::shortcuts_row_label(e.name(), current.first().map(keymap::caps).unwrap_or_else(|| t::shortcuts_none().into())));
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
    let reset: El = if keymap::is_changed(id) {
        IconButton::new(&rune_theme_opencode::icons::RESET)
            .variant(IconButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .help(t::shortcuts_reset_one())
            .on_press(move |s: &mut App| {
                if let Some(e) = crate::commands::by_id(id) {
                    keymap::set(id, &keymap::defaults(e, rune::KeyPlatform::current()));
                }
                s.settings.notice = None;
            })
            .build(k)
            .key(format!("sc-reset-{id}"))
            .preserve_focus_on_press(true)
    } else {
        el().size(24.0, 24.0)
    };
    let line = row().key(format!("scrow-{id}")).w_full().h(36.0).gap(8.0).center_y().child(text(e.name()).font(k.ty.ui).color(c.text_base).grow(1.0).shrink().min_w(0.0).truncate()).child(chord).child(reset);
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
            if let Some((other, sc)) = n.swap {
                note = note
                    .child(Button::new(t::shortcuts_swap()).variant(ButtonVariant::Neutral).control_size(ControlSize::Small).on_press(move |s: &mut App| {
                        let mine = keymap::chords(id);
                        keymap::set(other, &mine);
                        keymap::set(id, &[sc]);
                        s.settings.notice = None;
                    }).build(k).key("sc-swap"))
                    .child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut App| s.settings.notice = None).build(k).key("sc-cancel"));
            }
            col().w_full().child(line).child(note)
        }
    }
}

/// Keys while a chord is being recorded (the keymap's Recording layer hands them all here): Esc
/// cancels, ⌫ clears, anything else is the chord, taken unless the system, a key that moves
/// around, or another command that can hear it at the same time has it.
pub(super) fn record(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(id) = s.settings.recording else { return false };
    let Some(cmd) = crate::commands::by_id(id) else { return false };
    let bare = !(ev.mods.cmd || ev.mods.ctrl || ev.mods.alt || ev.mods.shift);
    match ev.key {
        Key::Escape if bare => {
            s.settings.recording = None;
            return true;
        }
        Key::Backspace | Key::Delete if bare => {
            keymap::set(id, &[]);
            s.settings.recording = None;
            return true;
        }
        Key::Modifier { .. } => return false,
        _ => {}
    }
    let notice = |text: String, swap| Some(Notice { id, text, swap });
    let mac = cfg!(target_os = "macos");
    let held = ev.mods.cmd || ev.mods.ctrl || ev.mods.alt;
    match keymap::chord_of(ev, tx) {
        None => s.settings.notice = notice(t::shortcuts_bad_key().into(), None),
        // What works everywhere needs ⌘, ⌃ or ⌥ (Ctrl or Alt), or an F-key: a bare key would be
        // taken from the page.
        Some(sc) if cmd.layer() == Layer::Global && !held && !matches!(sc.key(), rune::ChordKey::Function(_)) => {
            s.settings.notice = notice(if mac { t::shortcuts_add_mods_mac().into() } else { t::shortcuts_add_mods(crate::i18n::keycap("Ctrl"), crate::i18n::keycap("Alt")) }, None)
        }
        Some(sc) => match keymap::taken(&sc, cmd) {
            None => {
                keymap::set(id, &[sc]);
                s.settings.recording = None;
                s.settings.notice = None;
            }
            Some(Taken::System(who)) => s.settings.notice = notice(t::shortcuts_taken_system(keymap::caps(&sc), who), None),
            Some(Taken::Fixed) => s.settings.notice = notice(t::shortcuts_cant().into(), None),
            Some(Taken::Command(other)) => {
                s.settings.recording = None;
                s.settings.notice = notice(t::shortcuts_taken_command(keymap::caps(&sc), other.name()), Some((other.id(), sc)));
            }
        },
    }
    true
}
