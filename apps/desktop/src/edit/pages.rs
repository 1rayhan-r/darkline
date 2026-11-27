//! The page sidebar: thumbnails, rendered small and lazily (only rows on screen and a few
//! around them, under the renderer's shared budget), with selection, drag to reorder, the
//! page actions, and PDFs dropped in to insert their pages.

use super::icons;
use crate::app::App;
use crate::tiles::Shown;
use reader_core::{Document, Size, TileJob, TileKey};
use rune::{Color, Drag, El, GrowthSpec, Phase, Pixels, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, Kit};

/// A thumbnail row's height, and the box a thumbnail fits in.
pub const ROW_H: f32 = 196.0;
const BOX: (f32, f32) = (200.0, 160.0);
/// Rows rendered beyond those on screen, each way.
const MARGIN: usize = 4;

fn fit(sz: Size) -> f32 {
    (BOX.0 / sz.w.max(1.0)).min(BOX.1 / sz.h.max(1.0))
}

fn thumb_key(doc: u64, page: usize, sz: Size, scale: f32) -> TileKey {
    TileKey::preview(doc, page, fit(sz) * scale)
}

/// Whether the page sidebar is showing.
pub fn open(s: &App) -> bool {
    s.sidebar && s.tab().is_some_and(|t| t.doc.is_some() && (s.edit.panel == super::Panel::Pages || t.outline.is_empty()))
}

fn wanted(s: &App) -> std::ops::Range<usize> {
    let n = s.tab().map_or(0, |t| t.layout.len());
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
        if let Some(&sz) = tab.layout.sizes.get(i) {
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
    let keys: Vec<TileKey> = range.clone().filter_map(|i| tab.layout.sizes.get(i).map(|&sz| thumb_key(id, i, sz, s.scale))).collect();
    let before = s.edit.thumbs.len();
    s.edit.thumbs.retain(|k, _| k.doc == id && range.contains(&(k.page as usize)) && keys.contains(k));
    let mut changed = s.edit.thumbs.len() != before;
    for k in keys {
        if s.edit.thumbs.contains_key(&k) {
            continue;
        }
        let Some(t) = s.renderer.get(&k) else { continue };
        let solid = t.solid.map_or(Color::WHITE, |[r, g, b, a]| Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: a as f32 / 255.0 });
        let px = t.solid.is_none().then(|| {
            let px = Pixels::new();
            px.set(t.bitmap.width, t.bitmap.height, t.bitmap.data.clone());
            px
        });
        s.edit.thumbs.insert(k, Shown { px, solid, provisional: false, x: 0, y: 0, w: t.bitmap.width, h: t.bitmap.height });
        changed = true;
    }
    changed
}

fn on_drag(s: &mut App, i: usize, d: &mut Drag) {
    let mods = s.edit.mods;
    if d.phase == Phase::Up
        && let Some(to) = s.edit.drag.take()
    {
        super::move_to(s, to);
        return;
    }
    let Some(tab) = s.tab_mut() else { return };
    let n = tab.layout.len();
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
                s.go_to_page(i, None);
            }
        }
    }
}

fn action(icon: &'static rune::Icon, help: String, enabled: bool) -> IconButton {
    IconButton::new(icon).variant(IconButtonVariant::Ghost).control_size(ControlSize::Regular).label(help.clone()).help(help).disabled(!enabled)
}

