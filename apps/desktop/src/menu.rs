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
        item("File", "Open…", "mod+o", |_, tx| crate::keys::open_dialog(tx)),
        item("File", "Close Tab", "mod+w", |s, _| {
            let i = s.active;
            s.close_tab(i);
        }),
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
        item("View", "Toggle Outline", "mod+backslash", |s, _| {
            s.sidebar = !s.sidebar;
            s.mark_dirty();
        }),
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
