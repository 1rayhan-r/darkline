//! The page sidebar: thumbnails, rendered small and lazily (only rows on screen and a few
//! around them, under the renderer's shared budget), with selection (by pointer, and by keyboard
//! on a focused thumbnail: `on_key`), drag to reorder, the page menu, and PDFs dropped in to
//! insert their pages. Selected pages get a strip beside the sidebar: Rotate, Extract, Delete and
//! ⋯ (the page menu).

use reader_i18n::t;
use crate::app::App;
use crate::tiles::Shown;
use reader_core::{Document, Size, TileJob, TileKey};
use rune::{Color, Drag, El, GrowthSpec, Key, KeyEvent, Phase, Pixels, PointerPress, PopupItem, PopupMenu, ScrollSpec, Tx, col, el, text};
use rune_kit::Kit;

/// A thumbnail row's height, and the box a thumbnail fits in.
pub const ROW_H: f32 = 196.0;

/// Where files dragged over page `i`'s row at height `y` (row points) go: images between pages
/// (before page `i` above its middle, after it below), PDFs after the page, as they always have.
fn gap(i: usize, y: Option<f32>, paths: Option<&[std::path::PathBuf]>) -> usize {
    let images = paths.is_none_or(|p| p.iter().any(|f| super::image_pages::is_image(f)));
    if images && y.is_some_and(|y| y < ROW_H / 2.0) { i } else { i + 1 }
}

/// Files dropped in the sidebar: images as new pages at `images_at`, PDFs' pages at `pdfs_at`.
fn dropped(s: &mut App, files: &[std::path::PathBuf], images_at: usize, pdfs_at: usize) {
    s.edit.drop_at = None;
    s.edit.drop_row = None;
    let (images, pdfs): (Vec<std::path::PathBuf>, Vec<std::path::PathBuf>) = files.iter().cloned().partition(|f| super::image_pages::is_image(f));
    if !images.is_empty() {
        super::image_pages::insert(s, &images, images_at);
    }
    if !pdfs.is_empty() {
        let shift = if images_at <= pdfs_at { images.len() } else { 0 };
        super::insert_files(s, &pdfs, pdfs_at.saturating_add(shift));
    }
}

/// Following a drag: the line goes where the files would.
fn hover(s: &mut App, row: usize, at: Option<usize>) {
    match at {
        Some(at) => {
            s.edit.drop_at = Some(at);
            s.edit.drop_row = Some(row);
        }
        // Left by this row: only its own line goes (the next row may have drawn its own).
        None if s.edit.drop_row == Some(row) => {
            s.edit.drop_at = None;
            s.edit.drop_row = None;
        }
        None => {}
    }
}

fn takes(p: &std::path::Path) -> bool {
    super::image_pages::is_pdf(p) || super::image_pages::is_image(p)
}
/// No wider than 160 pt, so the render (about 320 px at 2x) stays sharp.
const BOX: (f32, f32) = (160.0, 160.0);
/// Rows rendered beyond those on screen, each way.
const MARGIN: usize = 4;

fn fit(sz: Size) -> f32 {
    (BOX.0 / sz.w.max(1.0)).min(BOX.1 / sz.h.max(1.0))
}

/// A thumbnail is its own small render (at most 320 pixels on its long side on a 2x display), not
/// the viewer's 640-pixel preview: a quarter of the pixels to render and keep.
fn thumb_key(doc: u64, page: usize, sz: Size, scale: f32) -> TileKey {
    TileKey::preview(doc, page, fit(sz) * scale)
}

/// Whether the page sidebar is showing.
pub fn open(s: &App) -> bool {
    s.sidebar && s.tab().is_some_and(|t| t.doc.is_some()) && !super::shows_outline(s)
}

fn wanted(s: &App) -> std::ops::Range<usize> {
    let n = s.tab().map_or(0, |t| t.view.layout.len());
    s.edit.rows.start.saturating_sub(MARGIN).min(n)..(s.edit.rows.end + MARGIN).min(n)
}

/// Thumbnails to render (after the view's own work).
pub fn jobs(s: &App, doc: &Document, out: &mut Vec<TileJob>) {
    if !open(s) {
        return;
    }
    let Some(tab) = s.tab() else { return };
    let (rows, more) = (s.edit.rows.clone(), wanted(s));
    for i in rows.clone().chain(more.filter(|i| !rows.contains(i))) {
        if let Some(&sz) = tab.view.layout.sizes.get(i) {
            out.push(TileJob { doc: doc.clone(), key: thumb_key(doc.id(), i, sz, s.scale) });
        }
    }
}

