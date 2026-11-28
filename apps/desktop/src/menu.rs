//! The window's commands as menus: the native menu bar on macOS, and off macOS (where Rune has
//! none) the pop-up behind the titlebar's menu button (`chrome::tab_bar`), as OpenCode does. Both
//! are built from one table (`entries`). Menu-bar items are `keys_first`, so text fields and
//! `keys::on_key` keep their keys and an item runs only when it's picked. On macOS Rune adds the
//! standard Edit and Window items; the pop-up carries its own Edit basics and Quit. An entry with
//! a tool id and icon can also stand in the tools row (`tools.rs`).

use crate::app::App;
use crate::edit::bookmarks;
use crate::shortcuts::{Keys, all, per};
use crate::tab::Fit;
use rune::{Icon, MenuItem, PopupItem, PopupMenu, Tx};
use rune_theme_opencode::icons as ic;
use std::sync::OnceLock;

/// One command, or a separator (no action), in one of the menus.
pub struct Entry {
    menu: &'static str,
    title: &'static str,
    /// Its name in Settings and the saved shortcuts: the tool id, else the title as a slug.
    id: &'static str,
    /// Its default chords on macOS, Windows and Linux (`shortcuts.rs`; docs/design.md).
    keys: Keys,
    action: Option<fn(&mut App, &mut Tx)>,
    /// macOS: right after Rune's standard Edit items (`selectAll:`) instead of the menu's end.
    after_standard: bool,
    /// Only in the pop-up: on macOS these are Rune's standard items or the app menu's.
    popup_only: bool,
    /// macOS: in the app menu (after About) instead of `menu`, which places it in the pop-up.
    app_menu: bool,
    /// Its id and icon in the tools row (`tools::DEFAULT`, and later the user's own list).
    pub tool: Option<(&'static str, &'static Icon)>,
    /// Whether it can run now; always when unset.
    enabled: Option<fn(&App) -> bool>,
}


/// The menus in the order the pop-up shows them.
const MENUS: [&str; 5] = ["File", "Edit", "View", "Bookmarks", "Window"];

fn item(menu: &'static str, title: &'static str, keys: Keys, action: fn(&mut App, &mut Tx)) -> Entry {
    Entry { keys, ..plain(menu, title, action) }
}

fn plain(menu: &'static str, title: &'static str, action: fn(&mut App, &mut Tx)) -> Entry {
    Entry { menu, title, id: "", keys: Keys::NONE, action: Some(action), after_standard: false, popup_only: false, app_menu: false, tool: None, enabled: None }
}

fn separator(menu: &'static str) -> Entry {
    Entry { action: None, ..plain(menu, "", |_, _| {}) }
}

fn has_document(s: &App) -> bool {
    s.tab().is_some_and(|t| t.doc.is_some())
}

impl Entry {
    /// A tool for the tools row: it acts on the open document, so it waits for one.
    fn tool(self, id: &'static str, icon: &'static Icon) -> Self {
        Self { tool: Some((id, icon)), enabled: Some(has_document), ..self }
    }
    /// Enabled only while `f` says so.
    fn when(self, f: fn(&App) -> bool) -> Self {
        Self { enabled: Some(f), ..self }
    }
    pub fn title(&self) -> &'static str {
        self.title
    }
    /// The title as a tooltip says it, without the menu's ellipsis.
    pub fn name(&self) -> &'static str {
        self.title.trim_end_matches('…')
    }
    pub fn id(&self) -> &'static str {
        self.id
    }
    /// A command, not a separator.
    pub fn is_command(&self) -> bool {
        self.action.is_some()
    }
    pub fn default_keys(&self) -> Keys {
        self.keys
    }
    pub fn menu(&self) -> &'static str {
        self.menu
    }
    pub fn is_popup_only(&self) -> bool {
        self.popup_only
    }
    pub fn is_enabled(&self, s: &App) -> bool {
        self.enabled.is_none_or(|f| f(s))
    }
    pub fn run(&self, s: &mut App, tx: &mut Tx) {
        if let Some(action) = self.action
            && self.is_enabled(s)
        {
            action(s, tx);
        }
    }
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

/// Every command, built once.
pub fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let mut all = table();
        for e in all.iter_mut().filter(|e| e.action.is_some()) {
            e.id = match e.tool {
                Some((id, _)) => id,
                None => Box::leak(slug(e.title).into_boxed_str()),
            };
        }
        all
    })
}

/// "Go to Page…" as "go-to-page".
fn slug(title: &str) -> String {
    let words: Vec<String> = title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    words.join("-")
}

