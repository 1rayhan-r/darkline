//! Editing text: the markup row's Edit Text tool. The page's lines of text are outlined; a click
//! on one opens it for typing where it stands, over the line, with what its font can do said
//! under it: the font kept, or which characters it lacks and the standard font that will set
//! them instead, before anything is changed. Return (or a click elsewhere) changes the line
//! as one edit; Esc leaves it as it was. Within a line only: PDF text doesn't reflow.

use super::markup::Tool;
use crate::app::App;
use reader_ops::edit::Op;
use reader_ops::edit::text::{self as engine, Coverage, Run};
use rune::{Color, El, Icon, Key, KeyEvent, TextEdit, Tx, el, row, text, text_input};
use rune_kit::Kit;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub static ICON: Icon = Icon { name: "markup-text", view: 16.0, body: r#"<path d="M3.5 4.5V3.5H10.5V4.5M7 3.5V12.5M5.5 12.5H8.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/><path d="M12.5 7.5V13.5M11.5 7.5H13.5M11.5 13.5H13.5" stroke="currentColor" stroke-linecap="round"/>"# };

/// The line being edited.
pub struct Open {
    tab: u64,
    page: usize,
    run: Run,
    cov: Coverage,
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
    s.edit.mk.on && s.edit.mk.tool == Tool::Text
}

/// The characters typed that the line's font lacks (set in the substitute) and those no
/// standard font has either (refused).
fn lacking(o: &Open, t: &str) -> (Vec<char>, Vec<char>) {
    let mut sub: Vec<char> = Vec::new();
    let mut none: Vec<char> = Vec::new();
    for c in t.chars() {
        if o.cov.chars.contains(&c) || sub.contains(&c) || none.contains(&c) {
            continue;
        }
        if reader_ops::edit::stamp_encodes(c) { sub.push(c) } else { none.push(c) }
    }
    (sub, none)
}

// ---- Acting ----

/// A press on page `page` at `pt` (page space) with the tool: the line under it opens.
pub fn press(s: &mut App, page: usize, pt: [f64; 2]) {
    commit(s);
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
    let cov = match engine::coverage(&ed.doc, page, run.index) {
        Ok(c) => c,
        Err(e) => {
            s.edit.te.note = Some(e.to_string());
            return;
        }
    };
    // The caret near where the line was clicked.
    let n = run.text.chars().count();
    let at = (((pt[0] - run.rect[0]) / (run.rect[2] - run.rect[0]).max(1.0)) * n as f64).round().clamp(0.0, n as f64) as usize;
    let byte = run.text.char_indices().nth(at).map_or(run.text.len(), |(i, _)| i);
    let mut t = TextEdit::new(run.text.clone());
    t.set_selection(byte, byte);
    t.focused = true;
    if s.trace {
        eprintln!("trace: text: editing line {} of page {} ({}, {} characters in its font)", run.index, page + 1, cov.font, cov.chars.len());
    }
    s.edit.te.text = t;
    s.edit.te.open = Some(Open { tab: tab_id, page, run, cov });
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
    let (page, index) = (o.page, o.run.index);
    if super::apply(s, Op::EditText { page, index, text: t }).is_some() {
        s.edit.te.open = None;
    }
}

pub fn cancel(s: &mut App) {
    s.edit.te.open = None;
    s.edit.error = None;
}

/// Return and Esc close the field; focus goes with it rather than on to the next control.
fn field_key(s: &mut App, e: &KeyEvent, tx: &mut Tx) -> bool {
    match e.key {
        Key::Enter => commit(s),
        Key::Escape => cancel(s),
        _ => return false,
    }
    if s.edit.te.open.is_none() {
        tx.blur();
    }
    true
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
    let [x0, y0, x1, y1] = o.run.rect.map(|v| v as f32 * z);
    let size = (o.run.size as f32 * z * 0.9).max(6.0);
    let style = rune::TextStyle { size, line_height: 0.0, ..k.ty.ui };
    let input = text_input(&s.edit.te.text, style)
        .key("text-edit")
        .label("Text")
        .single_line()
        .absolute(x0 - 3.0, y0 - 2.0)
        .min_w(x1 - x0 + 6.0)
        .h(y1 - y0 + 4.0)
        .px(2.0)
        .fill(paper.c.bg_base)
        .border(1.5, k.c.border_focus)
        .color(paper.c.text_base)
        .caret(paper.c.text_base, paper.selection())
        .on_edit(|s: &mut App| &mut s.edit.te.text)
        .on_key_preview(field_key)
        .on_submit(|s: &mut App, _tx: &mut Tx| commit(s))
        .on_focus_change(|s: &mut App, on, _tx: &mut Tx| {
            if !on {
                commit(s);
            }
        });
    e = e.child(input);
    // What the font can do with what's typed, under the line.
    let (sub, none) = lacking(o, &s.edit.te.text.text);
    let quote = |cs: &[char]| cs.iter().map(|c| format!("“{c}”")).collect::<Vec<_>>().join(" ");
    let (msg, warn) = match (&s.edit.error, none.is_empty(), sub.is_empty()) {
        (Some(e), _, _) => (e.clone(), true),
        (None, false, _) => (format!("{} can't be set: neither {} nor the standard fonts have it", quote(&none), o.cov.font), true),
        (None, true, false) => (format!("{} isn't in the embedded {}: set in {} instead", quote(&sub), o.cov.font, o.cov.substitute), true),
        (None, true, true) if o.cov.embedded => (format!("{} (embedded)", o.cov.font), false),
        (None, true, true) => (format!("{} (not embedded: readers draw their own)", o.cov.font), false),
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

/// The row's hint while the tool is on: what a click does, or why the line clicked can't change.
pub fn hint(s: &App, k: &Kit) -> Option<El> {
    if !active(s) || s.edit.te.open.is_some() {
        return None;
    }
    let msg = s.edit.te.note.clone().unwrap_or_else(|| "Click a line to change its text".into());
    Some(text(msg).font(k.ty.small).color(k.c.text_muted).pl(8.0).key("text-hint"))
}
