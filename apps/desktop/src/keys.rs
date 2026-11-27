//! Keyboard shortcuts.

use crate::app::App;
use crate::tab::Fit;
use rune::{FileDialogOptions, Key, KeyEvent, Tx};

/// A shortcut as this platform writes it: `shortcut("T")` is ⌘T on macOS and Ctrl+T elsewhere
/// (Rune's `Key::Command` is Ctrl there); `shortcut_alt` adds ⌥ or Alt.
pub fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌘{key}") } else { format!("Ctrl+{key}") }
}

pub fn shortcut_alt(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌥⌘{key}") } else { format!("Ctrl+Alt+{key}") }
}

pub fn open_dialog(tx: &mut Tx) {
    let options = FileDialogOptions { title: "Open PDF".into(), ..Default::default() }.filter("PDF", &["pdf"]);
    tx.open_files(options, |s: &mut App, result, _tx| {
        if let Ok(Some(paths)) = result {
            for p in paths {
                s.open_path(p);
            }
        }
    });
}

pub fn open_search(s: &mut App, tx: &mut Tx) {
    if s.tab().is_none_or(|t| t.doc.is_none()) {
        return;
    }
    s.search_open = true;
    if let Some(q) = s.tab().map(|t| t.search.query.clone()) {
        s.search_edit = rune::TextEdit::new(q);
    }
    tx.focus("search", false);
}

pub fn close_search(s: &mut App) {
    s.search_open = false;
    if let Some(tab) = s.tab_mut() {
        tab.search.stop();
        tab.search = Default::default();
    }
}

pub fn open_goto(s: &mut App, tx: &mut Tx) {
    if s.tab().is_none_or(|t| t.doc.is_none()) {
        return;
    }
    s.goto_open = true;
    s.goto_edit = rune::TextEdit::new("");
    tx.focus("goto", false);
}