fn table() -> Vec<Entry> {
    vec![
        item("File", "Open…", all("mod+o"), |_, tx| crate::keys::open_dialog(tx)),
        item("File", "Close Tab", all("mod+w"), |s, _| {
            let i = s.active;
            s.close_tab(i);
        }),
        separator("File"),
        item("File", "Save", all("mod+s"), crate::edit::save_command),
        item("File", "Save As…", all("mod+shift+s"), crate::edit::save_as_dialog),
        separator("File"),
        plain("File", "Reduce File Size…", |s, tx| crate::edit::document::pick(s, "reduce", tx)).tool("reduce", &ic::COLLAPSE),
        plain("File", "Encrypt…", |s, tx| crate::edit::document::pick(s, "encrypt", tx)).tool("encrypt", &ic::LOCK),
        separator("File"),
        plain("File", "Properties…", |s, tx| crate::edit::document::pick(s, "properties", tx)).tool("properties", &ic::INFO),
        separator("File"),
        plain("File", "Save as PDF…", crate::print::save_as_pdf),
        item("File", "Print…", all("mod+p"), crate::print::open).tool("print", &crate::tools::PRINTER),
        separator("File").popup_only(),
        item("File", "Settings…", all("mod+comma"), crate::settings::open).app_menu(),
        separator("File").app_menu(),
        // macOS: the app menu's own ⌘Q; Windows: Alt+F4, the window's.
        item("File", if cfg!(target_os = "windows") { "Exit" } else { "Quit" }, per("", "", "ctrl+q"), |_, tx| tx.quit()).popup_only(),
        item("Edit", "Undo", all("mod+z"), |s, _| crate::edit::undo(s)).popup_only(),
        item("Edit", "Redo", per("mod+shift+z", "ctrl+y", "ctrl+shift+z"), |s, _| crate::edit::redo(s)).popup_only(),
        separator("Edit").popup_only(),
        item("Edit", "Copy", all("mod+c"), |s, _| s.copy()).popup_only(),
        item("Edit", "Select All", all("mod+a"), |s, _| s.select_all()).popup_only(),
        separator("Edit").after_standard(),
        item("Edit", "Rotate Left", per("mod+l", "ctrl+shift+minus", "ctrl+left"), |s, _| crate::edit::rotate(s, -90)).after_standard().tool("rotate-left", &crate::tools::ROTATE_LEFT),
        item("Edit", "Rotate Right", per("mod+r", "ctrl+shift+equal", "ctrl+right"), |s, _| crate::edit::rotate(s, 90)).after_standard().tool("rotate-right", &ic::OUTLINE_ROTATE_CLOCKWISE),
        plain("Edit", "Duplicate Pages", |s, _| crate::edit::duplicate(s)).after_standard(),
        plain("Edit", "Delete Pages", |s, _| crate::edit::delete(s)).after_standard(),
        plain("Edit", "Insert Blank Page", |s, _| crate::edit::insert_blank(s)).after_standard(),
        plain("Edit", "Insert from File…", crate::edit::insert_dialog).after_standard().tool("insert", &ic::FOLDER_ADD_LEFT),
        plain("Edit", "Extract Pages…", crate::edit::extract_dialog).after_standard().tool("extract", &ic::OUTLINE_SQUARE_ARROW),
        item("Edit", "Crop…", all("mod+k"), crate::edit::crop::open).after_standard().tool("crop", &crate::edit::crop::ICON),
        plain("Edit", "Page Size…", crate::edit::crop::open_size).after_standard(),
        separator("Edit").after_standard(),
        plain("Edit", "Sign…", |s, _| crate::edit::sign::start(s)).after_standard().tool("sign", &crate::edit::sign::SIGN),
        plain("Edit", "Stamp…", |s, tx| crate::edit::document::pick(s, "stamp", tx)).after_standard().tool("stamp", &ic::OUTLINE_TEXT),
        plain("Edit", "Number Pages…", |s, tx| crate::edit::document::pick(s, "number", tx)).after_standard().tool("number", &ic::BULLET_LIST),
        plain("Edit", "Add Image…", crate::edit::picture::add_dialog).after_standard().tool("image", &ic::PHOTO),
        separator("Edit").after_standard(),
        item("Edit", "Find…", all("mod+f"), crate::keys::open_search).after_standard(),
        item("Edit", "Find Next", per("mod+g", "f3", "ctrl+g"), |s, _| s.next_hit(true)).after_standard(),
        item("Edit", "Find Previous", per("mod+shift+g", "shift+f3", "ctrl+shift+g"), |s, _| s.next_hit(false)).after_standard(),
        item("View", "Zoom In", all("mod+plus"), |s, _| s.zoom_step(true)),
        item("View", "Zoom Out", all("mod+minus"), |s, _| s.zoom_step(false)),
        separator("View"),
        item("View", "Fit Width", per("mod+0", "ctrl+2", "ctrl+0"), |s, _| s.fit(Fit::Width)),
        item("View", "Fit Page", per("mod+alt+0", "ctrl+0", "ctrl+alt+0"), |s, _| s.fit(Fit::Page)),
        separator("View"),
        item("View", "Single Page", per("ctrl+cmd+1", "ctrl+6", "ctrl+shift+1"), |s, _| crate::arrange::set(s, 1)).tool("single-page", &crate::arrange::SINGLE),
        item("View", "Two Pages", per("ctrl+cmd+2", "ctrl+7", "ctrl+shift+2"), |s, _| crate::arrange::set(s, 2)).tool("two-pages", &crate::arrange::TWO),
        item("View", "Page Grid", per("ctrl+cmd+3", "ctrl+8", "ctrl+shift+3"), |s, _| crate::arrange::set(s, crate::arrange::per_row(s).max(4))).tool("page-grid", &crate::arrange::GRID),
        plain("View", "Cover Page Alone", |s, _| crate::arrange::toggle_cover(s)).tool("cover-page", &crate::arrange::COVER),
        plain("View", "Right to Left", |s, _| crate::arrange::toggle_r2l(s)).tool("right-to-left", &crate::arrange::R2L),
        separator("View"),
        item("View", "Go to Page…", per("mod+alt+g", "ctrl+shift+n", "ctrl+l"), crate::keys::open_goto),
        item("View", "Back", per("mod+bracketleft", "alt+left", "alt+left"), |s, _| crate::nav::back(s)).tool("back", &ic::ARROW_LEFT).when(crate::nav::can_back),
        item("View", "Forward", per("mod+bracketright", "alt+right", "alt+right"), |s, _| crate::nav::forward(s)).tool("forward", &ic::ARROW_RIGHT).when(crate::nav::can_forward),
        item("View", "Toggle Sidebar", per("mod+alt+1", "f4", "f9"), |s, _| crate::edit::toggle_sidebar(s)),
        item("View", "Pages", per("mod+alt+2", "", "ctrl+alt+2"), |s, _| crate::edit::show_panel(s, crate::edit::Panel::Pages)),
        item("View", "Outline", per("mod+alt+3", "f12", "ctrl+alt+3"), |s, _| crate::edit::show_panel(s, crate::edit::Panel::Outline)),
        item("View", "Markup", per("mod+shift+a", "ctrl+shift+a", "f6"), |s, _| crate::edit::markup::toggle(s)),
        item("View", "Tools", per("mod+alt+t", "f8", "f8"), |s, _| crate::tools::toggle(s)),
        plain("View", "Customize Toolbar…", |s, _| crate::tools::customize(s)),
        item("Bookmarks", "Add Bookmark", all("mod+d"), |s, _| bookmarks::add(s)).tool("bookmark", &ic::PLUS),
        plain("Bookmarks", "Rename Bookmark", |s, _| {
            if let Some(i) = bookmarks::target(s) {
                bookmarks::rename(s, i);
            }
        })
        .when(bookmarks::has_bookmark),
        plain("Bookmarks", "Delete Bookmark", |s, _| bookmarks::delete(s)).when(bookmarks::has_bookmark),
        plain("Bookmarks", "Set Bookmark to Current View", |s, _| bookmarks::retarget(s)).when(bookmarks::has_bookmark),
        separator("Bookmarks"),
        plain("Bookmarks", "Indent Bookmark", |s, _| bookmarks::indent(s)).when(bookmarks::has_bookmark),
        plain("Bookmarks", "Outdent Bookmark", |s, _| bookmarks::outdent(s)).when(bookmarks::has_bookmark),
        separator("Bookmarks"),
        plain("Bookmarks", "Expand All", |s, _| crate::outline::set_all(s, true)).when(crate::outline::has_folds),
        plain("Bookmarks", "Collapse All", |s, _| crate::outline::set_all(s, false)).when(crate::outline::has_folds),
        plain("Bookmarks", "Filter Outline", crate::outline::filter_open).when(|s| s.tab().is_some_and(|t| t.doc.is_some())),
        separator("Bookmarks"),
        plain("Bookmarks", "Generate Outline", |s, _| bookmarks::generate(s)).tool("outline-generate", &ic::OUTLINE_LIST_CHANGELOG),
        plain("Bookmarks", "Generate Outline from Contents", |s, _| bookmarks::generate_from(s, reader_core::outline::GenerateFrom::Toc)),
        plain("Bookmarks", "Generate Outline from Headings", |s, _| bookmarks::generate_from(s, reader_core::outline::GenerateFrom::Headings)),
        plain("Bookmarks", "Use Generated Outline", |s, _| bookmarks::accept(s)).when(|s| bookmarks::preview(s).is_some()),
        plain("Bookmarks", "Discard Generated Outline", |s, _| bookmarks::dismiss(s)).when(|s| bookmarks::preview(s).is_some()),
        separator("Window"),
        item("Window", "Show Next Tab", all("ctrl+tab"), |s, _| step_tab(s, 1)),
        item("Window", "Show Previous Tab", all("ctrl+shift+tab"), |s, _| step_tab(s, s.tabs.len().saturating_sub(1))),
    ]
}


