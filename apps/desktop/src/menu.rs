//! The window's commands as menus: the native menu bar on macOS, and off macOS (where Rune has
//! none) the pop-up behind the titlebar's menu button (`chrome::tab_bar`), as OpenCode does. Both
//! are built from one table (`entries`). Menu-bar items are `keys_first`, so text fields and
//! `keys::on_key` keep their keys and an item runs only when it's picked. On macOS Rune adds the
//! standard Edit and Window items; the pop-up carries its own Edit basics and Quit.

use crate::app::App;
use crate::tab::Fit;
use rune::{MenuItem, PopupItem, PopupMenu, Tx};

/// One command, or a separator (no action), in one of the menus.
pub struct Entry {
    menu: &'static str,
    title: &'static str,
    keys: Option<&'static str>,
    action: Option<fn(&mut App, &mut Tx)>,
    /// macOS: right after Rune's standard Edit items (`selectAll:`) instead of the menu's end.
    after_standard: bool,
    /// Only in the pop-up: on macOS these are Rune's standard items or the app menu's.
    popup_only: bool,
    /// macOS: in the app menu (after About) instead of `menu`, which places it in the pop-up.
    app_menu: bool,
}

/// The menus in the order the pop-up shows them.
const MENUS: [&str; 4] = ["File", "Edit", "View", "Window"];

fn item(menu: &'static str, title: &'static str, keys: &'static str, action: fn(&mut App, &mut Tx)) -> Entry {
    Entry { menu, title, keys: Some(keys), action: Some(action), after_standard: false, popup_only: false, app_menu: false }
}

fn plain(menu: &'static str, title: &'static str, action: fn(&mut App, &mut Tx)) -> Entry {
    Entry { menu, title, keys: None, action: Some(action), after_standard: false, popup_only: false, app_menu: false }
}

fn separator(menu: &'static str) -> Entry {
    Entry { menu, title: "", keys: None, action: None, after_standard: false, popup_only: false, app_menu: false }
}

impl Entry {
    fn after_standard(self) -> Self {
        Self { after_standard: true, ..self }
    }
    fn popup_only(self) -> Self {
        Self { popup_only: true, ..self }
    }
    fn app_menu(self) -> Self {
        Self { app_menu: true, ..self }
    }
}

fn step_tab(s: &mut App, by: usize) {
    let n = s.tabs.len();
    if n > 1 {
        s.activate((s.active + by) % n);
    }
}

pub fn entries() -> Vec<Entry> {
    vec![
        item("File", "Open…", "mod+o", |_, tx| crate::keys::open_dialog(tx)),
        item("File", "Close Tab", "mod+w", |s, _| {
            let i = s.active;
            s.close_tab(i);
        }),
        separator("File"),
        item("File", "Save", "mod+s", |s, _| {
            let i = s.active;
            crate::edit::save(s, i, None);
        }),
        item("File", "Save As…", "mod+shift+s", crate::edit::save_as_dialog),
        separator("File"),
        plain("File", "Properties…", |s, tx| crate::edit::document::pick(s, "properties", tx)),
        plain("File", "Compress…", |s, tx| crate::edit::document::pick(s, "compress", tx)),
        plain("File", "Encrypt…", |s, tx| crate::edit::document::pick(s, "encrypt", tx)),
        plain("File", "Remove Password…", |s, tx| crate::edit::document::pick(s, "decrypt", tx)),
        separator("File").popup_only(),
        item("File", "Settings…", "mod+comma", crate::settings::open).app_menu(),
        separator("File").app_menu(),
        plain("File", if cfg!(target_os = "windows") { "Exit" } else { "Quit" }, |_, tx| tx.quit()).popup_only(),
        item("Edit", "Undo", "mod+z", |s, _| crate::edit::undo(s)).popup_only(),
        item("Edit", "Redo", "mod+shift+z", |s, _| crate::edit::redo(s)).popup_only(),
        separator("Edit").popup_only(),
        item("Edit", "Copy", "mod+c", |s, _| s.copy()).popup_only(),
        item("Edit", "Select All", "mod+a", |s, _| s.select_all()).popup_only(),
        separator("Edit").after_standard(),
        item("Edit", "Rotate Left", "mod+l", |s, _| crate::edit::rotate(s, -90)).after_standard(),
        item("Edit", "Rotate Right", "mod+r", |s, _| crate::edit::rotate(s, 90)).after_standard(),
        plain("Edit", "Duplicate Pages", |s, _| crate::edit::duplicate(s)).after_standard(),
        plain("Edit", "Delete Pages", |s, _| crate::edit::delete(s)).after_standard(),
        plain("Edit", "Insert Blank Page", |s, _| crate::edit::insert_blank(s)).after_standard(),
        plain("Edit", "Insert from File…", crate::edit::insert_dialog).after_standard(),
        plain("Edit", "Extract Pages…", crate::edit::extract_dialog).after_standard(),
        plain("Edit", "Stamp…", |s, tx| crate::edit::document::pick(s, "stamp", tx)).after_standard(),
        plain("Edit", "Number Pages…", |s, tx| crate::edit::document::pick(s, "number", tx)).after_standard(),
        separator("Edit").after_standard(),
        item("Edit", "Find…", "mod+f", crate::keys::open_search).after_standard(),
        item("Edit", "Find Next", "mod+g", |s, _| s.next_hit(true)).after_standard(),
        item("Edit", "Find Previous", "mod+shift+g", |s, _| s.next_hit(false)).after_standard(),
        item("View", "Zoom In", "mod+plus", |s, _| s.zoom_step(true)),
        item("View", "Zoom Out", "mod+minus", |s, _| s.zoom_step(false)),
        separator("View"),
        item("View", "Fit Width", "mod+0", |s, _| s.fit(Fit::Width)),
        item("View", "Fit Page", "mod+alt+0", |s, _| s.fit(Fit::Page)),
        separator("View"),
        item("View", "Go to Page…", "mod+alt+g", crate::keys::open_goto),
        item("View", "Toggle Sidebar", "mod+backslash", |s, _| crate::edit::toggle_sidebar(s)),
        item("View", "Pages", "mod+alt+2", |s, _| crate::edit::show_panel(s, crate::edit::Panel::Pages)),
        item("View", "Outline", "mod+alt+3", |s, _| crate::edit::show_panel(s, crate::edit::Panel::Outline)),
        item("View", "Markup", "mod+shift+a", |s, _| crate::edit::markup::toggle(s)),
        separator("Window"),
        item("Window", "Show Next Tab", "ctrl+tab", |s, _| step_tab(s, 1)),
        item("Window", "Show Previous Tab", "ctrl+shift+tab", |s, _| step_tab(s, s.tabs.len().saturating_sub(1))),
    ]
}