/// Turn landed thumbnails into pixels; drop those scrolled far away or of other documents.
pub fn sync(s: &mut App, doc: &Document) -> bool {
    if !open(s) {
        let had = !s.edit.thumbs.is_empty();
        s.edit.thumbs.clear();
        return had;
    }
    let Some(tab) = s.tabs.get(s.active) else { return false };
    let id = doc.id();
    let range = wanted(s);
    let keys: Vec<TileKey> = range.clone().filter_map(|i| tab.view.layout.sizes.get(i).map(|&sz| thumb_key(id, i, sz, s.scale))).collect();
    let before = s.edit.thumbs.len();
    s.edit.thumbs.retain(|k, _| k.doc == id && range.contains(&(k.page as usize)) && keys.contains(k));
    let mut changed = s.edit.thumbs.len() != before;
    for k in keys {
        // Kept from before an edit changed the page: replaced once the new one lands.
        if s.edit.thumbs.get(&k).is_some_and(|t| !t.provisional) {
            continue;
        }
        let Some(t) = s.renderer.get(&k) else { continue };
        let solid = t.solid.map_or(Color::WHITE, |[r, g, b, a]| Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: a as f32 / 255.0 });
        let px = t.solid.is_none().then(|| {
            let px = Pixels::new();
            px.set(t.bitmap.width, t.bitmap.height, t.bitmap.data.clone());
            px
        });
        s.edit.thumbs.insert(k, Shown { px, solid, provisional: false, x: 0, y: 0, w: t.bitmap.width, h: t.bitmap.height, lent: None });
        changed = true;
    }
    changed
}

/// A page picked in the grid, as a press on its thumbnail picks it: alone, or ⌘ to add or take
/// away, ⇧ for the run from the last one. It becomes the grid's current page.
pub fn pick(s: &mut App, i: usize, mods: rune::Mods) {
    let Some(tab) = s.tab_mut() else { return };
    let sel = &mut tab.edit.selected;
    if mods.cmd {
        if !sel.remove(&i) {
            sel.insert(i);
        }
        tab.edit.anchor = Some(i);
    } else if mods.shift {
        let a = tab.edit.anchor.unwrap_or(i);
        *sel = (a.min(i)..=a.max(i)).collect();
    } else {
        *sel = [i].into();
        tab.edit.anchor = Some(i);
    }
    tab.view.current = Some(i);
    // The ring, the thumbnails' and the page field follow at once.
    tab.view.vis.current = i;
}

/// Click selects (and shows the page), ⌘-click and ⇧-click add; a drag moves the selected pages.
fn on_drag(s: &mut App, i: usize, d: &mut Drag, mods: rune::Mods) {
    // The keys held at the press decide, whatever is held at the release.
    let mods = if d.phase == Phase::Down {
        s.edit.press = mods;
        mods
    } else {
        s.edit.press
    };
    if d.phase == Phase::Up
        && let Some(to) = s.edit.drag.take()
    {
        super::move_to(s, to);
        return;
    }
    let Some(tab) = s.tab_mut() else { return };
    let n = tab.view.layout.len();
    let sel = &mut tab.edit.selected;
    match d.phase {
        Phase::Down => {
            if mods.cmd {
                if !sel.remove(&i) {
                    sel.insert(i);
                }
                tab.edit.anchor = Some(i);
            } else if mods.shift {
                let a = tab.edit.anchor.unwrap_or(i);
                *sel = (a.min(i)..=a.max(i)).collect();
            } else if !sel.contains(&i) {
                *sel = [i].into();
                tab.edit.anchor = Some(i);
            }
            s.edit.drag = None;
            s.edit.drop_at = None;
        }
        Phase::Move => {
            if d.dy.abs() > 6.0 && !mods.cmd && !mods.shift {
                // The pointer in the pressed row's points: the gap nearest it.
                let to = (i as f32 + d.y / ROW_H).round().clamp(0.0, n as f32) as usize;
                s.edit.drag = Some(to);
            }
        }
        Phase::Up => {
            if !mods.cmd && !mods.shift {
                tab.edit.selected = [i].into();
                tab.edit.anchor = Some(i);
                crate::nav::jump(s, |s| s.go_to_page(i, None));
            }
        }
    }
}