pub fn on_key(s: &mut App, e: &KeyEvent, tx: &mut Tx) -> bool {
    let page_h = s.viewport[1] - 40.0;
    // Another key: a Space whose release went elsewhere (the window lost focus) is let go.
    if !matches!(&e.key, Key::Text(t) if t == " ") {
        s.space = None;
    }
    // The unsaved-changes question: Return saves (Esc is the dialog's own: cancel).
    if s.edit.closing.is_some() {
        if e.key == Key::Enter {
            crate::edit::settle(s, Some(true), tx);
            return true;
        }
        return false;
    }
    // Settings' keys are its own (Esc closes it).
    if s.settings.open || s.recovery.offer || s.recovery.failed.is_some() {
        if s.recovery.failed.is_some() && e.key == Key::Enter {
            s.recovery.failed = None;
            return true;
        }
        return false;
    }
    if crate::edit::crop::on_key(s, e) || crate::edit::markup::on_key(s, e) {
        return true;
    }
    match &e.key {
        Key::Command(c) => match c {
            ',' => crate::settings::open(s, tx),
            't' if e.mods.alt => crate::tools::toggle(s),
            'o' | 't' => open_dialog(tx),
            'z' if e.mods.shift => crate::edit::redo(s),
            'z' => crate::edit::undo(s),
            's' if e.mods.shift => crate::edit::save_as_dialog(s, tx),
            's' => {
                let i = s.active;
                crate::edit::save(s, i, None);
            }
            'w' => {
                let i = s.active;
                s.close_tab(i);
            }
            'f' => open_search(s, tx),
            'p' => crate::print::open(s, tx),
            'g' if e.mods.alt => open_goto(s, tx),
            'g' => s.next_hit(!e.mods.shift),
            'a' if e.mods.shift => crate::edit::markup::toggle(s),
            'a' => s.select_all(),
            'c' => s.copy(),
            'd' => crate::edit::bookmarks::add(s),
            '=' | '+' => s.zoom_step(true),
            '-' => s.zoom_step(false),
            '0' if e.mods.alt => s.fit(Fit::Page),
            '0' => s.fit(Fit::Width),
            '\\' => crate::edit::toggle_sidebar(s),
            '2' if e.mods.alt => crate::edit::show_panel(s, crate::edit::Panel::Pages),
            '3' if e.mods.alt => crate::edit::show_panel(s, crate::edit::Panel::Outline),
            '[' if cfg!(target_os = "macos") => crate::nav::back(s),
            ']' if cfg!(target_os = "macos") => crate::nav::forward(s),
            'l' => crate::edit::rotate(s, -90),
            'k' => crate::edit::crop::open(s, tx),
            'r' => crate::edit::rotate(s, 90),
            // Page layouts: ⌃⌘1–3 on macOS, Ctrl+Shift+1–3 elsewhere (Ctrl+Alt+2 and 3 are the
            // sidebar's there).
            '1' | '2' | '3' | '!' | '@' | '#' if if cfg!(target_os = "macos") { e.mods.ctrl } else { e.mods.shift } => match c {
                '1' | '!' => crate::arrange::set(s, 1),
                '2' | '@' => crate::arrange::set(s, 2),
                _ => crate::arrange::set(s, crate::arrange::per_row(s).max(4)),
            },
            '1'..='8' => {
                let i = (*c as u8 - b'1') as usize;
                if i < s.tabs.len() {
                    s.activate(i);
                }
            }
            '9' => {
                let last = s.tabs.len().saturating_sub(1);
                s.activate(last);
            }
            _ => return false,
        },
        Key::Tab if e.mods.ctrl => {
            let n = s.tabs.len();
            if n > 1 {
                let i = if e.mods.shift { (s.active + n - 1) % n } else { (s.active + 1) % n };
                s.activate(i);
            }
        }
        Key::Escape => {
            if s.custom.open {
                crate::tools::close(s);
            } else if s.search_open {
                close_search(s);
            } else if s.goto_open {
                s.goto_open = false;
            } else if let Some(t) = s.tab_mut() {
                t.selection = None;
            }
        }
        // Pages selected in the sidebar or the grid.
        Key::Backspace | Key::Delete if (crate::edit::pages::open(s) || crate::arrange::grid(s)) && s.tab().is_some_and(|t| !t.edit.selected.is_empty()) => crate::edit::delete(s),
        // The grid's arrows and Return.
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter if crate::arrange::on_key(s, &e.key) => {}
        Key::PageDown => {
            s.scroll_by(0.0, page_h);
        }
        Key::PageUp => {
            s.scroll_by(0.0, -page_h);
        }
        // Space pages when it's let go (`on_key_up`); held, it turns a drag into a pan.
        Key::Text(t) if t == " " => {
            s.space.get_or_insert(false);
        }
        Key::Down => {
            s.scroll_by(0.0, 48.0);
        }
        Key::Up => {
            s.scroll_by(0.0, -48.0);
        }
        // Back and Forward (⌘[ and ⌘] on macOS).
        Key::Left if e.mods.alt && !cfg!(target_os = "macos") => crate::nav::back(s),
        Key::Right if e.mods.alt && !cfg!(target_os = "macos") => crate::nav::forward(s),
        Key::Right => {
            s.scroll_by(48.0, 0.0);
        }
        Key::Left => {
            s.scroll_by(-48.0, 0.0);
        }
        Key::Home => s.go_to_page(0, None),
        Key::End => {
            let last = s.tab().map(|t| t.layout.len().saturating_sub(1)).unwrap_or(0);
            s.go_to_page(last, None);
        }
        _ => return false,
    }
    true
}

/// Space let go: a page down (up with Shift), unless a drag used it to pan.
pub fn on_key_up(s: &mut App, e: &KeyEvent, _tx: &mut Tx) -> bool {
    if !matches!(&e.key, Key::Text(t) if t == " ") {
        return false;
    }
    let Some(panned) = s.space.take() else { return false };
    if !panned {
        let page_h = s.viewport[1] - 40.0;
        s.scroll_by(0.0, if e.mods.shift { -page_h } else { page_h });
    }
    true
}
