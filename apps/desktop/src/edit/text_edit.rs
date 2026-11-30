//! Editing text: the Edit text tool (Edit ▸ Mark up, the selection's menu). The page's lines of text are outlined; a click
//! on one opens it for typing where it stands, with what its font can do said under it: the font
//! kept, or which characters it lacks and the font that will set them instead (the engine's font
//! chain), before anything is changed. Return (or a click elsewhere) changes the line as one edit; Esc leaves it
//! as it was. Within a line only: PDF text doesn't reflow.
//!
//! The line being typed is drawn as the edit will draw it (`engine::Editing`: the page walked once
//! when the line opens, each keystroke setting only the line, its glyphs' outlines in the line's
//! own font and the fonts that set what it lacks), so nothing changes look when editing starts or
//! ends. A text field under it, its
//! own text unseen, takes the keys; the caret and selection are drawn from the preview.

use reader_i18n::t;
use super::markup::Tool;
use crate::app::App;
use reader_ops::edit::Op;
use reader_ops::edit::text::{self as engine, Coverage, Preview, Run};
use rune::shape::Shape;
use rune::{Color, Drag, El, Icon, Phase, TextEdit, Tx, canvas, el, row, text, text_input};
use rune_kit::Kit;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub static ICON: Icon = Icon { name: "markup-text", view: 16.0, body: r#"<path d="M3.5 4.5V3.5H10.5V4.5M7 3.5V12.5M5.5 12.5H8.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/><path d="M12.5 7.5V13.5M11.5 7.5H13.5M11.5 13.5H13.5" stroke="currentColor" stroke-linecap="round"/>"# };

/// The line being edited.
pub struct Open {
    tab: u64,
    page: usize,
    run: Run,
    cov: Coverage,
    /// Characters typed that the line's font lacks, once looked for in the rest of its face (the
    /// document's other subsets of it: the index of them is built on a worker, `prepare`, and
    /// when it has more this is looked at again) and down the font chain.
    seen: RefCell<HashMap<char, Seen>>,
    generation: Cell<u64>,
    /// The line worked out for drawing as it's typed, and what for (the pixels per point, as bits,
    /// and what the document's font index knew).
    editing: RefCell<Option<((u32, u64), engine::Editing)>>,
}

/// Where a character the line's font lacks is set.
#[derive(Clone, PartialEq)]
enum Seen {
    /// In its face after all.
    Face,
    /// In another font (its name).
    Other(String),
    /// Nowhere: the edit is refused.
    Nowhere,
}

/// Each page's runs, for the document shown (keyed by its id: an edit shows a new one).
type Lines = RefCell<HashMap<(u64, usize), Rc<Vec<Run>>>>;

#[derive(Default)]
pub struct State {
    runs: Lines,
    pub open: Option<Open>,
    pub text: TextEdit,
    /// Why the line clicked can't be edited, until the next click.
    pub note: Option<String>,
    /// The open line as typed so far, drawn: what it was drawn for (the text, the pixels per
    /// point), and the drawing.
    drawn: RefCell<Option<(DrawnFor, Rc<Drawn>)>>,
    /// A line just changed: drawn over the page until the page's new pixels are on screen.
    linger: Option<Linger>,
}

struct Linger {
    tab: u64,
    page: usize,
    /// The document the edit made (another edit, or an undo, ends it).
    doc: u64,
    key: DrawnFor,
    drawn: Rc<Drawn>,
}

/// What the open line was drawn for: the text, the pixels per point (as bits), and what the
/// document's font index knew ([`engine::fonts_generation`]: a sibling found since is drawn in).
type DrawnFor = (String, u32, u64);

/// The open line as typed: the preview, and its glyphs as pixels (by the renderer's own
/// rasteriser, as the page's tiles are drawn) over paper at `origin` (view points on the page),
/// `size` big.
struct Drawn {
    preview: Preview,
    pixels: rune::Pixels,
    origin: [f32; 2],
    size: [f32; 2],
}

/// The open line as typed, drawn as the edit would draw it: worked out again only when the text
/// changes; one that can't be set (a character no font has) keeps the last that could.
fn drawn(s: &App, o: &Open, z: f32) -> Option<Rc<Drawn>> {
    // Hinted and drawn for the pixels it's shown on, as the page's tiles are.
    let ds = s.scale;
    let px = (z * ds) as f64;
    let ed = s.tab().and_then(|tab| tab.edit.editor.as_ref())?;
    let key = (s.edit.te.text.text.clone(), px.to_bits() as u32 ^ (px.to_bits() >> 32) as u32, engine::fonts_generation(&ed.doc));
    let mut cache = s.edit.te.drawn.borrow_mut();
    if let Some((was, d)) = cache.as_ref()
        && *was == key
    {
        return Some(d.clone());
    }
    let t0 = std::time::Instant::now();
    // What's known of the document's fonts: what's typed before the index is ready is drawn in a
    // standard font until it is.
    let mut editing = o.editing.borrow_mut();
    if editing.as_ref().is_none_or(|(k, _)| *k != (key.1, key.2)) {
        *editing = engine::Editing::run(&ed.doc, o.page, o.run.index, px).ok().map(|e| ((key.1, key.2), e));
    }
    let Some(Ok(p)) = editing.as_mut().map(|(_, e)| e.preview(&key.0, engine::Search::Indexed)) else { return cache.as_ref().map(|c| c.1.clone()) };
    // The area the line takes now and took before (and the caret after it), on whole pixels.
    let end = p.carets.last().copied().unwrap_or(p.rect[2]);
    let r = [p.rect[0].min(o.run.rect[0]), p.rect[1].min(o.run.rect[1]), p.rect[2].max(o.run.rect[2]).max(end + 1.0), p.rect[3].max(o.run.rect[3])];
    let snap = |v: f32| (v * ds).floor() / ds;
    let origin = [snap(r[0] as f32 * z - 3.0), snap(r[1] as f32 * z - 2.0)];
    let (w, h) = (((r[2] as f32 * z + 3.0 - origin[0]) * ds).ceil() as u16, ((r[3] as f32 * z + 2.0 - origin[1]) * ds).ceil() as u16);
    let to_px = kurbo::Affine::scale(ds as f64) * kurbo::Affine::translate((-origin[0] as f64, -origin[1] as f64)) * kurbo::Affine::scale(z as f64);
    let glyphs: Vec<kurbo::BezPath> = p.glyphs.iter().map(|g| to_px * g.clone()).collect();
    let c = p.color.map(|v| (v * 255.0).round() as u8);
    let pixels = rune::Pixels::new();
    pixels.set(w as u32, h as u32, reader_core::fill_paths(&glyphs, [c[0], c[1], c[2], 255], [255; 4], w, h));
    if s.trace {
        eprintln!("trace: text: preview of {} glyphs drawn in {:.1} ms", p.glyphs.len(), t0.elapsed().as_secs_f32() * 1000.0);
    }
    let d = Rc::new(Drawn { preview: p, pixels, origin, size: [w as f32 / ds, h as f32 / ds] });
    *cache = Some((key, d.clone()));
    Some(d)
}

/// The character boundary nearest page-space x on the open line.
fn caret_at(p: &Preview, x: f64) -> usize {
    p.carets.iter().enumerate().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map_or(0, |c| c.0)
}

fn runs(s: &App, page: usize) -> Rc<Vec<Run>> {
    let Some(tab) = s.tab() else { return Rc::default() };
    let (Some(doc), Some(ed)) = (tab.doc.as_ref(), tab.edit.editor.as_ref()) else { return Rc::default() };
    let key = (doc.id(), page);
    let mut cache = s.edit.te.runs.borrow_mut();
    if let Some(r) = cache.get(&key) {
        return r.clone();
    }
    cache.retain(|k, _| k.0 == key.0);
    let t0 = std::time::Instant::now();
    let r: Rc<Vec<Run>> = Rc::new(engine::runs(&ed.doc, page).unwrap_or_default().into_iter().filter(|r| !r.text.trim().is_empty()).collect());
    if s.trace {
        eprintln!("trace: text: page {} read as {} lines in {:.1} ms", page + 1, r.len(), t0.elapsed().as_secs_f32() * 1000.0);
    }
    cache.insert(key, r.clone());
    r
}

fn active(s: &App) -> bool {
    s.edit.mk.tool == Tool::Text
}

/// The characters typed that the line's face lacks (set in another font: the first such font's
/// name), and those no font has (refused). Until the index of the document's fonts is ready, what
/// it hasn't found yet is neither: nothing is said that it may yet take back.
fn lacking(o: &Open, doc: Option<&reader_ops::pdf::EditDoc>, t: &str) -> (Vec<char>, Option<String>, Vec<char>) {
    let pending = doc.is_some_and(|d| !engine::fonts_ready(d, o.page));
    if let Some(g) = doc.map(engine::fonts_generation)
        && o.generation.replace(g) != g
    {
        o.seen.borrow_mut().clear();
    }
    let new: String = t.chars().filter(|c| !o.cov.chars.contains(c) && !o.seen.borrow().contains_key(c)).collect();
    if let (false, Some(d)) = (new.is_empty(), doc)
        && let Ok(c) = engine::coverage_for(d, o.page, o.run.index, &new, engine::Search::Indexed)
    {
        let mut seen = o.seen.borrow_mut();
        for ch in new.chars() {
            let s = if c.refused.contains(&ch) {
                Seen::Nowhere
            } else {
                c.fallbacks.iter().find(|f| f.chars.contains(&ch)).map_or(Seen::Face, |f| Seen::Other(f.font.clone()))
            };
            seen.insert(ch, s);
        }
    }
    let (mut sub, mut font, mut none) = (Vec::new(), None, Vec::new());
    let seen = o.seen.borrow();
    for c in t.chars() {
        if pending || o.cov.chars.contains(&c) || sub.contains(&c) || none.contains(&c) {
            continue;
        }
        match seen.get(&c) {
            Some(Seen::Other(f)) => {
                sub.push(c);
                font.get_or_insert_with(|| f.clone());
            }
            Some(Seen::Nowhere) => none.push(c),
            _ => {}
        }
    }
    (sub, font, none)
}

// ---- Acting ----

/// A press on page `page` at `pt` (page space) with the tool: the line under it opens.
pub fn press(s: &mut App, page: usize, pt: [f64; 2]) {
    commit(s);
    s.edit.te.linger = None;
    s.edit.te.note = None;
    let list = runs(s, page);
    let Some(run) = list.iter().rev().find(|r| pt[0] >= r.rect[0] - 1.0 && pt[0] <= r.rect[2] + 1.0 && pt[1] >= r.rect[1] - 1.0 && pt[1] <= r.rect[3] + 1.0).cloned() else { return };
    if let Some(why) = &run.blocked {
        s.edit.te.note = Some(why.clone());
        return;
    }
    let Some(tab) = s.tab() else { return };
    let tab_id = tab.id;
    let Some(ed) = tab.edit.editor.as_ref() else { return };
    prepare(&ed.doc, page, s.trace);
    let cov = match engine::coverage(&ed.doc, page, run.index) {
        Ok(c) => c,
        Err(e) => {
            s.edit.te.note = Some(e.to_string());
            return;
        }
    };
    // The caret at the glyph clicked, from where the line's characters are drawn (it went by a
    // share of the line's width: a click at the end of "Need" put it before the "d").
    let n = run.text.chars().count();
    let at = match engine::preview(&ed.doc, page, run.index, &run.text, 0.0, engine::Search::Indexed) {
        Ok(p) => caret_at(&p, pt[0]),
        Err(_) => (((pt[0] - run.rect[0]) / (run.rect[2] - run.rect[0]).max(1.0)) * n as f64).round().clamp(0.0, n as f64) as usize,
    };
    let byte = run.text.char_indices().nth(at).map_or(run.text.len(), |(i, _)| i);
    let mut t = TextEdit::new(run.text.clone());
    t.set_selection(byte, byte);
    t.focused = true;
    if s.trace {
        eprintln!("trace: text: editing line {} of page {} ({}, {} characters in its font)", run.index, page + 1, cov.font, cov.chars.len());
    }
    s.edit.te.text = t;
    *s.edit.te.drawn.borrow_mut() = None;
    s.edit.te.open = Some(Open { tab: tab_id, page, run, cov, seen: RefCell::default(), generation: Cell::default(), editing: RefCell::default() });
}

/// The document's font index has more than the open line was last worked out with (the worker
/// is done): true, so the view works the note and the line out again.
pub fn poll(s: &App) -> bool {
    let Some(o) = &s.edit.te.open else { return false };
    let Some(ed) = s.tab().filter(|t| t.id == o.tab).and_then(|t| t.edit.editor.as_ref()) else { return false };
    engine::fonts_generation(&ed.doc) != o.generation.get()
}

/// Edit text started on the page in view: the document's font index built for it.
pub fn started(s: &App) {
    let viewport = s.viewport;
    let Some(tab) = s.tab() else { return };
    let page = tab.view.current_page(viewport);
    if let Some(ed) = tab.edit.editor.as_ref() {
        prepare(&ed.doc, page, s.trace);
    }
}

/// Build the document's index of its fonts for edits on `page` on a worker (nothing to do when
/// it's done), and draw the open line again when it's ready.
fn prepare(doc: &reader_ops::pdf::EditDoc, page: usize, trace: bool) {
    let doc = doc.clone();
    std::thread::Builder::new()
        .name("text-fonts".into())
        .spawn(move || {
            reader_core::memtag::set(reader_core::memtag::Tag::Edit);
            let (g, t0) = (engine::fonts_generation(&doc), std::time::Instant::now());
            engine::prepare_fonts(&doc, page);
            if engine::fonts_generation(&doc) != g {
                if trace {
                    eprintln!("trace: text: the document's fonts ready for page {} in {:.1} ms", page + 1, t0.elapsed().as_secs_f32() * 1000.0);
                }
                crate::boot::wake();
            }
        })
        .expect("spawn text-fonts");
}

/// A press or drag on the open line: the caret, or a selection, where the glyphs are.
fn drag(s: &mut App, d: &Drag, origin: [f32; 2], z: f32) {
    let Some(dr) = s.edit.te.drawn.borrow().as_ref().map(|c| c.1.clone()) else { return };
    let x = ((origin[0] + d.x) / z) as f64;
    let at = caret_at(&dr.preview, x);
    let t = &mut s.edit.te.text;
    let byte = t.text.char_indices().nth(at).map_or(t.text.len(), |(i, _)| i);
    let anchor = if d.phase == Phase::Down { byte } else { t.anchor };
    t.set_selection(anchor, byte);
}

/// Change the open line to what was typed, if it differs. Kept open (and saying why) when it
/// can't be set.
pub fn commit(s: &mut App) {
    let Some(o) = &s.edit.te.open else { return };
    if s.tab().is_none_or(|t| t.id != o.tab) {
        s.edit.te.open = None;
        return;
    }
    let t = s.edit.te.text.text.clone();
    if t == o.run.text {
        s.edit.te.open = None;
        return;
    }
    let (page, index, tab) = (o.page, o.run.index, o.tab);
    let drawn = s.edit.te.drawn.borrow().clone().filter(|(k, _)| k.0 == t);
    if super::apply(s, Op::EditText { page, index, text: t }).is_some() {
        s.edit.te.open = None;
        // The page's old pixels stay up until its new ones land (`tiles::page_current`): the line
        // as typed stays over them till then, so its old text never shows.
        let doc = s.tab().and_then(|t| t.doc.as_ref()).map(|d| d.id());
        s.edit.te.linger = drawn.zip(doc).map(|((key, drawn), doc)| Linger { tab, page, doc, key, drawn });
    }
}

/// The line just changed, over page `i` at zoom `z` until the page is drawn anew.
pub fn linger(s: &App, i: usize, z: f32, e: El) -> El {
    let Some(l) = s.edit.te.linger.as_ref().filter(|l| l.page == i) else { return e };
    let px = (z * s.scale) as f64;
    let same = s.tab().is_some_and(|t| t.id == l.tab && t.doc.as_ref().is_some_and(|d| d.id() == l.doc)) && l.key.1 == (px.to_bits() as u32 ^ (px.to_bits() >> 32) as u32);
    if !same || crate::tiles::page_current(s, i) {
        return e;
    }
    if s.trace {
        eprintln!("trace: text: the changed line stays over page {} until it's drawn anew", i + 1);
    }
    let d = &l.drawn;
    e.child(el().key("text-edit-linger").absolute(d.origin[0], d.origin[1]).size(d.size[0], d.size[1]).pixels(&d.pixels))
}

pub fn cancel(s: &mut App) {
    s.edit.te.open = None;
    s.edit.error = None;
}


// ---- Drawing ----

/// The tool's lines on page `i` at zoom `z`, and the line being edited.
pub fn overlay(s: &App, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    if !active(s) {
        return e;
    }
    let open = s.edit.te.open.as_ref().filter(|o| o.page == i && s.tab().is_some_and(|t| t.id == o.tab));
    let outline = Color { a: 0.45, ..k.c.border_focus };
    for r in runs(s, i).iter() {
        if open.is_some_and(|o| o.run.index == r.index) {
            continue;
        }
        let [x0, y0, x1, y1] = r.rect.map(|v| v as f32 * z);
        let c = if r.blocked.is_some() { Color { a: 0.35, ..k.c.border_base } } else { outline };
        e = e.child(el().absolute(x0 - 1.0, y0 - 1.0).size(x1 - x0 + 2.0, y1 - y0 + 2.0).radius(2.0).border(1.0, c));
    }
    let Some(o) = open else { return e };
    let paper = crate::chrome::kit(false);
    let [x0, y0, _, y1] = o.run.rect.map(|v| v as f32 * z);
    let size = (o.run.size as f32 * z * 0.9).max(6.0);
    let style = rune::TextStyle { size, line_height: 0.0, ..k.ty.ui };
    let clear = Color { a: 0.0, ..paper.c.text_base };
    // The line as typed (its glyphs drawn as the page draws them), over paper hiding the page's
    // own; the caret and selection over it.
    let Some(dr) = drawn(s, o, z) else { return e };
    let p = &dr.preview;
    let ([bx0, by0], [bw, bh]) = (dr.origin, dr.size);
    let mut shape = Shape::new();
    let t = &s.edit.te.text;
    let at = |byte: usize| p.carets.get(t.text[..byte.min(t.text.len())].chars().count()).copied().unwrap_or(p.rect[2]) as f32 * z - bx0;
    let (a, b) = (at(t.anchor.min(t.focus)), at(t.anchor.max(t.focus)));
    let (top, bottom) = (y0 - by0, y1 - by0);
    if b > a {
        shape = shape.fill(vec![[a, top], [b, top], [b, bottom], [a, bottom]], paper.selection());
    } else if t.focused {
        shape = shape.line([a, top], [a, bottom], 1.0, rune::LineCap::Butt, paper.c.text_base);
    }
    let origin = [bx0, by0];
    e = e.child(
        el().key("text-edit-line")
            .absolute(bx0, by0)
            .size(bw, bh)
            .pixels(&dr.pixels)
            .border(1.5, k.c.border_focus)
            .child(canvas(shape).absolute(0.0, 0.0).size(bw, bh))
            .preserve_focus_on_press(true)
            .on_drag(move |s: &mut App, d: &mut Drag, _tx: &mut Tx| drag(s, d, origin, z)),
    );
    // Takes the keys; its own text isn't seen.
    let input = text_input(&s.edit.te.text, style)
        .key("text-edit")
        .label(t::stamp_text())
        .single_line()
        .absolute(bx0, by0)
        .w(bw)
        .h(bh)
        .px(2.0)
        .color(clear)
        .caret(clear, clear)
        .on_edit(|s: &mut App| &mut s.edit.te.text)
        // Return and Esc close it, focus going with it (`keymap.rs`'s TextEdit layer).
        .on_focus_change(|s: &mut App, on, _tx: &mut Tx| {
            if !on {
                commit(s);
            }
        });
    e = e.child(input);
    // What the font can do with what's typed, under the line.
    let doc = s.tab().filter(|t| t.id == o.tab).and_then(|t| t.edit.editor.as_ref()).map(|e| &e.doc);
    let (sub, font, none) = lacking(o, doc, &s.edit.te.text.text);
    let quote = |cs: &[char]| cs.iter().map(|c| format!("“{c}”")).collect::<Vec<_>>().join(" ");
    let past = past_edge(&runs(s, i), o, p);
    let (msg, warn) = match (&s.edit.error, none.is_empty(), sub.is_empty()) {
        (Some(e), _, _) => (e.clone(), true),
        (None, false, _) => (t::text_cant_set(quote(&none), &o.cov.font), true),
        (None, true, _) if past => (t::text_past_edge().to_string(), true),
        (None, true, false) => (t::text_substituted(quote(&sub), &o.cov.font, font.as_deref().unwrap_or_default()), true),
        (None, true, true) if o.cov.embedded => (t::text_embedded(&o.cov.font), false),
        (None, true, true) => (t::text_not_embedded(&o.cov.font), false),
    };
    let st = if warn { &k.c.warning } else { &k.c.info };
    let chip = row()
        .key("text-edit-note")
        .absolute(x0 - 3.0, y1 + 6.0)
        .px(8.0)
        .py(4.0)
        .radius(k.radius.md)
        .fill(if warn { st.bg } else { k.c.surface_raised })
        .border(1.0, if warn { st.border } else { k.c.border_base })
        .child(text(msg).font(k.ty.small).color(if warn { st.fg } else { k.c.text_muted }));
    e.child(chip)
}

/// Whether the line as typed (`p`) reaches past the text around it, where it didn't: the right
/// edge of the lines above and below it in its column (within three lines), or the start of text
/// beside it on its own line. PDF text doesn't reflow: it would overlap or stick out.
fn past_edge(runs: &[Run], o: &Open, p: &Preview) -> bool {
    let r = o.run.rect;
    let end = p.carets.last().copied().unwrap_or(p.rect[2]).max(p.rect[2]);
    if end <= r[2] + 0.5 {
        return false;
    }
    let h = (r[3] - r[1]).max(1.0);
    let (mut edge, mut column) = (r[2], false);
    for q in runs.iter().filter(|q| q.index != o.run.index) {
        let beside = q.rect[1] < r[3] - h * 0.5 && q.rect[3] > r[1] + h * 0.5;
        if beside && q.rect[0] >= r[2] - 0.5 && end > q.rect[0] - 0.5 {
            return true;
        }
        if !beside && q.rect[0] < r[2] && q.rect[2] > r[0] && (q.rect[1] - r[1]).abs() <= h * 3.0 {
            (edge, column) = (edge.max(q.rect[2]), true);
        }
    }
    column && end > edge + 1.0
}

/// The hint while the tool is on (the pill over the pages): what a click does, or why the line
/// clicked can't change.
pub fn hint(s: &App) -> Option<String> {
    if !active(s) || s.edit.te.open.is_some() {
        return None;
    }
    Some(s.edit.te.note.clone().unwrap_or_else(|| t::text_click_line().into()))
}
