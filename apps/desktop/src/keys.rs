//! Keyboard shortcuts.

use reader_i18n::t;
use crate::app::App;
use rune::{FileDialogOptions, Key, KeyEvent, Tx};

pub fn open_dialog(tx: &mut Tx) {
    let options = FileDialogOptions { title: t::open_dialog_title().into(), ..Default::default() }.filter("PDF", &["pdf"]);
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
    // So are About's, but ⌘W closes it, as it would its window.
    if s.about.open {
        if e.key == Key::Command('w') {
            crate::about::close(s);
            return true;
        }
        return false;
    }
    // Settings' keys are its own (Esc goes back to the document).
    if s.settings.open && crate::settings::on_key(s, e, tx) {
        return true;
    }
    if s.settings.open || s.recovery.offer || s.recovery.failed.is_some() || s.recovery.result.is_some() {
        if (s.recovery.failed.is_some() || s.recovery.result.is_some()) && e.key == Key::Enter {
            s.recovery.failed = None;
            s.recovery.result = None;
            return true;
        }
        return false;
    }
    // ⌘K opens the palette too, beside All commands…'s own chord (`shortcuts::palette_alias`).
    if crate::shortcuts::palette_alias().is_some_and(|sc| crate::shortcuts::matches(&sc, e)) {
        s.keyed = true;
        crate::palette::open(s, tx);
        return true;
    }
    if crate::scan::on_key(s, e) || crate::split::on_key(s, e) || crate::edit::crop::on_key(s, e) || crate::edit::markup::on_key(s, e) {
        return true;
    }
    // A command's chord (`shortcuts.rs`: the user's, else the platform's default), then a tab by
    // its place.
    if let Some(cmd) = crate::shortcuts::command_for(e) {
        s.keyed = true;
        cmd.run(s, tx);
        return true;
    }
    if let Some(i) = crate::shortcuts::tab_for(e) {
        let i = i.min(s.tabs.len().saturating_sub(1));
        if i < s.tabs.len() {
            s.activate(i);
        }
        return true;
    }
    let mac = cfg!(target_os = "macos");
    match &e.key {
        Key::Escape => {
            if s.custom.open {
                crate::tools::close(s);
            } else if s.search_open {
                close_search(s);
            } else if s.goto_open {
                s.goto_open = false;
            } else if crate::reading::active(s) {
                // Reading mode: a footnote or Aa first, then back to the page.
                if s.aa_open || s.tab().is_some_and(|t| t.reading.note.is_some()) {
                    s.aa_open = false;
                    if let Some(t) = s.tab_mut() {
                        t.reading.note = None;
                    }
                } else {
                    crate::nav::jump(s, crate::reading::to_page);
                }
            } else if let Some(t) = s.tab_mut() {
                // The text selection, and the pages selected (their strips go with them).
                t.view.selection = None;
                t.edit.selected.clear();
            }
        }
        // Pages selected in the sidebar or the grid.
        Key::Backspace | Key::Delete if (crate::edit::pages::open(s) || crate::arrange::grid(s)) && s.tab().is_some_and(|t| !t.edit.selected.is_empty()) => crate::edit::delete(s),
        // The grid's arrows and Return.
        Key::Left | Key::Right | Key::Up | Key::Down | Key::Enter if crate::arrange::on_key(s, &e.key) => {}
        // Reading mode: the column's own keys (its scroll pages; Home and End go to the
        // document's ends).
        Key::PageDown | Key::PageUp | Key::Home | Key::End if crate::reading::active(s) => match e.key {
            Key::PageDown => tx.scroll_page("reading", 1),
            Key::PageUp => tx.scroll_page("reading", -1),
            Key::Home => crate::reading::go(s, 0, None),
            _ => {
                let last = s.tab().and_then(|t| t.doc.as_ref()).map_or(0, |d| d.page_count().saturating_sub(1));
                crate::reading::go(s, last, Some(f32::MAX));
            }
        },
        Key::Up | Key::Down if crate::reading::active(s) => return false,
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
        // The first and last page: Home and End, ⌘↑ and ⌘↓ on macOS (Safari, Finder), Ctrl+Home
        // and Ctrl+End elsewhere (Windows, GNOME, Acrobat).
        Key::Up if mac && e.mods.cmd => s.go_to_page(0, None),
        Key::Down if mac && e.mods.cmd => last_page(s),
        Key::Down => {
            s.scroll_by(0.0, 48.0);
        }
        Key::Up => {
            s.scroll_by(0.0, -48.0);
        }
        // Back and Forward (⌘[ and ⌘] on macOS).
        Key::Right => {
            s.scroll_by(48.0, 0.0);
        }
        Key::Left => {
            s.scroll_by(-48.0, 0.0);
        }
        Key::Home => s.go_to_page(0, None),
        Key::End => last_page(s),
        _ => return false,
    }
    true
}

/// Space let go: a page down (up with Shift), unless a drag used it to pan.
fn last_page(s: &mut App) {
    let last = s.tab().map(|t| t.view.layout.len().saturating_sub(1)).unwrap_or(0);
    s.go_to_page(last, None);
}

pub fn on_key_up(s: &mut App, e: &KeyEvent, tx: &mut Tx) -> bool {
    if !matches!(&e.key, Key::Text(t) if t == " ") {
        return false;
    }
    let Some(panned) = s.space.take() else { return false };
    if crate::reading::active(s) {
        tx.scroll_page("reading", if e.mods.shift { -1 } else { 1 });
        return true;
    }
    if !panned {
        let page_h = s.viewport[1] - 40.0;
        s.scroll_by(0.0, if e.mods.shift { -page_h } else { page_h });
    }
    true
}
