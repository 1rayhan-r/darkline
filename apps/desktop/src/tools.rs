//! The tools row: the most-used commands as icon buttons in a second row under the toolbar,
//! shown and hidden by the toolbar's Tools button (⌥⌘T, View ▸ Tools). Each tool is a menu entry
//! with a tool id (`menu.rs`), so the row runs and greys out what the menus do and adds no
//! logic. It shows the ids in `App::tool_ids`, `DEFAULT` until someone picks their own: a later
//! Customize… only edits and saves that list. One extra row at a time: while markup mode is on,
//! its row takes this one's place.

use crate::app::App;
use crate::menu::{self, Entry};
use rune::{El, Icon, PopupItem, PopupMenu, Tx, col, el, row};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, Kit};
use rune_theme_opencode::icons as ic;

/// Between two groups in a list of tool ids.
pub const SEP: &str = "|";

/// The row by default: pages, then what's written on them, then the file.
pub const DEFAULT: &[&str] = &["rotate-left", "rotate-right", SEP, "insert", "extract", SEP, "sign", "stamp", "number", SEP, "reduce", "encrypt", "print"];

/// The theme has the clockwise turn only; this is its mirror.
pub static ROTATE_LEFT: Icon = Icon { name: "rotate-counterclockwise", view: 16.0, body: r#"<g transform="matrix(-1 0 0 1 16 0)"><path d="M14.1992 8C14.1992 9.18669 13.8473 10.3467 13.188 11.3334C12.5288 12.3201 11.5917 13.0892 10.4953 13.5433C9.39897 13.9974 8.19257 14.1162 7.02868 13.8847C5.86479 13.6532 4.7957 13.0818 3.95658 12.2426C3.11747 11.4035 2.54602 10.3344 2.31451 9.17054C2.083 8.00666 2.20182 6.80026 2.65594 5.7039C3.11007 4.60754 3.87911 3.67047 4.8658 3.01118C5.85249 2.35189 7.01253 2 8.19922 2C9.87922 2 11.4859 2.66667 12.6926 3.82667L14.1992 5.33333M10.866 5.33333L14.1992 5.33333L14.1993 2" stroke="currentColor" stroke-linecap="square" stroke-linejoin="round"/></g>"# };

/// The theme has no printer; this one is drawn in its 16 pt stroke style.
pub static PRINTER: Icon = Icon { name: "printer", view: 16.0, body: r#"<path d="M4.5 6V2.5H11.5V6M4.5 11.5H2.5V6H13.5V11.5H11.5M4.5 9.5H11.5V13.5H4.5V9.5Z" fill="none" stroke="currentColor" stroke-linecap="square" stroke-linejoin="round"/>"# };

/// A button, the gap after it, a group's divider (its 1 pt and 6 pt each side) and the row's
/// padding, for working out what fits without reading the layout back.
const BUTTON: f32 = 28.0;
const GAP: f32 = 2.0;
const DIVIDER: f32 = 13.0;
const PAD: f32 = 6.0;

/// The row is showing: asked for, a tab open, and markup mode (the other row) off.
pub fn shown(s: &App) -> bool {
    s.tools && !s.edit.mk.on && !s.edit.cr.on && s.tab().is_some()
}

/// The Tools button and ⌥⌘T. From markup mode it goes straight to the tools.
pub fn toggle(s: &mut App) {
    if s.edit.mk.on || s.edit.cr.on {
        if s.edit.mk.on {
            crate::edit::markup::toggle(s);
        }
        crate::edit::crop::close(s);
        s.tools = true;
    } else {
        s.tools = !s.tools;
    }
    s.mark_dirty();
}

/// The toolbar's Tools button, before Find.
pub fn button(s: &App, k: &Kit) -> El {
    IconButton::new(&ic::GRID_PLUS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help("Tools")
        .shortcut(crate::keys::shortcut_alt("T"))
        .expanded(shown(s))
        .on_press(toggle)
        .build(k)
        .key("tools")
        .preserve_focus_on_press(true)
}

/// The row's entries in order, `None` for a divider: the user's list or the default, ids no
/// entry has skipped, and no divider at either end or twice.
fn items(s: &App) -> Vec<Option<&'static Entry>> {
    let mut out: Vec<Option<&'static Entry>> = Vec::new();
    let mut ids: Vec<&str> = DEFAULT.to_vec();
    if let Some(own) = &s.tool_ids {
        ids = own.iter().map(String::as_str).collect();
    }
    for id in ids {
        if id == SEP {
            if out.last().is_some_and(Option::is_some) {
                out.push(None);
            }
        } else if let Some(e) = menu::tool(id) {
            out.push(Some(e));
        }
    }
    if out.last().is_some_and(Option::is_none) {
        out.pop();
    }
    out
}

fn tool_button(s: &App, k: &Kit, e: &'static Entry) -> El {
    let Some((id, icon)) = e.tool else { return el() };
    let mut b = IconButton::new(icon).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Large).help(e.name()).disabled(!e.is_enabled(s));
    if let Some(keys) = e.keys() {
        b = b.shortcut(keys);
    }
    b.on_press_tx(move |s: &mut App, tx: &mut Tx| e.run(s, tx)).build(k).key(format!("tool-{id}")).preserve_focus_on_press(true)
}

/// ⋯ at the row's end for the tools a narrow window has no room for.
fn more(s: &App, k: &Kit, rest: Vec<&'static Entry>) -> El {
    let menu = rest.iter().fold(PopupMenu::new(), |m, e| match e.tool {
        Some((id, _)) => m.item(PopupItem::new(id, e.title()).enabled(e.is_enabled(s))),
        None => m,
    });
    IconButton::new(&ic::OUTLINE_DOTS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help("More tools")
        .on_press_tx(move |_: &mut App, tx: &mut Tx| {
            tx.popup_menu(menu.clone(), "tools-more", |s: &mut App, picked, tx: &mut Tx| {
                if let Some(e) = picked.and_then(menu::tool) {
                    e.run(s, tx);
                }
            })
        })
        .build(k)
        .key("tools-more")
        .preserve_focus_on_press(true)
}

/// The row under the toolbar while it's shown. What doesn't fit the frame's width goes into ⋯.
pub fn row_el(s: &App, k: &Kit) -> Option<El> {
    if !shown(s) {
        return None;
    }
    let items = items(s);
    let width = |i: &Option<&Entry>| if i.is_some() { BUTTON + GAP } else { DIVIDER + GAP };
    // Before the first layout the width isn't known: everything, until it is.
    let room = if s.viewport[0] > 0.0 { s.viewport[0] - 2.0 * PAD } else { f32::INFINITY };
    let mut fit = items.len();
    if items.iter().map(width).sum::<f32>() > room {
        let room = room - (BUTTON + GAP);
        let mut used = 0.0;
        fit = items.iter().take_while(|i| {
            used += width(i);
            used <= room
        }).count();
        while fit > 0 && items[fit - 1].is_none() {
            fit -= 1;
        }
    }
    let divider = || el().w(1.0).h(16.0).mx(6.0).fill(k.c.border_muted);
    let mut tools = row().key("tools-buttons").gap(GAP).center_y().min_w(0.0);
    for i in &items[..fit] {
        tools = tools.child(match i {
            Some(e) => tool_button(s, k, e),
            None => divider(),
        });
    }
    let rest: Vec<&'static Entry> = items[fit..].iter().flatten().copied().collect();
    if !rest.is_empty() {
        tools = tools.child(more(s, k, rest));
    }
    Some(
        col()
            .key("tools-row")
            .w_full()
            .h(crate::chrome::ROW_H)
            .child(row().w_full().grow(1.0).px(PAD).center_y().clip_soft(0.0).child(tools))
            .child(el().w_full().h(1.0).fill(k.c.border_muted)),
    )
}
