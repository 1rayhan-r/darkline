//! The native menu bar (macOS; Rune has none elsewhere): the window's own commands, named with
//! their chords. Every item is `keys_first`, so text fields and `keys::on_key` keep their keys
//! and an item runs only when it's picked. Rune adds the standard Edit and Window items.

use crate::app::App;
use crate::tab::Fit;
use rune::{MenuItem, Tx};

fn item(menu: &str, title: &str, keys: &str, action: fn(&mut App, &mut Tx)) -> MenuItem<App> {
    let shortcut = keys.parse().expect("a valid shortcut");
    MenuItem::new(title, action).menu(menu).key_equivalent(shortcut).keys_first()
}

fn separator(menu: &str) -> MenuItem<App> {
    MenuItem::separator().menu(menu)
}

fn step_tab(s: &mut App, by: usize) {
    let n = s.tabs.len();
    if n > 1 {
        s.activate((s.active + by) % n);
    }
}

pub fn items() -> Vec<MenuItem<App>> {
    vec![
        // The app menu (after About).
        MenuItem::new("Settings…", crate::settings::open).key_equivalent("mod+comma".parse().expect("a valid shortcut")).keys_first(),
        MenuItem::separator(),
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
        MenuItem::new("Properties…", |s: &mut App, tx: &mut Tx| crate::edit::document::pick(s, "properties", tx)).menu("File"),
        MenuItem::new("Compress…", |s: &mut App, tx: &mut Tx| crate::edit::document::pick(s, "compress", tx)).menu("File"),
        MenuItem::new("Encrypt…", |s: &mut App, tx: &mut Tx| crate::edit::document::pick(s, "encrypt", tx)).menu("File"),
        MenuItem::new("Remove Password…", |s: &mut App, tx: &mut Tx| crate::edit::document::pick(s, "decrypt", tx)).menu("File"),
        separator("Edit").after("selectAll:"),
        item("Edit", "Rotate Left", "mod+l", |s, _| crate::edit::rotate(s, -90)).after("selectAll:"),
        item("Edit", "Rotate Right", "mod+r", |s, _| crate::edit::rotate(s, 90)).after("selectAll:"),
        MenuItem::new("Duplicate Pages", |s: &mut App, _: &mut Tx| crate::edit::duplicate(s)).menu("Edit").after("selectAll:"),
        MenuItem::new("Delete Pages", |s: &mut App, _: &mut Tx| crate::edit::delete(s)).menu("Edit").after("selectAll:"),
        MenuItem::new("Insert Blank Page", |s: &mut App, _: &mut Tx| crate::edit::insert_blank(s)).menu("Edit").after("selectAll:"),
        MenuItem::new("Insert from File…", crate::edit::insert_dialog).menu("Edit").after("selectAll:"),
        MenuItem::new("Extract Pages…", crate::edit::extract_dialog).menu("Edit").after("selectAll:"),
        MenuItem::new("Stamp…", |s: &mut App, tx: &mut Tx| crate::edit::document::pick(s, "stamp", tx)).menu("Edit").after("selectAll:"),
        MenuItem::new("Number Pages…", |s: &mut App, tx: &mut Tx| crate::edit::document::pick(s, "number", tx)).menu("Edit").after("selectAll:"),
        separator("Edit").after("selectAll:"),
        item("Edit", "Find…", "mod+f", crate::keys::open_search).after("selectAll:"),
        item("Edit", "Find Next", "mod+g", |s, _| s.next_hit(true)).after("selectAll:"),
        item("Edit", "Find Previous", "mod+shift+g", |s, _| s.next_hit(false)).after("selectAll:"),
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

#[cfg(test)]
mod tests {
    #[test]
    fn every_item_has_its_shortcut() {
        // `item` panics on a chord Rune can't parse.
        assert!(super::items().len() > 10);
    }
}