/// Keys on a focused thumbnail (`i`): ↑ and ↓ move the selection to the page before or after (⇧
/// extends it from where it started), Space and Return go to the page, Delete and Backspace remove
/// the selected pages (one undo step), Esc clears the selection. The focus follows, kept in view.
/// ⌘A (Ctrl+A) selects every page, here and through Select All while the list has the keyboard.
fn on_key(s: &mut App, i: usize, e: &KeyEvent, tx: &mut Tx) -> bool {
    let n = s.tab().map_or(0, |t| t.view.layout.len());
    let plain = !(e.mods.cmd || e.mods.ctrl || e.mods.alt);
    match &e.key {
        _ if crate::shortcuts::matches(&"mod+a".parse().expect("a valid shortcut"), e) => {
            let Some(tab) = s.tab_mut() else { return false };
            tab.edit.selected = (0..n).collect();
        }
        Key::Up | Key::Down if plain && n > 0 => {
            let to = if e.key == Key::Up { i.saturating_sub(1) } else { (i + 1).min(n - 1) };
            let Some(tab) = s.tab_mut() else { return false };
            if e.mods.shift {
                let a = tab.edit.anchor.unwrap_or(i);
                tab.edit.selected = (a.min(to)..=a.max(to)).collect();
                tab.edit.anchor = Some(a);
            } else {
                tab.edit.selected = [to].into();
                tab.edit.anchor = Some(to);
            }
            reveal(tx, to);
        }
        Key::Enter if plain && !e.mods.shift => crate::nav::jump(s, |s| s.go_to_page(i, None)),
        Key::Text(t) if t == " " && plain && !e.mods.shift => crate::nav::jump(s, |s| s.go_to_page(i, None)),
        Key::Backspace | Key::Delete if plain => {
            if let Some(tab) = s.tab_mut()
                && tab.edit.selected.is_empty()
            {
                tab.edit.selected = [i].into();
            }
            super::delete(s);
            // The keyboard stays on the pages, at the one selected after.
            if let Some(&at) = s.tab().and_then(|t| t.edit.selected.first()) {
                reveal(tx, at);
            }
        }
        Key::Escape if plain => {
            let Some(tab) = s.tab_mut() else { return false };
            tab.edit.selected.clear();
        }
        _ => return false,
    }
    true
}

/// Thumbnail `i` scrolled into view, with the keyboard on it.
fn reveal(tx: &mut Tx, i: usize) {
    let key = format!("p{i}");
    tx.scroll_into_view(key.clone());
    tx.focus_when_shown(key, true);
}

/// The thumbnails' right-click menu, for the selection (the page clicked joins it, or becomes
/// it when it wasn't selected), and the page strip's ⋯.
fn page_menu(s: &mut App, i: usize, at: impl Into<rune::PopupAnchor>, tx: &mut Tx) {
    let Some(tab) = s.tab_mut() else { return };
    if !tab.edit.selected.contains(&i) {
        tab.edit.selected = [i].into();
        tab.edit.anchor = Some(i);
    }
    let all = tab.edit.selected.len() >= tab.view.layout.len();
    let several = tab.edit.selected.len() >= 2;
    let keys = |k: &str| k.parse().expect("a valid shortcut");
    let menu = PopupMenu::new()
        .item(PopupItem::new("left", t::rotate_left()).key_equivalent(keys("mod+l")))
        .item(PopupItem::new("right", t::rotate_right()).key_equivalent(keys("mod+r")))
        .separator()
        .item(PopupItem::new("duplicate", t::pages_duplicate()))
        .separator()
        .item(PopupItem::new("blank", t::insert_blank_page()))
        .item(PopupItem::new("insert", t::insert_from_file()))
        .item(PopupItem::new("scan", t::scan_insert()))
        .item(PopupItem::new("rescan", t::pages_rescan()))
        .item(PopupItem::new("extract", t::pages_extract()))
        .separator()
        .item(PopupItem::new("interleave", t::pages_interleave()).enabled(several))
        .item(PopupItem::new("interleave-reversed", t::pages_interleave_reversed()).enabled(several))
        .item(PopupItem::new("deinterleave", t::pages_deinterleave()).enabled(several))
        .separator()
        .item(PopupItem::new("stamp", t::stamp()))
        .item(PopupItem::new("number", t::number_pages()))
        // Destructive items last, after a separator (DESIGN.md).
        .separator()
        .item(PopupItem::new("delete", t::pages_delete()).enabled(!all));
    tx.popup_menu(menu, at, move |s: &mut App, picked, tx: &mut Tx| match picked {
        Some("left") => super::rotate(s, -90),
        Some("right") => super::rotate(s, 90),
        Some("duplicate") => super::duplicate(s),
        Some("delete") => super::delete(s),
        Some("blank") => super::insert_blank(s),
        Some("insert") => super::insert_dialog(s, tx),
        Some("scan") => crate::scan::insert(s, tx),
        Some("rescan") => crate::scan::rescan(s, i, tx),
        Some("interleave") => crate::scan::interleave(s, crate::scan::Order::Interleave),
        Some("interleave-reversed") => crate::scan::interleave(s, crate::scan::Order::BacksReversed),
        Some("deinterleave") => crate::scan::interleave(s, crate::scan::Order::Deinterleave),
        Some("extract") => super::extract_dialog(s, tx),
        Some("stamp") => super::stamps::open(s, super::stamps::Kind::Stamp),
        Some("number") => super::stamps::open(s, super::stamps::Kind::Number),
        _ => {}
    });
}

