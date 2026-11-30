//! The window's commands as menus: the native menu bar on macOS, and off macOS (where Rune has
//! none) the pop-up behind the titlebar's menu button (`chrome::tab_bar`), as OpenCode does. Both
//! are built from one table (`entries`). Menu-bar items are `keys_first`, so text fields and
//! `keys::on_key` keep their keys and an item runs only when it's picked. On macOS Rune adds the
//! standard Edit and Window items; the pop-up carries its own Edit basics and Quit. The same table
//! makes the command palette (`palette.rs`) and the shortcuts (`shortcuts.rs`), and an entry with
//! a tool id and icon can stand in the toolbar's tool group (`tools.rs`) and ⋯.

use crate::app::App;
use crate::edit::bookmarks;
use crate::shortcuts::{Keys, all, per};
use crate::tab::Fit;
use rune::{Icon, MenuItem, Tx};
use rune_theme_opencode::icons as ic;
use reader_i18n::{Msg, msg, t};
use std::sync::OnceLock;

/// One command, or a separator (no action), in one of the menus.
pub struct Entry {
    menu: &'static str,
    /// Its words: in the current language, and in English for its id.
    title: Msg,
    /// Its name in Settings and the saved shortcuts: the tool id, else the title as a slug.
    id: &'static str,
    /// Its default chords on macOS, Windows and Linux (`shortcuts.rs`).
    keys: Keys,
    action: Option<fn(&mut App, &mut Tx)>,
    /// In a submenu of `menu` (File ▸ Export): its title. Neighbouring entries with the same
    /// one share it.
    sub: Option<Msg>,
    /// Its full name where the submenu's isn't beside it (Settings, tooltips): "Export as Text".
    long: Option<Msg>,
    /// macOS: right after this standard item (`selectAll:`, after Rune's Edit items; `copy:`)
    /// instead of the menu's end.
    after: Option<&'static str>,
    /// Only in the pop-up: on macOS these are Rune's standard items or the app menu's.
    popup_only: bool,
    /// macOS: in the app menu (after About) instead of `menu`, which places it in the pop-up.
    app_menu: bool,
    /// About: the app menu's first item on macOS (`MenuItem::about`), titled with the app's name.
    about: bool,
    /// Its id and icon in the toolbar's tool group (`tools::DEFAULT`, or the user's own list).
    pub tool: Option<(&'static str, &'static Icon)>,
    /// Whether it can run now; always when unset.
    enabled: Option<fn(&App) -> bool>,
}

/// What a menu is called in the current language. The ids stay English: the macOS menu bar
/// takes these names through Rune's labels (`Label::Menu`), the ≡ menu from here.
pub fn menu_name(id: &str) -> &'static str {
    match id {
        "File" => t::menu_file(),
        "Edit" => t::menu_edit(),
        "View" => t::menu_view(),
        "Bookmarks" => t::menu_bookmarks(),
        "Window" => t::menu_window(),
        _ => "",
    }
}

/// The menus in the order the pop-up shows them.
const MENUS: [&str; 5] = ["File", "Edit", "View", "Bookmarks", "Window"];

fn item(menu: &'static str, title: Msg, keys: Keys, action: fn(&mut App, &mut Tx)) -> Entry {
    Entry { keys, ..plain(menu, title, action) }
}

fn plain(menu: &'static str, title: Msg, action: fn(&mut App, &mut Tx)) -> Entry {
    Entry { menu, title, id: "", keys: Keys::NONE, action: Some(action), sub: None, long: None, after: None, popup_only: false, app_menu: false, about: false, tool: None, enabled: None }
}

fn separator(menu: &'static str) -> Entry {
    Entry { action: None, ..plain(menu, Msg::EMPTY, |_, _| {}) }
}

fn has_document(s: &App) -> bool {
    s.tab().is_some_and(|t| t.doc.is_some())
}