/// The panel: page actions over the thumbnail list.
pub fn panel(s: &App, k: &Kit, dark: bool) -> El {
    let Some(tab) = s.tab() else { return el() };
    let n = tab.layout.len();
    let picked = tab.edit.selected.len();
    let actions = row()
        .key("page-actions")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(2.0)
        .items_center()
        .child(action(&icons::ROTATE_LEFT, "Rotate left".into(), true).on_press(|s: &mut App| super::rotate(s, -90)).build(k).key("rotate-left"))
        .child(action(&icons::ROTATE_RIGHT, "Rotate right".into(), true).on_press(|s: &mut App| super::rotate(s, 90)).build(k).key("rotate-right"))
        .child(action(&icons::DUPLICATE, "Duplicate".into(), true).on_press(|s: &mut App| super::duplicate(s)).build(k).key("duplicate"))
        .child(action(&icons::TRASH, "Delete".into(), picked < n).on_press(|s: &mut App| super::delete(s)).build(k).key("delete"))
        .child(el().grow(1.0))
        .child(action(&icons::INSERT, "Insert pages from a file…".into(), true).on_press_tx(|s: &mut App, tx: &mut Tx| super::insert_dialog(s, tx)).build(k).key("insert"))
        .child(action(&icons::EXTRACT, "Extract pages to a file…".into(), true).on_press_tx(|s: &mut App, tx: &mut Tx| super::extract_dialog(s, tx)).build(k).key("extract"));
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
        .w_full()
        .grow(1.0)
        .scroll(ScrollSpec::default())
        // Dropped below the last page: at the end.
        .on_drop_files(|s: &mut App, files: &[std::path::PathBuf], _tx: &mut Tx| {
            s.edit.drop_at = None;
            super::insert_files(s, files, usize::MAX);
        })
        .accepts_extensions(&["pdf"])
        .child(rows);
    let mut panel = col().key("pages").w_full().grow(1.0).child(actions);
    if let Some(e) = &s.edit.error {
        panel = panel.child(text(e.clone()).font(k.ty.ui).color(k.c.text_muted).wrap().w_full().px(12.0).py(4.0).key("edit-error"));
    }
    panel.child(list)
}

fn thumb(s: &App, i: usize, dark: bool) -> El {
    let k = Kit::neutral(dark);
    let Some(tab) = s.tab() else { return el() };
    let Some(&sz) = tab.layout.sizes.get(i) else { return el() };
    let f = fit(sz);
    let (w, h) = (sz.w * f, sz.h * f);
    let selected = tab.edit.selected.contains(&i);
    let here = tab.vis.current == i;
    let mut page = el().key("thumb").size(w, h).fill(Color::WHITE).shadow(1.0, 2.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 0.18 });
    if let Some(doc) = &tab.doc
        && let Some(sh) = s.edit.thumbs.get(&thumb_key(doc.id(), i, sz, s.scale))
    {
        page = match &sh.px {
            Some(px) => page.pixels(px),
            None => page.fill(sh.solid),
        };
    }
    let ring = el().padding(3.0).radius(4.0).child(page);
    let ring = if selected { ring.border(2.0, k.c.border_focus) } else { ring.border(2.0, Color { a: 0.0, ..k.c.border_focus }) };
    let mark = s.edit.drag.or(s.edit.drop_at);
    let line = |show: bool| el().w_full().h(2.0).fill(if show { k.c.border_focus } else { Color { a: 0.0, ..k.c.border_focus } });
    col()
        .key(format!("p{i}"))
        .w_full()
        .h(ROW_H)
        .items_center()
        .child(line(mark == Some(i) && i == 0))
        .child(el().grow(1.0))
        .child(ring)
        .child(el().h(4.0))
        .child(text((i + 1).to_string()).font(k.ty.ui).color(if here { k.c.text_base } else { k.c.text_muted }))
        .child(el().grow(1.0))
        .child(line(mark == Some(i + 1)))
        .on_drag(move |s: &mut App, d: &mut Drag, _tx: &mut Tx| on_drag(s, i, d))
        // A PDF dropped on a page goes after it.
        .on_drop_files(move |s: &mut App, files: &[std::path::PathBuf], _tx: &mut Tx| {
            s.edit.drop_at = None;
            super::insert_files(s, files, i + 1);
        })
        .accepts_extensions(&["pdf"])
        .on_drop_hover(move |s: &mut App, over: bool, _tx: &mut Tx| {
            if over {
                s.edit.drop_at = Some(i + 1);
            } else if s.edit.drop_at == Some(i + 1) {
                s.edit.drop_at = None;
            }
        })
}
