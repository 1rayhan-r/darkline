//! Markup mode: a second toolbar row of tools; highlight, underline and
//! strike-through on the selected text (recognised text too); notes, freehand ink, rectangles and
//! arrows drawn on the pages; annotations picked to move, recolour, retext or delete. They're
//! reader-ops' markup annotations (`edit::annots`), standard PDF annotations every reader shows.

use reader_i18n::{Msg, msg, t};
use crate::app::App;
use reader_core::Point;
use reader_ops::edit::annots::{self, Markup, Shape};
use reader_ops::edit::{Op, OpResult};
use reader_ops::pdf::Ref;
use rune::shape::Shape as Drawn;
use rune::{Color, Cursor, Drag, El, Icon, Key, KeyEvent, LineCap, Phase, TextEdit, canvas, col, el, row, text_input};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, Placement, Popover};
use rune_theme_opencode::icons as ic;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Highlight,
    Underline,
    StrikeOut,
    Note,
    Ink,
    Rect,
    Arrow,
    Redact,
    /// Edit Text: changes the page's own text (see `text_edit`).
    Text,
}

/// The six colours: the theme's light scales, since annotations sit on paper in both modes.
/// Each colour's name (in the current language when asked) and its theme scale.
pub(super) const COLORS: [(Msg, &str); 6] = [(msg::COLOUR_YELLOW, "solaris"), (msg::COLOUR_GREEN, "apple"), (msg::COLOUR_BLUE, "blue"), (msg::COLOUR_PURPLE, "lilac"), (msg::COLOUR_RED, "ember"), (msg::COLOUR_BLACK, "ink")];
/// Ink, rectangles and arrows, in points.
const WIDTH: f64 = 2.0;
/// Highlights are the colour's step 9 at this opacity (as search hits); the rest step 11, opaque.
const HIGHLIGHT_OPACITY: f64 = 0.4;

#[derive(Default)]
pub struct State {
    pub on: bool,
    pub tool: Tool,
    /// The colour in use (an index into the six); the last one picked stays.
    color: usize,
    color_open: bool,
    /// What's being drawn: its page and its points (page space).
    drawing: Option<(usize, Vec<[f64; 2]>)>,
    /// The picked annotation: its page and object.
    pub picked: Option<(usize, Ref)>,
    /// The picked annotation being dragged: where the press was and how far it has moved.
    moving: Option<([f64; 2], [f64; 2])>,
    /// The picked note's text, while its editor is open.
    pub note: TextEdit,
    note_open: bool,
}

pub(super) fn color(i: usize, highlight: bool) -> Color {
    rune_theme_opencode::scale(COLORS[i % COLORS.len()].1, false, if highlight { 9 } else { 11 })
}

fn rgb(c: Color) -> [f64; 3] {
    [c.r as f64, c.g as f64, c.b as f64]
}