impl Entry {
    /// A tool for the toolbar: it acts on the open document, so it waits for one.
    fn tool(self, id: &'static str, icon: &'static Icon) -> Self {
        Self { tool: Some((id, icon)), enabled: Some(has_document), ..self }
    }
    /// Enabled only while `f` says so.
    fn when(self, f: fn(&App) -> bool) -> Self {
        Self { enabled: Some(f), ..self }
    }
    pub fn title(&self) -> &'static str {
        if self.about { crate::about::title() } else { self.title.text() }
    }
    /// The title as a tooltip says it, without the menu's ellipsis.
    pub fn name(&self) -> &'static str {
        match self.long {
            Some(l) => l.text(),
            // German sets a space before it ("Signieren …").
            None => self.title().trim_end_matches('…').trim_end(),
        }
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
    /// Where it lives, as the palette says it: its submenu, else its menu.
    pub fn place(&self) -> &'static str {
        match self.sub {
            Some(sub) => sub.text(),
            None => menu_name(self.menu),
        }
    }
    /// Where it is, beside its name: its submenu, or its menu when the submenu's name is its own
    /// (Split view ▸ Toggle split view reads "Split view", in View).
    pub fn group(&self) -> &'static str {
        match self.place() {
            p if p == self.name() => menu_name(self.menu),
            p => p,
        }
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
            // A page tool while reading (its shortcut, a menu, the palette): the pages first,
            // as on iOS and Android, where the tools are.
            if self.tool.is_some() {
                crate::reading::leave(s);
            }
            action(s, tx);
        }
    }
    fn after_standard(self) -> Self {
        Self { after: Some("selectAll:"), ..self }
    }
    /// macOS: right after the standard item with this AppKit action.
    fn after(self, action: &'static str) -> Self {
        Self { after: Some(action), ..self }
    }
    /// In submenu `sub`, called `long` where the submenu isn't beside it.
    fn sub(self, sub: Msg, long: Msg) -> Self {
        Self { sub: Some(sub), long: Some(long), ..self }
    }
    fn popup_only(self) -> Self {
        Self { popup_only: true, ..self }
    }
    fn app_menu(self) -> Self {
        Self { app_menu: true, ..self }
    }
    fn about(self) -> Self {
        Self { about: true, app_menu: true, ..self }
    }
}

fn step_tab(s: &mut App, by: usize) {
    // One document split against itself: its other pane first.
    if crate::split::step(s, by == 1) {
        return;
    }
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
            e.id = match (e.tool, e.sub) {
                (Some((id, _)), _) => id,
                (None, Some(sub)) => Box::leak(slug(&format!("{} {}", sub.english(), e.title.english())).into_boxed_str()),
                (None, None) => Box::leak(slug(e.title.english()).into_boxed_str()),
            };
        }
        all
    })
}

/// "Go to page…" as "go-to-page".
fn slug(title: &str) -> String {
    let words: Vec<String> = title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    words.join("-")
}