/// The running app, to put changed shortcuts in its menu bar (`refresh`).
static HANDLE: OnceLock<rune::AppHandle<App>> = OnceLock::new();

pub fn set_handle(h: rune::AppHandle<App>) {
    let _ = HANDLE.set(h);
}

/// macOS: the menu bar again, with the shortcuts as they are now. The ≡ menu reads them as it
/// opens.
pub fn refresh() {
    if cfg!(target_os = "macos")
        && let Some(h) = HANDLE.get()
        && let Err(e) = h.set_menu(items())
    {
        tracing::warn!("can't update the menu bar: {e}");
    }
}

/// The macOS menu bar.
pub fn items() -> Vec<MenuItem<App>> {
    entries()
        .iter()
        .filter(|e| !e.popup_only)
        .map(|e| {
            let mut m = match (e.action, e.app_menu) {
                (Some(action), true) => MenuItem::new(e.title, action).keys_first(),
                (Some(action), false) => MenuItem::new(e.title, action).menu(e.menu).keys_first(),
                (None, true) => MenuItem::separator(),
                (None, false) => MenuItem::separator().menu(e.menu),
            };
            if let Some(sc) = crate::shortcuts::of(e.id) {
                m = m.key_equivalent(sc);
            }
            if e.after_standard {
                m = m.after("selectAll:");
            }
            m
        })
        .collect()
}

