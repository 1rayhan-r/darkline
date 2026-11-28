//! The outline in the sidebar, edited: add a bookmark for the view (⌘D, or the list's +),
//! rename one in place (double-click or Return), delete it (⌫), drag rows to reorder and nest
//! them, Tab and Shift-Tab to indent and outdent, point one at the view, and generate an
//! outline from the headings, shown for review before it replaces the document's. Each change
//! is one `Op::SetOutline` of the whole tree (reader-ops' outline, as the CLI's), so undo and
//! redo take it back like any edit.

use reader_i18n::t;
use crate::app::App;
use crate::tab::OutlineRow;
use reader_core::outline::{GenerateFrom, Generated, OutlineSource};
use reader_ops::edit::Op;
use reader_ops::edit::outline::{self, Entry, Target, View};
use rune::{Key, KeyEvent, TextEdit, Tx};
use rune_kit::{Reorder, ReorderLanding};
use std::sync::mpsc::{Receiver, channel};

pub struct State {
    /// Rows being dragged.
    pub reorder: Reorder,
    /// The row picked, by its place in the list (the tab's outline rows).
    pub selected: Option<usize>,
    /// The row being renamed, and what is typed.
    pub renaming: Option<usize>,
    pub name: TextEdit,
    /// A generated outline waiting to be used or dropped.
    pub preview: Option<Preview>,
    /// Generating: the tab, and where the result arrives.
    job: Option<Job>,
    /// The outline's filter: what's typed, and the tab it's open for.
    pub filter: TextEdit,
    pub filter_tab: Option<u64>,
}

/// Generating: the tab, where the result arrives, and the source asked for.
type Job = (u64, Receiver<Result<Generated, String>>, GenerateFrom);

impl Default for State {
    fn default() -> Self {
        State {
            reorder: Reorder::new().landing(ReorderLanding::HalfRow),
            selected: None,
            renaming: None,
            name: TextEdit::default(),
            preview: None,
            job: None,
            filter: TextEdit::default(),
            filter_tab: None,
        }
    }
}

pub struct Preview {
    pub tab: u64,
    pub items: Vec<Entry>,
    pub rows: Vec<OutlineRow>,
    pub source: OutlineSource,
}

/// The active tab's preview, when it has one.
pub fn preview(s: &App) -> Option<&Preview> {
    s.edit.ol.preview.as_ref().filter(|p| s.tab().is_some_and(|t| t.id == p.tab))
}

pub fn generating(s: &App) -> bool {
    s.edit.ol.job.as_ref().is_some_and(|(t, ..)| s.tab().is_some_and(|tab| tab.id == *t))
}

/// The outline as entries, row for row as the sidebar lists it. An edit writes the tree, so it
/// takes the sidebar's folding as each entry's open state; until then the file's own `/Count`
/// signs stay as they were (folding alone is a view state, never written).
fn entries(s: &mut App) -> Option<Vec<Entry>> {
    let open = s.tab()?.ov.open.clone();
    let rows = s.tab()?.outline.len();
    let ed = super::editor(s)?;
    let mut items = outline::read(&ed.doc);
    if outline::flatten(&items).len() != rows {
        s.edit.error = Some(t::outline_still_reading().into());
        return None;
    }
    fn fold(items: &mut [Entry], open: &[bool], r: &mut usize) {
        for e in items {
            if let Some(&o) = open.get(*r) {
                e.open = o;
            }
            *r += 1;
            fold(&mut e.children, open, r);
        }
    }
    fold(&mut items, &open, &mut 0);
    Some(items)
}

fn commit(s: &mut App, items: Vec<Entry>, select: Option<usize>) {
    s.edit.ol.renaming = None;
    if s.trace {
        let titles: Vec<&str> = outline::flatten(&items).iter().take(4).map(|(_, e)| e.title.as_str()).collect();
        eprintln!("trace: {:>7.1} ms outline set: {} entries, {titles:?}…", crate::app::process_ms(), outline::flatten(&items).len());
    }
    if super::apply(s, Op::SetOutline { items }).is_some() {
        s.edit.ol.selected = select;
    }
}

/// The view's page and top (page space), as a bookmark takes it.
fn view(s: &App) -> Option<(usize, f32)> {
    let tab = s.tab()?;
    let l = &tab.view.layout;
    if l.len() == 0 {
        return None;
    }
    // `Tab::go_to` puts a top 24 points under the window's top.
    let y = tab.view.scroll[1] + 24.0;
    let p = l.page_at(y);
    let top = ((y - l.tops[p]) / l.zoom).clamp(0.0, l.sizes[p].h);
    Some((p, (top * 100.0).round() / 100.0))
}