/// The pages selected in the sidebar or the grid: their strip, at the top left of the pages
/// (beside the sidebar), with how many, Rotate, Extract, Delete and ⋯.
pub fn strip(s: &App, k: &Kit) -> Option<El> {
    let tab = s.tab()?;
    let n = tab.edit.selected.len();
    if n == 0 || !(open(s) || crate::arrange::grid(s)) || s.custom.open {
        return None;
    }
    use crate::edit::markup::strip_button as b;
    let first = tab.edit.selected.first().copied().unwrap_or(0);
    let all = n >= tab.view.layout.len();
    let items = vec![
        text(t::pages_selected(n as u64)).font(k.ty.small.features(crate::chrome::TNUM)).color(k.c.text_muted).px(8.0),
        crate::edit::markup::strip_rule(k),
        b(k, Some(&rune_theme_opencode::icons::OUTLINE_ROTATE_CLOCKWISE), t::rotate(), false).help(t::rotate_right()).shortcut(crate::shortcuts::label("rotate-right")).on_press(|s: &mut App| super::rotate(s, 90)).build(k).key("pages-rotate").preserve_focus_on_press(true),
        b(k, Some(&crate::tools::EXTRACT), t::pages_extract(), false).on_press_tx(super::extract_dialog).build(k).key("pages-extract").preserve_focus_on_press(true),
    ]
    .into_iter()
    // Not every page: a document keeps one (DESIGN.md: say why, rather than grey it; ⋯ has the rest).
    .chain((!all).then(|| b(k, Some(&rune_theme_opencode::icons::TRASH), t::pages_delete(), true).on_press(super::delete).build(k).key("pages-delete").preserve_focus_on_press(true)))
    .chain([
        crate::edit::markup::strip_rule(k),
        rune_kit::IconButton::new(&rune_theme_opencode::icons::OUTLINE_DOTS)
            .variant(rune_kit::IconButtonVariant::GhostMuted)
            .control_size(rune_kit::ControlSize::Large)
            .help(t::more())
            .on_press_tx(move |s: &mut App, tx: &mut Tx| page_menu(s, first, "pages-more", tx))
            .build(k)
            .key("pages-more")
            .preserve_focus_on_press(true),
    ])
    .collect();
    Some(rune::row().key("pages-strip-at").pin(Some(crate::chrome::INSET), Some(crate::chrome::INSET), None, None).child(crate::edit::markup::strip("pages-strip", k, items)))
}

