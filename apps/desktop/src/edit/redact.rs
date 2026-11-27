//! Redaction (docs/design.md, Editing): areas marked with the Redact tool or from search hits show
//! as a strong outline over a faint wash; Apply Redactions asks first, then removes the text,
//! image pixels and annotations under them (reader-ops' engine, the CLI's `redact`) and proves it by
//! extracting the text again. Until the file is saved, Undo brings everything back; saving is
//! always a full rewrite, checked the same way before it replaces the file.

use crate::app::App;
use reader_core::{Query, SearchOptions};
use reader_ops::edit::{Op, OpResult, redact};
use rune::{Color, El, Tx, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Kit};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct State {
    /// Marked areas (page, page-space rectangle), of the tab `tab`.
    marks: Vec<(usize, [f64; 4])>,
    tab: u64,
    /// The Apply Redactions question is open.
    pub confirm: bool,
}

fn tab_id(s: &App) -> u64 {
    s.tab().map_or(0, |t| t.id)
}

fn marks(s: &App) -> &[(usize, [f64; 4])] {
    if s.edit.rd.tab == tab_id(s) { &s.edit.rd.marks } else { &[] }
}

fn push(s: &mut App, page: usize, r: [f64; 4]) {
    let id = tab_id(s);
    if s.edit.rd.tab != id {
        s.edit.rd = State { tab: id, ..Default::default() };
    }
    s.edit.rd.marks.push((page, r));
    if s.trace {
        eprintln!("trace: redaction mark {} on page {}: {r:?}", s.edit.rd.marks.len(), page + 1);
    }
}

/// A marked area drawn with the Redact tool.
pub fn add(s: &mut App, page: usize, r: [f64; 4]) {
    push(s, page, r);
}

/// A click on a mark with the Redact tool takes it away. True when there was one.
pub fn remove_at(s: &mut App, page: usize, pt: [f64; 2]) -> bool {
    if s.edit.rd.tab != tab_id(s) {
        return false;
    }
    let hit = s.edit.rd.marks.iter().rposition(|(p, r)| *p == page && pt[0] >= r[0] && pt[0] <= r[2] && pt[1] >= r[1] && pt[1] <= r[3]);
    hit.map(|i| s.edit.rd.marks.remove(i)).is_some()
}

pub fn remove_last(s: &mut App) -> bool {
    s.edit.rd.tab == tab_id(s) && s.edit.rd.marks.pop().is_some()
}

/// A search hit's rectangles, a little larger (as the CLI marks them).
fn hit_rects(rects: &[reader_core::Rect]) -> impl Iterator<Item = [f64; 4]> + '_ {
    rects.iter().map(|r| [r.x0 as f64 - 0.5, r.y0 as f64 - 0.5, r.x1 as f64 + 0.5, r.y1 as f64 + 0.5])
}

/// Mark the search's current hit.
fn mark_hit(s: &mut App) {
    let Some(tab) = s.tab() else { return };
    let Some((p, k)) = tab.search.current else { return };
    let rects: Vec<[f64; 4]> = tab.search.hits_on(p).get(k).map(|h| hit_rects(&h.rects).collect()).unwrap_or_default();
    for r in rects {
        push(s, p, r);
    }
    s.next_hit(true);
}

/// Mark every hit of the search.
fn mark_all(s: &mut App) {
    let Some(tab) = s.tab() else { return };
    let Some(doc) = tab.doc.clone() else { return };
    let Ok(q) = Query::new(&tab.search.query, SearchOptions::default()) else { return };
    let pages: Vec<usize> = tab.search.pages.keys().copied().collect();
    for p in pages {
        let hits = doc.find_on_page(p, &q, usize::MAX).and_then(|(_, m)| doc.resolve_matches(p, &m)).unwrap_or_default();
        for h in hits {
            for r in hit_rects(&h.rects) {
                push(s, p, r);
            }
        }
    }
}

/// The marks on page `i` at zoom `z`. They sit on paper: the light theme's outline in both modes.
pub fn overlay(s: &App, i: usize, z: f32, _k: &Kit, mut e: El) -> El {
    let k = crate::chrome::kit(false);
    for (n, (_, r)) in marks(s).iter().enumerate().filter(|(_, (p, _))| *p == i) {
        let (x, y) = (r[0] as f32 * z, r[1] as f32 * z);
        let (w, h) = ((r[2] - r[0]) as f32 * z, (r[3] - r[1]) as f32 * z);
        e = e.child(el().key(format!("redact-mark-{n}")).absolute(x, y).size(w, h).fill(Color { r: 0.0, g: 0.0, b: 0.0, a: 0.12 }).border(1.5, k.c.border_strong));
    }
    e
}