fn title_for(s: &App, page: usize, top: f32) -> String {
    let squash = |t: &str| {
        let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut cut: String = t.chars().take(120).collect();
        if cut.len() < t.len() {
            cut.push('…');
        }
        cut
    };
    let Some(tab) = s.tab() else { return t::page_n(page + 1) };
    let doc = tab.doc.as_ref();
    if let (Some(doc), Some(sel)) = (doc, tab.view.selection)
        && !sel.is_empty()
        && let Ok(t) = doc.selection_text(&sel)
        && !t.trim().is_empty()
    {
        return squash(&t);
    }
    let height = s.viewport[1] / tab.view.layout.zoom.max(0.01);
    doc.and_then(|d| reader_core::outline::heading_near(d, page, top, height)).map(|t| squash(&t)).unwrap_or_else(|| t::page_n(page + 1))
}

/// Add a bookmark for the view, among the others in page order, and rename it.
pub fn add(s: &mut App) {
    let Some((page, top)) = view(s) else { return };
    let title = title_for(s, page, top);
    let Some(mut items) = entries(s) else { return };
    let at = outline::flatten(&items).iter().rposition(|(_, e)| e.target.page().is_some_and(|p| (p, e.target.top().unwrap_or(0.0)) <= (page, top as f64))).map_or(0, |i| i + 1);
    let e = Entry { title: title.clone(), target: Target::Page(View { page, left: None, top: Some(top as f64), zoom: None }), ..Default::default() };
    outline::insert(&mut items, at, e);
    commit(s, items, Some(at));
    if s.edit.ol.selected == Some(at) {
        crate::edit::show_panel(s, crate::edit::Panel::Outline);
        rename(s, at);
    }
}

/// The picked row, or the one the reader is in.
pub fn target(s: &App) -> Option<usize> {
    let tab = s.tab()?;
    s.edit.ol.selected.filter(|i| *i < tab.outline.len()).or_else(|| {
        let current = tab.view.vis.current;
        tab.outline.iter().rposition(|o| o.page.is_some_and(|p| p <= current))
    })
}

pub fn rename(s: &mut App, i: usize) {
    let Some(title) = s.tab().and_then(|t| t.outline.get(i)).map(|r| r.title.clone()) else { return };
    let mut t = TextEdit::new(title.clone());
    t.set_selection(0, title.len());
    t.focused = true;
    s.edit.ol.name = t;
    s.edit.ol.renaming = Some(i);
    s.edit.ol.selected = Some(i);
    s.mark_dirty();
}

pub fn rename_commit(s: &mut App) {
    let Some(i) = s.edit.ol.renaming.take() else { return };
    let name = s.edit.ol.name.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some(mut items) = entries(s) else { return };
    let Some(e) = outline::path(&items, i).and_then(|p| outline::at_mut(&mut items, &p)) else { return };
    if name.is_empty() || name == e.title {
        s.mark_dirty();
        return;
    }
    e.title = name;
    commit(s, items, Some(i));
}

pub fn rename_cancel(s: &mut App) {
    s.edit.ol.renaming = None;
    s.mark_dirty();
}

pub fn delete(s: &mut App) {
    let Some(i) = target(s) else { return };
    let Some(mut items) = entries(s) else { return };
    if outline::remove(&mut items, i).is_some() {
        let n = outline::flatten(&items).len();
        commit(s, items, (n > 0).then(|| i.min(n - 1)));
    }
}

pub fn indent(s: &mut App) {
    let Some(i) = target(s) else { return };
    let Some(mut items) = entries(s) else { return };
    if outline::indent(&mut items, i) {
        commit(s, items, Some(i));
    }
}

pub fn outdent(s: &mut App) {
    let Some(i) = target(s) else { return };
    let Some(mut items) = entries(s) else { return };
    if outline::outdent(&mut items, i) {
        commit(s, items, Some(i));
    }
}

/// A drag's drop, in listed rows (folded entries hide theirs): listed row `from` and its
/// children land where listed row `to` was, below it when moving down.
pub fn drop_row(s: &mut App, from: usize, to: usize) {
    let Some(t) = s.tab() else { return };
    let (shown, rows) = (&t.ov.shown, &t.outline);
    let at = |i: usize| shown.get(i).map(|&r| r as usize);
    let Some(f) = at(from) else { return };
    let under = shown[from + 1..].iter().take_while(|&&r| rows[r as usize].depth > rows[f].depth).count();
    if to > from && to <= from + under {
        return;
    }
    let (above, below) = if to > from { (at(to), at(to + 1)) } else { (to.checked_sub(1).and_then(at), at(to)) };
    let Some(mut items) = entries(s) else { return };
    if let Some(r) = outline::move_between(&mut items, f, above, below) {
        commit(s, items, Some(r));
    }
}

/// Point the picked bookmark at the view.
pub fn retarget(s: &mut App) {
    let (Some(i), Some((page, top))) = (target(s), view(s)) else { return };
    let Some(mut items) = entries(s) else { return };
    let Some(e) = outline::path(&items, i).and_then(|p| outline::at_mut(&mut items, &p)) else { return };
    e.target = Target::Page(View { page, left: None, top: Some(top as f64), zoom: None });
    commit(s, items, Some(i));
}