fn table() -> Vec<Entry> {
    #[allow(unused_mut)]
    let mut list = vec![
        item("File", msg::OPEN, all("mod+o"), |_, tx| crate::keys::open_dialog(tx)),
        plain("File", msg::SCAN_NEW, crate::scan::new_document),
        item("File", msg::CLOSE_TAB, all("mod+w"), |s, _| {
            // Split: the focused pane (only its view, for one document split against itself).
            if crate::split::close_focused(s) {
                return;
            }
            let i = s.active;
            s.close_tab(i);
        }),
        separator("File"),
        item("File", msg::SAVE, all("mod+s"), crate::edit::save_command),
        item("File", msg::SAVE_AS, all("mod+shift+s"), crate::edit::save_as_dialog),
        plain("File", msg::SAVE_REPAIRED_COPY, crate::repair::save_copy_dialog).when(crate::repair::is_repaired),
        separator("File"),
        plain("File", msg::REDUCE_FILE_SIZE, |s, tx| crate::edit::document::pick(s, "reduce", tx)).tool("reduce", &crate::tools::REDUCE),
        plain("File", msg::ENCRYPT, |s, tx| crate::edit::document::pick(s, "encrypt", tx)).tool("encrypt", &ic::LOCK),
        separator("File"),
        plain("File", msg::PROPERTIES, |s, tx| crate::edit::document::pick(s, "properties", tx)).tool("properties", &ic::INFO),
        separator("File"),
        plain("File", msg::SAVE_AS_PDF, crate::print::save_as_pdf),
        plain("File", msg::EXPORT_MARKDOWN, |s, _| crate::export::open(s, crate::export::Kind::Markdown)).sub(msg::EXPORT, msg::EXPORT_AS_MARKDOWN).when(has_document),
        plain("File", msg::EXPORT_TEXT, |s, _| crate::export::open(s, crate::export::Kind::Text)).sub(msg::EXPORT, msg::EXPORT_AS_TEXT).when(has_document),
        plain("File", msg::EXPORT_WORD, |s, _| crate::export::open(s, crate::export::Kind::Word)).sub(msg::EXPORT, msg::EXPORT_AS_WORD).when(has_document),
        plain("File", msg::EXPORT_EXCEL, |s, _| crate::export::open(s, crate::export::Kind::Excel)).sub(msg::EXPORT, msg::EXPORT_AS_EXCEL).when(has_document),
        item("File", msg::PRINT, all("mod+p"), crate::print::open).tool("print", &crate::tools::PRINTER),
        separator("File").popup_only(),
        // Titled "About Derringer" (`about::title`); its words here give it the id `about`.
        plain("File", msg::ABOUT_BACK, crate::about::open).about(),
        item("File", msg::SETTINGS_MENU, all("mod+comma"), crate::settings::open).app_menu(),
        separator("File").app_menu(),
        // macOS: the app menu's own ⌘Q; Windows: Alt+F4, the window's.
        item("File", if cfg!(target_os = "windows") { msg::EXIT } else { msg::QUIT }, per("", "", "ctrl+q"), |_, tx| tx.quit()).popup_only(),
        item("Edit", msg::UNDO, all("mod+z"), |s, _| crate::edit::undo(s)).popup_only(),
        item("Edit", msg::REDO, per("mod+shift+z", "ctrl+y", "ctrl+shift+z"), |s, _| crate::edit::redo(s)).popup_only(),
        separator("Edit").popup_only(),
        item("Edit", msg::COPY, all("mod+c"), |s, _| s.copy()).popup_only(),
        item("Edit", msg::COPY_AS_MARKDOWN, per("mod+alt+c", "ctrl+shift+c", "ctrl+shift+c"), |s, _| s.copy_markdown()).after("copy:").when(crate::export::has_selection),
        item("Edit", msg::SELECT_ALL, all("mod+a"), |s, _| s.select_all()).popup_only(),
        separator("Edit").after_standard(),
        item("Edit", msg::ROTATE_LEFT, per("mod+l", "ctrl+shift+minus", "ctrl+left"), |s, _| crate::edit::rotate(s, -90)).after_standard().tool("rotate-left", &crate::tools::ROTATE_LEFT),
        item("Edit", msg::ROTATE_RIGHT, per("mod+r", "ctrl+shift+equal", "ctrl+right"), |s, _| crate::edit::rotate(s, 90)).after_standard().tool("rotate-right", &ic::OUTLINE_ROTATE_CLOCKWISE),
        plain("Edit", msg::DUPLICATE_PAGES, |s, _| crate::edit::duplicate(s)).after_standard(),
        plain("Edit", msg::INSERT_BLANK_PAGE, |s, _| crate::edit::insert_blank(s)).after_standard(),
        plain("Edit", msg::INSERT_FROM_FILE, crate::edit::insert_dialog).after_standard().tool("insert", &crate::tools::INSERT),
        plain("Edit", msg::SCAN_INSERT, crate::scan::insert).after_standard().tool("scan", &crate::scan::SCANNER),
        plain("Edit", msg::EXTRACT_PAGES, crate::edit::extract_dialog).after_standard().tool("extract", &crate::tools::EXTRACT),
        // Not ⌘K: that opens the palette too, as in OpenCode.
        plain("Edit", msg::CROP, crate::edit::crop::open).after_standard().tool("crop", &crate::edit::crop::ICON),
        plain("Edit", msg::PAGE_SIZE, crate::edit::crop::open_size).after_standard(),
        separator("Edit").after_standard(),
        // Edit ▸ Mark up: every markup tool a command, with a shortcut (off macOS no Ctrl+Alt, see
        // shortcuts.rs; Linux keeps Ctrl+Shift+U for typing a character by its code).
        item("Edit", msg::MARKUP_HIGHLIGHT, per("ctrl+cmd+h", "ctrl+shift+h", "ctrl+shift+h"), |s, _| crate::edit::markup::command(s, crate::edit::markup::Tool::Highlight)).after_standard().tool("highlight", &crate::edit::markup::HIGHLIGHT).sub(msg::MARK_UP, msg::MARKUP_HIGHLIGHT),
        item("Edit", msg::MARKUP_UNDERLINE, per("ctrl+cmd+u", "ctrl+shift+u", "ctrl+shift+l"), |s, _| crate::edit::markup::command(s, crate::edit::markup::Tool::Underline)).after_standard().tool("underline", &crate::edit::markup::UNDERLINE).sub(msg::MARK_UP, msg::MARKUP_UNDERLINE),
        item("Edit", msg::MARKUP_STRIKE_THROUGH, per("ctrl+cmd+s", "ctrl+shift+x", "ctrl+shift+x"), |s, _| crate::edit::markup::command(s, crate::edit::markup::Tool::StrikeOut)).after_standard().tool("strike-through", &crate::edit::markup::STRIKE).sub(msg::MARK_UP, msg::MARKUP_STRIKE_THROUGH),
        item("Edit", msg::MARKUP_NOTE, per("ctrl+cmd+n", "ctrl+shift+m", "ctrl+shift+m"), |s, _| crate::edit::markup::command(s, crate::edit::markup::Tool::Note)).after_standard().tool("note", &ic::COMMENT).sub(msg::MARK_UP, msg::ADD_NOTE),
        item("Edit", msg::DRAW, per("ctrl+cmd+d", "ctrl+shift+d", "ctrl+shift+d"), |s, _| crate::edit::markup::command(s, crate::edit::markup::Tool::Ink)).after_standard().tool("draw", &ic::PENCIL_LINE).sub(msg::MARK_UP, msg::DRAW),
        item("Edit", msg::TEXT_BOX, per("ctrl+cmd+t", "ctrl+shift+t", "ctrl+shift+t"), |s, _| crate::edit::markup::command(s, crate::edit::markup::Tool::TextBox)).after_standard().tool("text-box", &ic::OUTLINE_TEXT).sub(msg::MARK_UP, msg::ADD_TEXT_BOX),
        item("Edit", msg::MARKUP_REDACT, per("shift+cmd+r", "ctrl+shift+r", "ctrl+shift+r"), |s, _| crate::edit::markup::command(s, crate::edit::markup::Tool::Redact)).after_standard().tool("redact", &crate::edit::markup::REDACT).sub(msg::MARK_UP, msg::MARKUP_REDACT),
        item("Edit", msg::MARKUP_EDIT_TEXT, per("ctrl+cmd+e", "ctrl+shift+e", "ctrl+shift+e"), |s, _| crate::edit::markup::command(s, crate::edit::markup::Tool::Text)).after_standard().tool("edit-text", &crate::edit::text_edit::ICON).sub(msg::MARK_UP, msg::MARKUP_EDIT_TEXT),
        item("Edit", msg::SIGN, per("ctrl+cmd+k", "ctrl+shift+k", "ctrl+shift+k"), |s, _| crate::edit::sign::start(s)).after_standard().tool("sign", &crate::edit::sign::SIGN),
        plain("Edit", msg::STAMP, |s, tx| crate::edit::document::pick(s, "stamp", tx)).after_standard().tool("stamp", &crate::tools::STAMP),
        plain("Edit", msg::NUMBER_PAGES, |s, tx| crate::edit::document::pick(s, "number", tx)).after_standard().tool("number", &crate::tools::NUMBER),
        plain("Edit", msg::ADD_IMAGE, crate::edit::picture::add_dialog).after_standard().tool("image", &ic::PHOTO),
        separator("Edit").after_standard(),
        item("Edit", msg::FIND_MENU, all("mod+f"), crate::keys::open_search).after_standard(),
        item("Edit", msg::FIND_NEXT, per("mod+g", "f3", "ctrl+g"), |s, _| s.next_hit(true)).after_standard(),
        item("Edit", msg::FIND_PREVIOUS, per("mod+shift+g", "shift+f3", "ctrl+shift+g"), |s, _| s.next_hit(false)).after_standard(),
        // Destructive items last, after a separator (DESIGN.md).
        separator("Edit").after_standard(),
        plain("Edit", msg::DELETE_PAGES, |s, _| crate::edit::delete(s)).after_standard().when(crate::edit::page_commands::deletable),
        separator("Edit").after_standard(),
        item("Edit", msg::AGENTS_STOP_MENU, all("mod+period"), |s, _| crate::agents::stop(s)).after_standard().when(crate::agents::working),
        plain("Edit", msg::AGENTS_RESUME_MENU, |s, _| crate::agents::resume(s)).after_standard().when(crate::agents::stopped_now),
        // Reading mode (Page | Text): the same id, reading-mode, on every platform.
        item("View", msg::READING_MODE, per("mod+alt+r", "ctrl+alt+r", "ctrl+alt+r"), |s, _| crate::nav::jump(s, crate::reading::toggle)).when(has_document),
        plain("View", msg::READING_BIGGER, |s, _| crate::reading::bigger(s)).when(crate::reading::active),
        plain("View", msg::READING_SMALLER, |s, _| crate::reading::smaller(s)).when(crate::reading::active),
        separator("View"),
        item("View", msg::ZOOM_IN, all("mod+plus"), |s, _| s.zoom_step(true)),
        item("View", msg::ZOOM_OUT, all("mod+minus"), |s, _| s.zoom_step(false)),
        separator("View"),
        item("View", msg::FIT_WIDTH, per("mod+0", "ctrl+2", "ctrl+0"), |s, _| s.fit(Fit::Width)),
        item("View", msg::FIT_PAGE, per("mod+alt+0", "ctrl+0", "ctrl+alt+0"), |s, _| s.fit(Fit::Page)),
        separator("View"),
        item("View", msg::SINGLE_PAGE, per("ctrl+cmd+1", "ctrl+6", "ctrl+shift+1"), |s, _| crate::arrange::set(s, 1)).tool("single-page", &crate::arrange::SINGLE),
        item("View", msg::TWO_PAGES, per("ctrl+cmd+2", "ctrl+7", "ctrl+shift+2"), |s, _| crate::arrange::set(s, 2)).tool("two-pages", &crate::arrange::TWO),
        item("View", msg::PAGE_GRID, per("ctrl+cmd+3", "ctrl+8", "ctrl+shift+3"), |s, _| crate::arrange::set(s, crate::arrange::per_row(s).max(4))).tool("page-grid", &crate::arrange::GRID),
        plain("View", msg::COVER_PAGE_ALONE, |s, _| crate::arrange::toggle_cover(s)).tool("cover-page", &crate::arrange::COVER),
        plain("View", msg::RIGHT_TO_LEFT, |s, _| crate::arrange::toggle_r2l(s)).tool("right-to-left", &crate::arrange::R2L),
        separator("View"),
        item("View", msg::GO_TO_PAGE, per("mod+alt+g", "ctrl+shift+n", "ctrl+l"), crate::keys::open_goto),
        item("View", msg::BACK, per("mod+bracketleft", "alt+left", "alt+left"), |s, _| crate::nav::back(s)).tool("back", &ic::ARROW_LEFT).when(crate::nav::can_back),
        item("View", msg::FORWARD, per("mod+bracketright", "alt+right", "alt+right"), |s, _| crate::nav::forward(s)).tool("forward", &ic::ARROW_RIGHT).when(crate::nav::can_forward),
        item("View", msg::TOGGLE_SIDEBAR, per("mod+alt+1", "f4", "f9"), |s, _| crate::edit::toggle_sidebar(s)),
        item("View", msg::PAGES, per("mod+alt+2", "", "ctrl+alt+2"), |s, _| crate::edit::show_panel(s, crate::edit::Panel::Pages)),
        item("View", msg::OUTLINE, per("mod+alt+3", "f12", "ctrl+alt+3"), |s, _| crate::edit::show_panel(s, crate::edit::Panel::Outline)),
        plain("View", msg::CUSTOMIZE_TOOLBAR, |s, _| crate::tools::customize(s)),
        item("View", msg::ALL_COMMANDS, all("mod+shift+p"), crate::palette::open),
        separator("View"),
        item("View", msg::TOGGLE_SPLIT_VIEW, per("mod+alt+n", "shift+alt+n", "shift+alt+n"), |s, _| crate::split::toggle(s)).tool("split-view", &ic::SPLIT).sub(msg::SPLIT_VIEW, msg::SPLIT_VIEW),
        plain("View", msg::SYNC_SCROLLING, |s, _| crate::split::toggle_sync(s)).sub(msg::SPLIT_VIEW, msg::SYNC_SCROLLING).when(crate::split::two),
        plain("View", msg::MATCH_PAGES, |s, _| crate::split::match_pages(s)).sub(msg::SPLIT_VIEW, msg::MATCH_PAGES).when(crate::split::two),
        plain("View", msg::SWAP_SIDES, |s, _| crate::split::swap_sides(s)).sub(msg::SPLIT_VIEW, msg::SWAP_SIDES).when(|s| crate::split::two(s) && !s.split.as_ref().is_some_and(|sp| sp.choosing())),
        // The menu bar can't retitle an item: both, the one for the other arrangement enabled.
        plain("View", msg::STACK_TOP_AND_BOTTOM, |s, _| crate::split::toggle_stacked(s)).sub(msg::SPLIT_VIEW, msg::STACK_TOP_AND_BOTTOM).when(|s| crate::split::two(s) && !s.split.as_ref().is_some_and(|sp| sp.stacked)),
        plain("View", msg::SIDE_BY_SIDE, |s, _| crate::split::toggle_stacked(s)).sub(msg::SPLIT_VIEW, msg::SIDE_BY_SIDE).when(|s| crate::split::two(s) && s.split.as_ref().is_some_and(|sp| sp.stacked)),
        plain("View", msg::SEPARATE_VIEWS, |s, _| crate::split::separate(s)).sub(msg::SPLIT_VIEW, msg::SEPARATE_VIEWS).when(crate::split::shown),
        plain("View", msg::CLOSE_PANE, |s, _| {
            crate::split::close_focused(s);
        })
        .sub(msg::SPLIT_VIEW, msg::CLOSE_PANE)
        .when(crate::split::two),
        plain("View", msg::COMPARE_WITH, |s, _| crate::split::compare_with(s)).sub(msg::SPLIT_VIEW, msg::COMPARE_WITH).when(has_document),
        item("View", msg::NEXT_CHANGE, per("mod+alt+down", "f7", "f7"), |s, _| crate::compare::next(s)).when(crate::compare::active),
        item("View", msg::PREVIOUS_CHANGE, per("mod+alt+up", "shift+f7", "shift+f7"), |s, _| crate::compare::previous(s)).when(crate::compare::active),
        plain("View", msg::STOP_COMPARING, |s, _| crate::compare::stop(s)).when(crate::compare::active),
        item("Bookmarks", msg::ADD_BOOKMARK, all("mod+d"), |s, _| bookmarks::add(s)).tool("bookmark", &ic::PLUS),
        plain("Bookmarks", msg::RENAME_BOOKMARK, |s, _| {
            if let Some(i) = bookmarks::target(s) {
                bookmarks::rename(s, i);
            }
        })
        .when(bookmarks::has_bookmark),
        plain("Bookmarks", msg::SET_BOOKMARK_TO_CURRENT_VIEW, |s, _| bookmarks::retarget(s)).when(bookmarks::has_bookmark),
        separator("Bookmarks"),
        plain("Bookmarks", msg::INDENT_BOOKMARK, |s, _| bookmarks::indent(s)).when(bookmarks::has_bookmark),
        plain("Bookmarks", msg::OUTDENT_BOOKMARK, |s, _| bookmarks::outdent(s)).when(bookmarks::has_bookmark),
        separator("Bookmarks"),
        plain("Bookmarks", msg::EXPAND_ALL, |s, _| crate::outline::set_all(s, true)).when(crate::outline::has_folds),
        plain("Bookmarks", msg::COLLAPSE_ALL, |s, _| crate::outline::set_all(s, false)).when(crate::outline::has_folds),
        plain("Bookmarks", msg::FILTER_OUTLINE, crate::outline::filter_open).when(|s| s.tab().is_some_and(|t| t.doc.is_some())),
        separator("Bookmarks"),
        plain("Bookmarks", msg::GENERATE_OUTLINE, |s, _| bookmarks::generate(s)).tool("outline-generate", &ic::OUTLINE_LIST_CHANGELOG),
        plain("Bookmarks", msg::GENERATE_OUTLINE_FROM_CONTENTS, |s, _| bookmarks::generate_from(s, reader_core::outline::GenerateFrom::Toc)),
        plain("Bookmarks", msg::GENERATE_OUTLINE_FROM_HEADINGS, |s, _| bookmarks::generate_from(s, reader_core::outline::GenerateFrom::Headings)),
        plain("Bookmarks", msg::USE_GENERATED_OUTLINE, |s, _| bookmarks::accept(s)).when(|s| bookmarks::preview(s).is_some()),
        plain("Bookmarks", msg::DISCARD_GENERATED_OUTLINE, |s, _| bookmarks::dismiss(s)).when(|s| bookmarks::preview(s).is_some()),
        separator("Bookmarks"),
        plain("Bookmarks", msg::DELETE_BOOKMARK, |s, _| bookmarks::delete(s)).when(bookmarks::has_bookmark),
        separator("Window"),
        item("Window", msg::SHOW_NEXT_TAB, all("ctrl+tab"), |s, _| step_tab(s, 1)),
        item("Window", msg::SHOW_PREVIOUS_TAB, all("ctrl+shift+tab"), |s, _| step_tab(s, s.tabs.len().saturating_sub(1))),
    ];
    list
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
    let one = |e: &Entry| {
        let mut m = match (e.action, e.app_menu) {
            // Its id is the command's (`Entry::id`), the same in every language, so scripts
            // and tools name it once (`{"menu": "compare-with"}`).
            (Some(action), true) if e.about => MenuItem::about(e.title(), action).id(e.id),
            (Some(action), true) => MenuItem::new(e.title(), action).id(e.id).keys_first(),
            (Some(action), false) => MenuItem::new(e.title(), action).id(e.id).menu(e.menu).keys_first(),
            (None, true) => MenuItem::separator(),
            (None, false) => MenuItem::separator().menu(e.menu),
        };
        if let Some(sc) = crate::shortcuts::of(e.id) {
            m = m.key_equivalent(sc);
        }
        if let Some(a) = e.after {
            m = m.after(a);
        }
        m
    };
    let mut out: Vec<MenuItem<App>> = Vec::new();
    type Open = Option<(Msg, &'static str, Option<&'static str>, Vec<MenuItem<App>>)>;
    let mut open: Open = None;
    let close = |open: &mut Open, out: &mut Vec<MenuItem<App>>| {
        if let Some((sub, menu, after, items)) = open.take() {
            let m = MenuItem::submenu(sub.text(), items).id(sub.english()).menu(menu);
            out.push(match after {
                Some(a) => m.after(a),
                None => m,
            });
        }
    };
    for e in entries().iter().filter(|e| !e.popup_only) {
        match e.sub {
            Some(sub) => {
                if open.as_ref().is_none_or(|(s, ..)| *s != sub) {
                    close(&mut open, &mut out);
                    open = Some((sub, e.menu, e.after, Vec::new()));
                }
                // Inside a submenu an item has no menu of its own.
                let mut m = MenuItem::new(e.title(), e.action.unwrap_or(|_, _| {})).id(e.id).keys_first();
                if let Some(sc) = crate::shortcuts::of(e.id) {
                    m = m.key_equivalent(sc);
                }
                open.as_mut().unwrap().3.push(m);
            }
            None => {
                close(&mut open, &mut out);
                out.push(one(e));
            }
        }
    }
    close(&mut open, &mut out);
    out
}