/// The row's redaction controls, with the Redact tool or while anything is marked.
pub fn controls(s: &App, k: &Kit, tool: bool) -> Option<El> {
    let n = marks(s).len();
    if !tool && n == 0 {
        return None;
    }
    let search = s.tab().map(|t| &t.search);
    let hits = search.map_or(0, |f| f.total());
    // Every hit, once the search has looked everywhere.
    let done = search.is_some_and(|f| f.done);
    let current = search.is_some_and(|f| f.current.is_some());
    let label = match n {
        0 => "Drag to mark an area".to_string(),
        1 => "1 area marked".to_string(),
        n => format!("{n} areas marked"),
    };
    let mut r = row().key("redact-controls").gap(2.0).center_y().child(text(label).font(k.ty.small).color(k.c.text_muted).px(6.0));
    if hits > 0 {
        r = r.child(Button::new("Mark Hit").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Large).disabled(!current).help("Mark the current search hit").on_press(mark_hit).build(k).key("redact-hit").preserve_focus_on_press(true));
        r = r.child(Button::new(format!("Mark All {hits}")).variant(ButtonVariant::GhostMuted).control_size(ControlSize::Large).disabled(!done).help("Mark every search hit").on_press(mark_all).build(k).key("redact-all").preserve_focus_on_press(true));
    }
    if n > 0 {
        r = r
            .child(Button::new("Clear").variant(ButtonVariant::GhostMuted).control_size(ControlSize::Large).on_press(|s: &mut App| s.edit.rd.marks.clear()).build(k).key("redact-clear").preserve_focus_on_press(true))
            .child(Button::new("Apply Redactions…").variant(ButtonVariant::Danger).control_size(ControlSize::Large).on_press(|s: &mut App| {
                s.edit.error = None;
                s.edit.rd.confirm = true;
            }).build(k).key("redact-apply").preserve_focus_on_press(true));
    }
    Some(r)
}

/// "Apply N redactions?": a danger button, since it removes content.
pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.edit.rd.confirm {
        return;
    }
    let n = marks(s).len();
    let title = if n == 1 { "Apply 1 redaction?".to_string() } else { format!("Apply {n} redactions?") };
    let actions = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .justify_end()
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut App| s.edit.rd.confirm = false).build(k).key("redact-cancel"))
        .child(Button::new("Apply Redactions").variant(ButtonVariant::Danger).on_press_tx(|s: &mut App, _tx: &mut Tx| apply(s)).build(k).key("redact-confirm"));
    let mut d = Dialog::new("redact", title)
        .description("The text, image pixels and annotations under the marked areas are removed and covered in black. Once you save, they're gone from the file; until then, Undo brings them back.")
        .width(440.0)
        .fit()
        .open(true)
        .on_close(|s: &mut App| s.edit.rd.confirm = false);
    if let Some(e) = &s.edit.error {
        d = d.child(text(e.clone()).font(k.ty.ui).color(k.c.text_base).wrap().w_full().px(16.0).key("redact-error"));
    }
    d.child(actions).build(k, layer);
}

/// The marks by page.
fn areas(s: &App) -> Vec<(usize, Vec<[f64; 4]>)> {
    let mut by: BTreeMap<usize, Vec<[f64; 4]>> = BTreeMap::new();
    for (p, r) in marks(s) {
        by.entry(*p).or_default().push(*r);
    }
    by.into_iter().collect()
}

/// Redact the marks, then extract the text of the result: if any character is still under a
/// mark, it's all taken back and the question stays, saying so.
fn apply(s: &mut App) {
    let areas = areas(s);
    if areas.is_empty() {
        s.edit.rd.confirm = false;
        return;
    }
    let Some(ed) = super::editor(s) else { return };
    let images = match redact::images_under(&ed.doc, &areas) {
        Ok(i) => i,
        Err(e) => {
            reader_log::error!("redaction not applied: {e}");
            s.edit.error = Some(format!("Not applied: {e}"));
            return;
        }
    };
    let Some(OpResult::Redacted(report)) = super::apply(s, Op::Redact { areas: areas.clone(), images, fill: Some([0.0, 0.0, 0.0]) }) else {
        if let Some(e) = &s.edit.error {
            s.edit.error = Some(format!("Not applied: {e}"));
        }
        return;
    };
    let left = s.tab().and_then(|t| t.doc.as_ref()).map(|d| redact::leftover(d, &areas));
    match left {
        Some(Ok((0, _))) => {
            if s.trace {
                eprintln!("trace: {:>7.1} ms redacted {} areas: {report:?}", crate::app::process_ms(), areas.iter().map(|(_, r)| r.len()).sum::<usize>());
            }
            s.edit.rd.marks.clear();
            s.edit.rd.confirm = false;
        }
        other => {
            // Never the text that stayed: it's what was to be removed.
            reader_log::error!("redaction undone: {}", match &other {
                Some(Ok((n, _))) => format!("{n} characters remain under the marks"),
                Some(Err(e)) => format!("the result couldn't be checked ({e})"),
                None => "no document".into(),
            });
            super::undo(s);
            if let Some(ed) = s.tab_mut().and_then(|t| t.edit.editor.as_mut()) {
                ed.doc.forget_redo();
            }
            s.edit.error = Some(match other {
                Some(Ok((n, sample))) => format!("Not applied: {n} characters under the marks couldn't be removed (\u{201c}{sample}\u{201d}). The text may be drawn in a way the redactor can't rewrite yet."),
                Some(Err(e)) => format!("Not applied: the result couldn't be checked ({e})."),
                None => "Not applied.".into(),
            });
        }
    }
}