fn shortcut(keys: &str) -> rune::Shortcut {
    keys.parse().expect("a valid shortcut")
}

/// The macOS menu bar.
pub fn items() -> Vec<MenuItem<App>> {
    entries()
        .into_iter()
        .filter(|e| !e.popup_only)
        .map(|e| {
            let mut m = match (e.action, e.app_menu) {
                (Some(action), true) => MenuItem::new(e.title, action).keys_first(),
                (Some(action), false) => MenuItem::new(e.title, action).menu(e.menu).keys_first(),
                (None, true) => MenuItem::separator(),
                (None, false) => MenuItem::separator().menu(e.menu),
            };
            if let Some(keys) = e.keys {
                m = m.key_equivalent(shortcut(keys));
            }
            if e.after_standard {
                m = m.after("selectAll:");
            }
            m
        })
        .collect()
}

/// The titlebar button's pop-up off macOS: the same commands, one submenu per menu. An item's
/// id is its place in `entries`, for `pick`.
pub fn popup() -> PopupMenu {
    let all = entries();
    MENUS.iter().fold(PopupMenu::new(), |menu, name| {
        let sub = all.iter().enumerate().filter(|(_, e)| e.menu == *name && !(e.app_menu && e.action.is_none())).fold(PopupMenu::new(), |sub, (i, e)| match e.action {
            None => sub.separator(),
            Some(_) => {
                let item = PopupItem::new(i.to_string(), e.title);
                sub.item(match e.keys {
                    Some(keys) => item.key_equivalent(shortcut(keys)),
                    None => item,
                })
            }
        });
        menu.submenu(*name, sub)
    })
}

/// An item picked from `popup`.
pub fn pick(s: &mut App, id: &str, tx: &mut Tx) {
    if let Some(action) = id.parse::<usize>().ok().and_then(|i| entries().get(i).and_then(|e| e.action)) {
        action(s, tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_its_shortcut() {
        // `shortcut` panics on a chord Rune can't parse.
        assert!(items().len() > 10);
        let _ = popup();
    }

    #[test]
    fn the_popup_has_the_menu_bars_commands() {
        let all = entries();
        assert!(all.iter().all(|e| MENUS.contains(&e.menu)), "an entry outside the pop-up's menus");
        let bar = all.iter().filter(|e| !e.popup_only && e.action.is_some()).count();
        let extra = all.iter().filter(|e| e.popup_only && e.action.is_some()).count();
        assert_eq!(bar + extra, all.iter().filter(|e| e.action.is_some()).count());
        assert!(extra <= 5, "the pop-up adds only the Edit basics and Quit");
    }
}