/// The titlebar button's pop-up off macOS: the same commands, one submenu per menu. An item's
/// id is its place in `entries`, for `pick`; what can't run now is left out (a submenu with
/// nothing in it too), not greyed.
pub fn popup(s: &App) -> Vec<crate::own_menu::Row> {
    use crate::own_menu::{Item, Rows};
    let all = entries();
    let item_of = |i: usize, e: &Entry| {
        // Undo names an agent's edit while one is next (agents.rs). macOS's Edit ▸ Undo is
        // AppKit's own item, which the table can't retitle: there the strip's Undo its changes does.
        let title = (e.id == "undo").then(crate::agents::undo_title_now).flatten().unwrap_or_else(|| e.title().to_string());
        let item = Item::new(i.to_string(), title).shortcut_of(e.id);
        match e.tool {
            Some((_, icon)) => item.icon(icon),
            None => item,
        }
    };
    MENUS.iter().fold(Rows::new(), |menu, name| {
        let mine: Vec<(usize, &Entry)> = all.iter().enumerate().filter(|(_, e)| e.menu == *name && !(e.app_menu && e.action.is_none())).collect();
        let mut sub = Rows::new();
        let mut k = 0;
        while k < mine.len() {
            let (i, e) = mine[k];
            match (e.action, e.sub) {
                (None, _) => sub = sub.group(),
                (Some(_), None) => sub = sub.item_if(e.is_enabled(s), item_of(i, e)),
                // A submenu of the neighbouring entries that share it.
                (Some(_), Some(title)) => {
                    let mut inner = Rows::new();
                    while k < mine.len() && mine[k].1.sub == Some(title) {
                        inner = inner.item_if(mine[k].1.is_enabled(s), item_of(mine[k].0, mine[k].1));
                        k += 1;
                    }
                    let inner = inner.done();
                    sub = sub.item_if(!inner.is_empty(), Item::new(format!("sub-{i}"), title.text()).sub(inner));
                    continue;
                }
            }
            k += 1;
        }
        let sub = sub.done();
        menu.item_if(!sub.is_empty(), Item::new(*name, menu_name(name)).sub(sub))
    })
    .done()
}

/// An item picked from `popup`.
pub fn pick(s: &mut App, id: &str, tx: &mut Tx) {
    if let Some(e) = id.parse::<usize>().ok().and_then(|i| entries().get(i)) {
        e.run(s, tx);
    }
}

/// The command with id `id`.
pub fn by_id(id: &str) -> Option<&'static Entry> {
    entries().iter().find(|e| e.action.is_some() && e.id == id)
}

/// The entry standing for a tool id.
pub fn tool(id: &str) -> Option<&'static Entry> {
    entries().iter().find(|e| e.tool.is_some_and(|(t, _)| t == id))
}