/// The titlebar button's pop-up off macOS: the same commands, one submenu per menu. An item's
/// id is its place in `entries`, for `pick`; what can't run now is greyed.
pub fn popup(s: &App) -> PopupMenu {
    let all = entries();
    MENUS.iter().fold(PopupMenu::new(), |menu, name| {
        let sub = all.iter().enumerate().filter(|(_, e)| e.menu == *name && !(e.app_menu && e.action.is_none())).fold(PopupMenu::new(), |sub, (i, e)| match e.action {
            None => sub.separator(),
            Some(_) => {
                let item = PopupItem::new(i.to_string(), e.title).enabled(e.is_enabled(s));
                sub.item(match crate::shortcuts::of(e.id) {
                    Some(sc) => item.key_equivalent(sc),
                    None => item,
                })
            }
        });
        menu.submenu(*name, sub)
    })
}

/// An item picked from `popup`.
pub fn pick(s: &mut App, id: &str, tx: &mut Tx) {
    if let Some(e) = id.parse::<usize>().ok().and_then(|i| entries().get(i)) {
        e.run(s, tx);
    }
}

/// The entry standing for a tool id.
pub fn tool(id: &str) -> Option<&'static Entry> {
    entries().iter().find(|e| e.tool.is_some_and(|(t, _)| t == id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_its_shortcut() {
        // `shortcut` panics on a chord Rune can't parse.
        assert!(items().len() > 10);
        let _ = popup(&crate::app::init());
    }

    #[test]
    fn the_tools_rows_ids_name_entries_once() {
        let ids: Vec<&str> = entries().iter().filter_map(|e| e.tool.map(|(id, _)| id)).collect();
        for (i, id) in ids.iter().enumerate() {
            assert!(!ids[..i].contains(id), "tool id {id} twice");
        }
        for id in crate::tools::DEFAULT.iter().filter(|id| **id != crate::tools::SEP) {
            assert!(tool(id).is_some(), "the default row names {id}, which no entry has");
        }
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