/// The thumbnails, with why the last edit or save failed above them.
pub fn panel(s: &App, k: &Kit, dark: bool) -> El {
    let Some(tab) = s.tab() else { return el() };
    let n = tab.view.layout.len();
    let rows = col()
        .key("thumb-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(n, ROW_H, |_: &App, i| format!("p{i}").into(), move |s: &App, i| thumb(s, i, dark))
        .on_visible_rows(|s: &mut App, r| {
            if r == s.edit.rows {
                return false;
            }
            s.edit.rows = r;
            crate::tiles::sync(s);
            true
        });
    let list = col()
        .key("thumbs")
        .role("list")
        .label(t::pages())
        // One Tab stop: the thumbnail selected (or the page in view); the rows' own keys move it.
        .focus_group()
        .on_focus_within_change(|s: &mut App, within: bool, _: &mut Tx| s.edit.pages_focused = within)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        // Dropped below the last page: at the end.
        .on_drop_files(|s: &mut App, files: &[std::path::PathBuf], _tx: &mut Tx| dropped(s, files, usize::MAX, usize::MAX))
        .on_drop_hover(move |s: &mut App, over: bool, _tx: &mut Tx| hover(s, usize::MAX, over.then_some(n)))
        .accepts_files(takes)
        .child(rows);
    let mut panel = col().key("pages").w_full().grow(1.0).min_h(0.0);
    if let Some(e) = &s.edit.error {
        panel = panel.child(text(e.clone()).font(k.ty.small).color(k.c.text_muted).wrap().w_full().px(12.0).py(6.0).key("edit-error"));
    }
    panel.child(list)
}

fn thumb(s: &App, i: usize, dark: bool) -> El {
    let k = crate::chrome::kit(dark);
    let c = &k.c;
    let Some(tab) = s.tab() else { return el() };
    let Some(&sz) = tab.view.layout.sizes.get(i) else { return el() };
    let f = fit(sz);
    let (w, h) = (sz.w * f, sz.h * f);
    let mut page = el().key("thumb").size(w, h).fill(Color::WHITE);
    if let Some(doc) = &tab.doc
        && let Some(sh) = s.edit.thumbs.get(&thumb_key(doc.id(), i, sz, s.scale))
    {
        page = match &sh.px {
            Some(px) => page.pixels(px),
            None => page.fill(sh.solid),
        };
    }
    // The current page ringed in the focus colour; the page sits on it, raised like the pages.
    let ring = if tab.view.vis.current == i { c.border_focus } else { Color { a: 0.0, ..c.border_focus } };
    let page = el().padding(2.0).radius(4.0).border(2.0, ring).child(k.elevate(page, &k.elevation.raised));
    let mark = s.edit.drag.or(s.edit.drop_at);
    let line = |show: bool| el().w_full().h(2.0).fill(if show { c.border_focus } else { Color { a: 0.0, ..c.border_focus } });
    let stop = tab.edit.anchor.filter(|a| tab.edit.selected.contains(a)).unwrap_or(tab.view.vis.current) == i;
    let mut r = col()
        .key(format!("p{i}"))
        .role("listitem")
        .label(t::page_n(i + 1))
        .focusable(true)
        .focus_selected(stop)
        .focus_ring(2.0, -2.0, c.border_focus)
        .focus_ring_radius(6.0)
        .on_key(move |s: &mut App, e: &KeyEvent, tx: &mut Tx| on_key(s, i, e, tx))
        .w_full()
        .h(ROW_H)
        .items_center()
        .child(line(mark == Some(i) && i == 0))
        .child(el().grow(1.0))
        .child(page)
        .child(el().h(4.0))
        .child(text((i + 1).to_string()).font(k.ty.small.features(crate::chrome::TNUM)).color(if tab.view.vis.current == i { c.text_base } else { c.text_muted }))
        .child(el().grow(1.0))
        .child(line(mark == Some(i + 1)))
        .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| on_drag(s, i, d, tx.mods()))
        .on_secondary_press(move |s: &mut App, p: PointerPress, tx: &mut Tx| page_menu(s, i, p, tx))
        // A PDF dropped on a page goes after it; images go between pages, where they're dropped.
        .on_drop_files(move |s: &mut App, files: &[std::path::PathBuf], tx: &mut Tx| {
            let at = gap(i, tx.drop_point().map(|p| p.y), Some(files));
            dropped(s, files, at, i + 1);
        })
        .accepts_files(takes)
        .on_drop_hover(move |s: &mut App, over: bool, tx: &mut Tx| {
            let at = over.then(|| gap(i, tx.drop_point().map(|p| p.y), tx.drag_paths()));
            hover(s, i, at);
        })
        .on_drop_move(move |s: &mut App, p: rune::PointerEvent, tx: &mut Tx| hover(s, i, Some(gap(i, Some(p.y), tx.drag_paths()))));
    if tab.edit.selected.contains(&i) {
        r = r.fill(c.pressed);
    }
    r
}