static SELECT: Icon = Icon { name: "markup-select", view: 16.0, body: r#"<path d="M4 2.5V12.5L6.8 9.9L8.6 13.5L10.1 12.8L8.4 9.3H12L4 2.5Z" stroke="currentColor" stroke-linejoin="round"/>"# };
static HIGHLIGHT: Icon = Icon { name: "markup-highlight", view: 16.0, body: r#"<path d="M9.5 2.5L13.5 6.5L8 12H4V8L9.5 2.5Z" stroke="currentColor" stroke-linejoin="round"/><path d="M2.5 14H13.5" stroke="currentColor" stroke-linecap="round"/>"# };
static UNDERLINE: Icon = Icon { name: "markup-underline", view: 16.0, body: r#"<path d="M4.5 2.5V7.5C4.5 9.43 6.07 11 8 11C9.93 11 11.5 9.43 11.5 7.5V2.5M3 13.5H13" stroke="currentColor" stroke-linecap="round"/>"# };
static STRIKE: Icon = Icon { name: "markup-strike", view: 16.0, body: r#"<path d="M11 4.5C10.5 3.3 9.4 2.5 8 2.5C6.3 2.5 5 3.6 5 5C5 6.4 6.2 7.2 8 7.6M5 11.5C5.5 12.7 6.6 13.5 8 13.5C9.7 13.5 11 12.4 11 11C11 10.2 10.6 9.6 10 9.2M2.5 8.5H13.5" stroke="currentColor" stroke-linecap="round"/>"# };
static INK: Icon = Icon { name: "markup-ink", view: 16.0, body: r#"<path d="M2.5 11.5C4 8 5.5 6 7 8C8.5 10 9.5 11 11 8C12 6 13 4.5 13.5 4.5" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"# };
static RECT: Icon = Icon { name: "markup-rect", view: 16.0, body: r#"<rect x="2.5" y="3.5" width="11" height="9" rx="0.5" stroke="currentColor"/>"# };
static REDACT: Icon = Icon { name: "markup-redact", view: 16.0, body: r#"<rect x="2.5" y="4.5" width="11" height="7" rx="0.5" fill="currentColor"/><path d="M2.5 2.5H13.5M2.5 13.5H9.5" stroke="currentColor" stroke-linecap="round"/>"# };
static UNDO: Icon = Icon { name: "markup-undo", view: 16.0, body: r#"<path d="M5.5 3.5L2.5 6.5L5.5 9.5M2.5 6.5H10C11.93 6.5 13.5 8.07 13.5 10C13.5 11.93 11.93 13.5 10 13.5H8" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"# };
static REDO: Icon = Icon { name: "markup-redo", view: 16.0, body: r#"<path d="M10.5 3.5L13.5 6.5L10.5 9.5M13.5 6.5H6C4.07 6.5 2.5 8.07 2.5 10C2.5 11.93 4.07 13.5 6 13.5H8" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"# };

// ---- The mode ----

/// The Markup button, in the toolbar's trailing group before Find.
pub fn button(s: &App, k: &Kit) -> El {
    IconButton::new(&ic::PENCIL_LINE)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(t::markup())
        .shortcut(crate::shortcuts::label("markup"))
        .expanded(s.edit.mk.on)
        .on_press(toggle)
        .build(k)
        .key("markup")
        .preserve_focus_on_press(true)
}

pub fn toggle(s: &mut App) {
    let on = !s.edit.mk.on;
    if !on {
        close_note(s);
        super::sign::reset(s);
        super::picture::reset(s);
        super::text_edit::commit(s);
        s.edit.te.note = None;
        s.edit.mk = State { color: s.edit.mk.color, ..Default::default() };
        // Marks not applied go with the mode.
        s.edit.rd = Default::default();
        return;
    }
    // Reading the annotations to pick them needs the editor (opening it changes nothing).
    if super::editor(s).is_some() {
        super::crop::close(s);
        s.edit.mk.on = true;
    }
}

fn set_tool(s: &mut App, t: Tool) {
    close_note(s);
    super::text_edit::commit(s);
    s.edit.te.note = None;
    s.edit.mk.tool = t;
    s.edit.mk.picked = None;
    // A text tool picked with text selected marks it at once.
    if matches!(t, Tool::Highlight | Tool::Underline | Tool::StrikeOut) {
        mark_selection(s);
    }
}

fn tool_button(s: &App, k: &Kit, t: Tool, glyph: &'static Icon, help: &str, key: &'static str) -> El {
    IconButton::new(glyph)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(help.to_string())
        .expanded(s.edit.mk.tool == t)
        .on_press(move |s: &mut App| set_tool(s, t))
        .build(k)
        .key(key)
        .preserve_focus_on_press(true)
}

pub(super) fn swatch(c: Color, size: f32, k: &Kit) -> El {
    el().size(size, size).radius(size / 2.0).fill(c).border(1.0, k.c.border_base)
}

/// The colour's trigger (the popover's content goes in the window's layer, `layers`).
fn color_popover(s: &App, k: &Kit) -> Popover {
    let i = s.edit.mk.color;
    let trigger = Button::new(COLORS[i].0.text())
        .variant(ButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .label_with(move |_, _| swatch(color(i, false), 14.0, crate::chrome::kit(false)))
        .help(t::colour())
        .on_press(|s: &mut App| s.edit.mk.color_open = !s.edit.mk.color_open)
        .build(k)
        .key("markup-color")
        .preserve_focus_on_press(true);
    Popover::new("markup-colors").label(t::colour()).trigger(trigger).open(s.edit.mk.color_open).placement(Placement::BottomStart).on_close(|s: &mut App| s.edit.mk.color_open = false)
}

/// The tools' row under the toolbar, while the mode is on.
pub fn row_el(s: &App, k: &Kit) -> Option<El> {
    if !s.edit.mk.on {
        return None;
    }
    let editing = s.tab().and_then(|t| t.edit.editor.as_ref());
    let (can_undo, can_redo) = (editing.is_some_and(|e| e.doc.can_undo()), editing.is_some_and(|e| e.doc.can_redo()));
    let tools = row()
        .gap(2.0)
        .center_y()
        .child(tool_button(s, k, Tool::Select, &SELECT, t::markup_select(), "markup-select"))
        .child(tool_button(s, k, Tool::Highlight, &HIGHLIGHT, t::markup_highlight(), "markup-highlight"))
        .child(tool_button(s, k, Tool::Underline, &UNDERLINE, t::markup_underline(), "markup-underline"))
        .child(tool_button(s, k, Tool::StrikeOut, &STRIKE, t::markup_strike_through(), "markup-strike"))
        .child(tool_button(s, k, Tool::Note, &ic::COMMENT, t::markup_note(), "markup-note"))
        .child(tool_button(s, k, Tool::Ink, &INK, t::markup_ink(), "markup-ink"))
        .child(tool_button(s, k, Tool::Rect, &RECT, t::markup_rectangle(), "markup-rect"))
        .child(tool_button(s, k, Tool::Arrow, &ic::ARROW_UP_RIGHT, t::markup_arrow(), "markup-arrow"))
        .child(super::sign::button(s, k))
        // What annotates, then what changes the page itself.
        .child(el().key("markup-divider").w(1.0).h(16.0).mx(6.0).fill(k.c.border_muted))
        .child(tool_button(s, k, Tool::Redact, &REDACT, t::markup_redact(), "markup-redact"))
        .child(tool_button(s, k, Tool::Text, &super::text_edit::ICON, t::markup_edit_text(), "markup-text"))
        .child(el().w(6.0))
        .child(color_popover(s, k).build(k, &mut Vec::new()))
        .children(super::redact::controls(s, k, s.edit.mk.tool == Tool::Redact))
        .children(super::sign::hint(s, k))
        .children(super::text_edit::hint(s, k));
    let history = row()
        .gap(2.0)
        .center_y()
        // Shown when there's something to undo or redo (DESIGN.md: no greyed-out buttons).
        .children(can_undo.then(|| IconButton::new(&UNDO).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Large).help(t::undo()).shortcut(crate::shortcuts::label("undo")).on_press(super::undo).build(k).key("markup-undo").preserve_focus_on_press(true)))
        .children(can_redo.then(|| IconButton::new(&REDO).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Large).help(t::redo()).shortcut(crate::shortcuts::label("redo")).on_press(super::redo).build(k).key("markup-redo").preserve_focus_on_press(true)));
    Some(
        col()
            .key("markup-row")
            .w_full()
            .h(40.0)
            .child(row().w_full().grow(1.0).px(6.0).center_y().justify_between().child(tools).child(history))
            .child(el().w_full().h(1.0).fill(k.c.border_muted)),
    )
}

/// The colour popover and the note editor, in the window's layer.
pub fn layers(s: &App, k: &Kit, layer: &mut Vec<El>) {
    super::forms::layers(s, k, layer);
    super::sign::layers(s, k, layer);
    let mk = &s.edit.mk;
    if mk.color_open {
        let swatches = row().gap(6.0).children((0..COLORS.len()).map(|i| {
            let ring = if i == mk.color { k.c.border_focus } else { Color { a: 0.0, ..k.c.border_focus } };
            el().key(format!("color-{i}")).role("button").label(COLORS[i].0.text()).help(COLORS[i].0.text()).padding(2.0).radius(12.0).border(2.0, ring).child(swatch(color(i, false), 18.0, k)).on_press(move |s: &mut App| pick_color(s, i))
        }));
        let _ = color_popover(s, k).padding(8.0).child(swatches).build(k, layer);
    }
    if mk.note_open {
        let field = text_input(&mk.note, k.ty.ui)
            .key("note-text")
            .placeholder(t::markup_note().to_string(), k.c.text_faint)
            .w(240.0)
            .min_h(72.0)
            .max_lines(12)
            .px(8.0)
            .py(6.0)
            .radius(k.radius.md)
            .fill(k.c.bg_base)
            .border(1.0, k.c.border_base)
            .color(k.c.text_base)
            .caret(k.c.text_base, k.selection())
            .on_edit(|s: &mut App| &mut s.edit.mk.note);
        let actions = row()
            .w_full()
            .pt(8.0)
            .justify_between()
            .child(IconButton::new(&ic::TRASH).variant(IconButtonVariant::GhostMuted).help(t::markup_delete_note()).on_press(delete_picked).build(k).key("note-delete"))
            .child(Button::new(t::done()).control_size(ControlSize::Regular).on_press(close_note).build(k).key("note-done"));
        let _ = Popover::new("markup-note").label(t::markup_note()).trigger(el()).open(true).placement(Placement::RightStart).on_close(close_note).padding(10.0).child(field).child(actions).build(k, layer);
    }
}

// ---- Acting ----

fn markup(s: &App, shape: Shape) -> Markup {
    let highlight = matches!(shape, Shape::Highlight(_));
    // A note is a filled icon: the lighter step, like a highlight but opaque.
    let c = rgb(color(s.edit.mk.color, highlight || matches!(shape, Shape::Note(_))));
    let opacity = if highlight { HIGHLIGHT_OPACITY } else { 1.0 };
    Markup { shape, color: c, opacity, width: WIDTH, contents: None }
}

fn add(s: &mut App, page: usize, m: Markup) -> Option<Ref> {
    let (id, date) = annots::stamp();
    match super::apply(s, Op::AddMarkup { page, markup: m, id, date }) {
        Some(OpResult::Annot(r)) => Some(r),
        _ => None,
    }
}

/// The selected text, highlighted, underlined or struck through with the current tool: one
/// annotation per page, one rectangle per line.
fn mark_selection(s: &mut App) {
    let Some(tab) = s.tab() else { return };
    let (Some(doc), Some(sel)) = (tab.doc.clone(), tab.view.selection) else { return };
    if sel.is_empty() {
        return;
    }
    let (a, b) = sel.range();
    let mut marks = Vec::new();
    for p in a.page..=b.page.min(doc.page_count().saturating_sub(1)) {
        let Ok(tp) = doc.text_page(p) else { continue };
        if let Some(r) = sel.page_range(p, tp.chars.len()) {
            let rects: Vec<[f64; 4]> = tp.range_rects(r).iter().filter(|r| r.width() > 0.5).map(|r| [r.x0 as f64, r.y0 as f64, r.x1 as f64, r.y1 as f64]).collect();
            if !rects.is_empty() {
                marks.push((p, rects));
            }
        }
    }
    let tool = s.edit.mk.tool;
    for (p, rects) in marks {
        let shape = match tool {
            Tool::Underline => Shape::Underline(rects),
            Tool::StrikeOut => Shape::StrikeOut(rects),
            _ => Shape::Highlight(rects),
        };
        let m = markup(s, shape);
        add(s, p, m);
    }
    if let Some(t) = s.tab_mut() {
        t.view.selection = None;
    }
}

/// After the text selection's drag (the viewer's): a text tool marks what was selected.
pub fn after_select(s: &mut App, phase: Phase) {
    if phase == Phase::Up && s.edit.mk.on && matches!(s.edit.mk.tool, Tool::Highlight | Tool::Underline | Tool::StrikeOut) {
        mark_selection(s);
    }
}

fn picked_annot(s: &App) -> Option<(usize, annots::PageAnnot)> {
    let (page, r) = s.edit.mk.picked?;
    let ed = s.tab()?.edit.editor.as_ref()?;
    annots::list(&ed.doc, page).ok()?.into_iter().find(|a| a.annot == r).map(|a| (page, a))
}

fn pick_color(s: &mut App, i: usize) {
    s.edit.mk.color = i;
    s.edit.mk.color_open = false;
    // A picked annotation takes it.
    if let Some((page, a)) = picked_annot(s)
        && let Some(mut m) = a.markup
    {
        m.color = rgb(color(i, matches!(m.shape, Shape::Highlight(_) | Shape::Note(_))));
        super::apply(s, Op::EditMarkup { page, annot: a.annot, markup: m, date: annots::stamp().1 });
    }
}

fn delete_picked(s: &mut App) {
    s.edit.mk.note_open = false;
    if let Some((page, r)) = s.edit.mk.picked.take() {
        super::apply(s, Op::DeleteAnnots { items: vec![(page, r)] });
    }
}

/// Close the note editor, keeping its text if it changed.
fn close_note(s: &mut App) {
    if !std::mem::take(&mut s.edit.mk.note_open) {
        return;
    }
    let text = s.edit.mk.note.text.trim().to_string();
    if let Some((page, a)) = picked_annot(s)
        && let Some(mut m) = a.markup
        && m.contents.as_deref().unwrap_or("") != text
    {
        m.contents = (!text.is_empty()).then_some(text);
        super::apply(s, Op::EditMarkup { page, annot: a.annot, markup: m, date: annots::stamp().1 });
    }
}

fn open_note(s: &mut App) {
    let text = picked_annot(s).and_then(|(_, a)| a.markup.and_then(|m| m.contents)).unwrap_or_default();
    s.edit.mk.note = TextEdit::new(text);
    s.edit.mk.note_open = true;
}

fn shifted(shape: &Shape, d: [f64; 2]) -> Option<Shape> {
    let p = |q: &[f64; 2]| [q[0] + d[0], q[1] + d[1]];
    let r = |q: &[f64; 4]| [q[0] + d[0], q[1] + d[1], q[2] + d[0], q[3] + d[1]];
    Some(match shape {
        // Text marks belong to their text.
        Shape::Highlight(_) | Shape::Underline(_) | Shape::StrikeOut(_) => return None,
        Shape::Note(at) => Shape::Note(p(at)),
        Shape::Ink(st) => Shape::Ink(st.iter().map(|s| s.iter().map(p).collect()).collect()),
        Shape::Square(q) => Shape::Square(r(q)),
        Shape::Arrow(a, b) => Shape::Arrow(p(a), p(b)),
    })
}

/// The annotation under a page point, topmost first.
pub(super) fn pick(s: &App, page: usize, pt: [f64; 2]) -> Option<Ref> {
    let ed = s.tab()?.edit.editor.as_ref()?;
    let inside = |r: &[f64; 4], pad: f64| pt[0] >= r[0] - pad && pt[0] <= r[2] + pad && pt[1] >= r[1] - pad && pt[1] <= r[3] + pad;
    annots::list(&ed.doc, page).ok()?.into_iter().rev().find(|a| match &a.markup {
        Some(Markup { shape: Shape::Highlight(rs) | Shape::Underline(rs) | Shape::StrikeOut(rs), .. }) => rs.iter().any(|r| inside(r, 1.0)),
        _ => inside(&a.rect, 2.0),
    }).map(|a| a.annot)
}

fn page_point(s: &App, page: usize, d: &Drag) -> Option<[f64; 2]> {
    let tab = s.tab()?;
    let l = &tab.view.layout;
    let sz = l.sizes.get(page)?;
    let x = ((tab.view.scroll[0] + d.x - l.lefts[page]) / l.zoom).clamp(0.0, sz.w);
    let y = ((tab.view.scroll[1] + d.y - l.tops[page]) / l.zoom).clamp(0.0, sz.h);
    Some([x as f64, y as f64])
}

/// The viewer's drag, in markup mode: drawing, placing notes, picking and moving annotations.
/// False leaves it to the text selection (the text tools, and Select off any annotation).
pub fn on_drag(s: &mut App, d: &mut Drag) -> bool {
    if !s.edit.mk.on {
        return false;
    }
    // Picking reads the annotations through the editor (a save closes it).
    if d.phase == Phase::Down && super::editor(s).is_none() {
        return false;
    }
    let Some(tab) = s.tab() else { return false };
    if tab.doc.is_none() || tab.view.layout.len() == 0 || tab.view.pinch != 1.0 {
        return false;
    }
    let page = match (d.phase, &s.edit.mk.drawing, s.edit.mk.picked) {
        (Phase::Down, _, _) => tab.view.layout.to_page(Point::new(tab.view.scroll[0] + d.x, tab.view.scroll[1] + d.y)).0,
        (_, Some((p, _)), _) => *p,
        (_, None, Some((p, _))) => p,
        _ => tab.view.layout.to_page(Point::new(tab.view.scroll[0] + d.x, tab.view.scroll[1] + d.y)).0,
    };
    let Some(pt) = page_point(s, page, d) else { return false };
    if super::sign::on_drag(s, page, pt, d) || super::picture::on_drag(s, page, pt, d) {
        return true;
    }
    let tool = s.edit.mk.tool;
    match tool {
        Tool::Highlight | Tool::Underline | Tool::StrikeOut => false,
        Tool::Text => {
            if d.phase == Phase::Down {
                super::text_edit::press(s, page, pt);
            }
            true
        }
        Tool::Select => match d.phase {
            Phase::Down => {
                close_note(s);
                s.edit.mk.color_open = false;
                match pick(s, page, pt) {
                    Some(r) => {
                        s.edit.mk.picked = Some((page, r));
                        s.edit.mk.moving = Some((pt, [0.0, 0.0]));
                        true
                    }
                    None => {
                        s.edit.mk.picked = None;
                        false
                    }
                }
            }
            Phase::Move => match s.edit.mk.moving {
                Some((from, _)) => {
                    s.edit.mk.moving = Some((from, [pt[0] - from[0], pt[1] - from[1]]));
                    true
                }
                None => false,
            },
            Phase::Up => match s.edit.mk.moving.take() {
                Some((_, off)) => {
                    // A drag's distance on screen, not a click's jitter (`sign::DRAG`).
                    let z = s.tab().map_or(1.0, |t| t.view.layout.zoom);
                    let moved = off[0].hypot(off[1]) * z as f64 >= super::sign::DRAG;
                    if let Some((page, a)) = picked_annot(s)
                        && let Some(m) = a.markup
                    {
                        if moved {
                            if let Some(shape) = shifted(&m.shape, off) {
                                super::apply(s, Op::EditMarkup { page, annot: a.annot, markup: Markup { shape, ..m }, date: annots::stamp().1 });
                            }
                        } else if matches!(m.shape, Shape::Note(_)) {
                            open_note(s);
                        }
                    }
                    true
                }
                None => false,
            },
        },
        Tool::Note => {
            if d.phase == Phase::Down {
                close_note(s);
                let h = annots::NOTE / 2.0;
                let m = markup(s, Shape::Note([pt[0] - h, pt[1] - h]));
                if let Some(r) = add(s, page, m) {
                    s.edit.mk.picked = Some((page, r));
                    open_note(s);
                }
            }
            true
        }
        Tool::Ink | Tool::Rect | Tool::Arrow | Tool::Redact => {
            match d.phase {
                Phase::Down => {
                    close_note(s);
                    s.edit.mk.picked = None;
                    s.edit.mk.drawing = Some((page, vec![pt]));
                }
                Phase::Move => {
                    if let Some((_, pts)) = &mut s.edit.mk.drawing {
                        match tool {
                            // A point at least half a point from the last one.
                            Tool::Ink => {
                                if pts.last().is_none_or(|l| (l[0] - pt[0]).abs() + (l[1] - pt[1]).abs() > 0.5) {
                                    pts.push(pt);
                                }
                            }
                            _ => {
                                pts.truncate(1);
                                pts.push(pt);
                            }
                        }
                    }
                }
                Phase::Up => {
                    if let Some((page, pts)) = s.edit.mk.drawing.take() {
                        let (a, b) = (pts[0], *pts.last().unwrap_or(&pts[0]));
                        let size = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
                        let r = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])];
                        if tool == Tool::Redact {
                            // A drag marks an area; a click on a mark takes it away.
                            if size > 2.0 {
                                super::redact::add(s, page, r);
                            } else {
                                super::redact::remove_at(s, page, a);
                            }
                            return true;
                        }
                        let shape = match tool {
                            Tool::Ink => Some(Shape::Ink(vec![pts])),
                            Tool::Rect if size > 2.0 => Some(Shape::Square([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])])),
                            Tool::Arrow if size > 4.0 => Some(Shape::Arrow(a, b)),
                            _ => None,
                        };
                        if let Some(shape) = shape {
                            let m = markup(s, shape);
                            add(s, page, m);
                        }
                    }
                }
            }
            true
        }
    }
}

/// The pointer over the pages: an arrow for drawing, the hand over a picked annotation.
pub fn cursor(s: &App) -> Option<Cursor> {
    let mk = &s.edit.mk;
    if !mk.on {
        return None;
    }
    if let Some(c) = super::sign::cursor(s) {
        return Some(c);
    }
    match mk.tool {
        Tool::Select | Tool::Highlight | Tool::Underline | Tool::StrikeOut | Tool::Text => None,
        _ => Some(Cursor::Crosshair),
    }
}

/// Keys in markup mode: ⌫ deletes the picked annotation; Esc puts down the tool, then leaves
/// the mode. True when it took the key.
pub fn on_key(s: &mut App, e: &KeyEvent) -> bool {
    let mk = &s.edit.mk;
    if !mk.on || mk.note_open || s.edit.rd.confirm || s.edit.sg.create.is_some() || s.edit.te.open.is_some() {
        return false;
    }
    if e.key == Key::Escape && (super::sign::escape(s) || super::picture::reset(s)) {
        return true;
    }
    if matches!(e.key, Key::Backspace | Key::Delete) && super::picture::delete(s) {
        return true;
    }
    let mk = &s.edit.mk;
    match e.key {
        Key::Backspace | Key::Delete if mk.picked.is_some() => delete_picked(s),
        Key::Backspace | Key::Delete if mk.tool == Tool::Redact => {
            super::redact::remove_last(s);
        }
        Key::Escape if mk.color_open => s.edit.mk.color_open = false,
        Key::Escape if mk.picked.is_some() => s.edit.mk.picked = None,
        Key::Escape if mk.tool != Tool::Select => s.edit.mk.tool = Tool::Select,
        Key::Escape => toggle(s),
        _ => return false,
    }
    true
}

/// What markup draws on page `i` (at zoom `z`): the shape being drawn, and the picked
/// annotation's outline (where it would go while it's dragged).
pub fn overlay(s: &App, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    e = super::forms::overlay(s, i, z, k, e);
    e = super::picture::page(s, i, z, k, e);
    e = super::text_edit::linger(s, i, z, e);
    let mk = &s.edit.mk;
    if !mk.on {
        return e;
    }
    let Some(tab) = s.tab() else { return e };
    let Some(sz) = tab.view.layout.sizes.get(i) else { return e };
    let (w, h) = (sz.w * z, sz.h * z);
    e = super::redact::overlay(s, i, z, k, e);
    if let Some((p, pts)) = &mk.drawing
        && *p == i
    {
        let c = color(mk.color, false);
        let zp = |q: &[f64; 2]| [q[0] as f32 * z, q[1] as f32 * z];
        let lw = WIDTH as f32 * z;
        let (a, b) = (zp(&pts[0]), zp(pts.last().unwrap_or(&pts[0])));
        let shape = match mk.tool {
            Tool::Ink => Drawn::new().stroke(pts.iter().map(zp).collect::<Vec<_>>(), lw, c),
            Tool::Rect => Drawn::new().stroke(vec![a, [b[0], a[1]], b, [a[0], b[1]], a], lw, c),
            Tool::Redact => Drawn::new().stroke(vec![a, [b[0], a[1]], b, [a[0], b[1]], a], 1.5, crate::chrome::kit(false).c.border_strong),
            _ => {
                let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
                let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                let (ux, uy) = (dx / len, dy / len);
                let l = (WIDTH as f32 * 4.0).max(8.0) * z;
                let (cs, sn) = (0.866f32, 0.5f32);
                let w1 = [b[0] + l * (ux * cs - uy * sn), b[1] + l * (ux * sn + uy * cs)];
                let w2 = [b[0] + l * (ux * cs + uy * sn), b[1] + l * (-ux * sn + uy * cs)];
                Drawn::new().line(a, b, lw, LineCap::Round, c).stroke(vec![w1, b, w2], lw, c)
            }
        };
        e = e.child(canvas(shape).key("markup-drawing").absolute(0.0, 0.0).size(w, h));
    }
    e = super::sign::overlay(s, i, z, k, e);
    e = super::text_edit::overlay(s, i, z, k, e);
    if let Some((p, a)) = picked_annot(s)
        && p == i
        && !super::sign::frames(&a.subtype)
    {
        let off = mk.moving.map_or([0.0, 0.0], |(_, o)| o);
        let r = a.rect;
        let (x0, y0) = ((r[0] + off[0]) as f32 * z - 2.0, (r[1] + off[1]) as f32 * z - 2.0);
        let (rw, rh) = ((r[2] - r[0]) as f32 * z + 4.0, (r[3] - r[1]) as f32 * z + 4.0);
        // Keyed as rune-kit keys a popover's trigger: the note editor's anchor.
        e = e.child(el().key("markup-note-trigger").absolute(x0, y0).size(rw, rh).radius(2.0).border(1.5, k.c.border_focus));
    }
    e
}