/// Make an outline, from the contents pages' links when they're clearly there, else the
/// headings, off the main thread; it shows for review (`accept`).
pub fn generate(s: &mut App) {
    generate_from(s, GenerateFrom::Auto);
}

/// The preview's other source: the headings for an outline made from the contents pages, and
/// the other way round.
pub fn generate_other(s: &mut App) {
    let from = if preview(s).is_some_and(|p| p.source == OutlineSource::Toc) { GenerateFrom::Headings } else { GenerateFrom::Toc };
    generate_from(s, from);
}

pub fn generate_from(s: &mut App, from: GenerateFrom) {
    let Some(tab) = s.tab() else { return };
    let (Some(doc), id) = (tab.doc.clone(), tab.id) else { return };
    let (tx, rx) = channel();
    s.edit.ol.job = Some((id, rx, from));
    s.edit.ol.preview = None;
    let waker = s.waker.clone();
    std::thread::spawn(move || {
        let r = doc.generate_outline(from, &reader_core::CancelToken::new()).map_err(|e| e.to_string());
        let _ = tx.send(r);
        if let Some(w) = waker {
            w();
        }
    });
    crate::edit::show_panel(s, crate::edit::Panel::Outline);
}

/// A generated outline arrived: true when the view changed.
pub fn poll(s: &mut App) -> bool {
    let Some((tab, rx, from)) = &s.edit.ol.job else { return false };
    let Ok(r) = rx.try_recv() else { return false };
    let (tab, from) = (*tab, *from);
    s.edit.ol.job = None;
    match r {
        Ok(g) if g.items.is_empty() && from == GenerateFrom::Toc => s.edit.error = Some(t::outline_no_contents().into()),
        Ok(g) if g.items.is_empty() => s.edit.error = Some(t::outline_no_headings().into()),
        Ok(g) => {
            s.edit.ol.preview = Some(Preview { tab, items: outline::from_items(&g.items), rows: crate::app::outline_rows(&g.items), source: g.source });
            s.edit.error = None;
        }
        Err(e) => s.edit.error = Some(t::outline_cant_make(e)),
    }
    true
}

/// Use the generated outline in place of the document's.
pub fn accept(s: &mut App) {
    let Some(p) = s.edit.ol.preview.take() else { return };
    if s.tab().is_some_and(|t| t.id == p.tab) {
        commit(s, p.items, None);
    }
}

pub fn dismiss(s: &mut App) {
    s.edit.ol.preview = None;
    s.mark_dirty();
}

/// Keys while the outline list has focus (a row's rename field keeps its own).
pub fn on_key(s: &mut App, e: &KeyEvent, tx: &mut Tx) -> bool {
    if preview(s).is_some() {
        if e.key == Key::Escape {
            dismiss(s);
            return true;
        }
        return false;
    }
    match &e.key {
        _ if crate::shortcuts::is("find", e) => crate::outline::filter_open(s, tx),
        Key::Left | Key::Right if !crate::outline::filtering(s) => {
            let Some(t) = s.tab() else { return false };
            let Some(r) = target(s).and_then(|r| t.ov.listed_at(r)).map(|i| t.ov.shown[i] as usize) else { return false };
            let (open, kids) = (t.ov.open[r], t.ov.has_children(r));
            if e.mods.alt {
                // ⌥← and ⌥→: everything below the entry, as Option-click on its arrow.
                if kids {
                    crate::outline::set(s, r, e.key == Key::Right, true);
                }
                return true;
            }
            match (e.key == Key::Right, open && kids) {
                // ←: fold an open entry, else up to its parent; →: unfold, else down to its first child.
                (false, true) => crate::outline::set(s, r, false, false),
                (false, false) => s.edit.ol.selected = crate::outline::parent(&t.outline, r).or(Some(r)),
                (true, false) if kids => crate::outline::set(s, r, true, false),
                (true, true) => s.edit.ol.selected = Some(r + 1),
                (true, false) => s.edit.ol.selected = Some(r),
            }
            s.mark_dirty();
        }
        Key::Enter if !(e.mods.shift || e.mods.cmd || e.mods.alt || e.mods.ctrl) => match target(s) {
            Some(i) => rename(s, i),
            None => return false,
        },
        Key::Backspace | Key::Delete => delete(s),
        Key::Tab if e.mods.shift => outdent(s),
        Key::Tab if !e.mods.ctrl && !e.mods.alt && !e.mods.cmd => indent(s),
        _ => return false,
    }
    true
}

/// A bookmark to act on: one picked, or the one the reader is in.
pub fn has_bookmark(s: &App) -> bool {
    s.tab().is_some_and(|t| t.doc.is_some()) && target(s).is_some() && preview(s).is_none()
}
