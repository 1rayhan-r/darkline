//! Notes: a document's notes (`/Text`) and its markups with a comment (a highlight that carries
//! one), as other apps make them too. A note is drawn as a marker of one size at any zoom, in the
//! theme colour (the page leaves notes out: `RenderRequest::no_zoom`), the colour it was given
//! kept in the file for other apps and shown as a dot. Pointing at one shows its first lines; a
//! click opens its bubble (`markup::layers`), where it's edited, recoloured or deleted. The
//! sidebar on the right (⌥⌘4) lists them all by page, searchable, selected with what's picked on
//! the page and the other way round, edited and deleted in place.

use super::markup;
use crate::app::App;
use reader_core::outline::PageAnnot;
use reader_core::Document;
use reader_i18n::t;
use reader_ops::edit::annots;
use reader_ops::edit::Op;
use rune::{Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, icon, row, text, text_input};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit};
use rune_theme_opencode::icons as ic;
use std::sync::{Arc, Mutex};

/// A note marker's side, in view points, whatever the zoom; a commented markup's, smaller; and
/// the badge a commented markup gets where there's no margin and no room beside the page.
pub const MARKER: f32 = 20.0;
const SMALL: f32 = 16.0;
const BADGE: f32 = 12.0;
/// Whether markers show (View ▸ Show notes, ⇧⌥⌘4), in settings.toml; on unless turned off.
const SHOW: &str = "show-notes";
/// Up to this many pages the list is read on the spot (0.02–0.05 ms a page, M5); beyond, on a
/// thread, the last list shown meanwhile.
const QUICK_PAGES: usize = 400;

#[derive(Default)]
pub struct State {
    /// The sidebar on the right is open.
    pub open: bool,
    pub query: TextEdit,
    /// The marker under the pointer: its page and place in `/Annots`.
    pub hover: Option<(usize, usize)>,
    /// The listed note whose text is being edited in the list, and its text.
    pub editing: Option<(usize, usize)>,
    pub text: TextEdit,
    /// Where the keys go on the next poll (`take_focus`): into the list, a row's field, the row
    /// now at a place in the list (after a delete), or a marker on the page (Next note).
    focus: Option<Focus>,
    list: Arc<Mutex<Listed>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Focus {
    List,
    Field,
    Row(usize),
    Marker(usize, usize),
}

#[derive(Default)]
struct Listed {
    /// The document the list is of, and the list.
    doc: u64,
    notes: Arc<Vec<Note>>,
    /// A document being read on a thread.
    reading: u64,
}

/// A note or a commented markup, with its replies.
#[derive(Clone, Debug)]
pub struct Note {
    pub page: usize,
    pub annot: PageAnnot,
    /// The text under a text mark.
    pub quote: Option<String>,
    /// Replies with words, oldest first (review states aren't replies to read).
    pub replies: Vec<PageAnnot>,
}

/// What the list shows: notes, and markups with a comment (a text box's words are on the page).
fn listed(a: &PageAnnot) -> bool {
    a.reply_to.is_none() && (a.note() || (a.contents.is_some() && a.subtype != "FreeText"))
}

/// Page `p`'s notes, in reading order (top to bottom, then left to right).
fn page_notes(doc: &Document, p: usize) -> Vec<Note> {
    let list = doc.annots(p);
    let mut out: Vec<Note> = list
        .iter()
        .filter(|a| listed(a))
        .map(|a| Note {
            page: p,
            annot: a.clone(),
            quote: None,
            replies: list.iter().filter(|r| r.reply_to == Some(a.index) && r.state.is_none() && r.contents.is_some()).cloned().collect(),
        })
        .collect();
    if out.iter().any(|n| n.annot.text_mark()) && let Ok(tp) = doc.text_page(p) {
        for n in out.iter_mut().filter(|n| n.annot.text_mark()) {
            n.quote = quote(&tp, &n.annot);
        }
    }
    out.sort_by(|a, b| a.annot.rect[1].total_cmp(&b.annot.rect[1]).then(a.annot.rect[0].total_cmp(&b.annot.rect[0])));
    out
}

/// The text under a text mark's lines.
fn quote(tp: &reader_core::text::TextPage, a: &PageAnnot) -> Option<String> {
    let inside = |c: &reader_core::text::TextChar| {
        let m = c.quad.bbox().center();
        a.lines.iter().any(|r| m.x >= r[0] - 1.0 && m.x <= r[2] + 1.0 && m.y >= r[1] - 1.0 && m.y <= r[3] + 1.0)
    };
    let hits: Vec<usize> = tp.chars.iter().enumerate().filter(|(_, c)| inside(c)).map(|(i, _)| i).collect();
    let (a, b) = (hits.first()?, hits.last()?);
    Some(tp.text_range(*a..*b + 1).split_whitespace().collect::<Vec<_>>().join(" ")).filter(|q| !q.is_empty())
}

/// The first words of `s`, about `n` characters, cut at a word.
fn first_words(s: &str, n: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= n {
        return flat;
    }
    let cut: String = flat.chars().take(n).collect();
    format!("{}…", cut.rsplit_once(' ').map_or(cut.as_str(), |(a, _)| a))
}

/// What a screen reader calls a marker: its kind and first words ("Note: Check the title…",
/// "Comment on “transduction”: Is dominant…").
fn marker_name(doc: &Document, p: usize, a: &PageAnnot) -> String {
    let words = a.contents.as_deref().map(|w| first_words(w, 60)).unwrap_or_default();
    let q = (!a.note() && a.text_mark()).then(|| doc.text_page(p).ok().and_then(|tp| quote(&tp, a))).flatten();
    match q {
        Some(q) => t::comment_marker(first_words(&q, 30), words),
        None if words.is_empty() => t::markup_note().to_string(),
        None => t::note_marker(words),
    }
}

fn read_all(doc: &Document) -> Vec<Note> {
    (0..doc.page_count()).flat_map(|p| page_notes(doc, p)).collect()
}

/// The shown document's notes: read now for a short document, else on a thread (the previous
/// list meanwhile, and a redraw when it's ready).
pub fn all(s: &App) -> Arc<Vec<Note>> {
    let Some(doc) = s.tab().and_then(|t| t.doc.clone()) else { return Arc::default() };
    let shared = s.edit.nt.list.clone();
    let mut l = shared.lock().unwrap();
    if l.doc == doc.id() {
        return l.notes.clone();
    }
    if doc.page_count() <= QUICK_PAGES {
        (l.doc, l.notes) = (doc.id(), Arc::new(read_all(&doc)));
        return l.notes.clone();
    }
    if l.reading != doc.id() {
        l.reading = doc.id();
        let (waker, shared) = (s.waker.clone(), shared.clone());
        std::thread::spawn(move || {
            let notes = Arc::new(read_all(&doc));
            let mut l = shared.lock().unwrap();
            if l.reading == doc.id() {
                (l.doc, l.notes) = (doc.id(), notes);
            }
            drop(l);
            if let Some(w) = waker {
                w();
            }
        });
    }
    l.notes.clone()
}

/// The note at place `index` of page `page`, as listed.
pub fn note(s: &App, page: usize, index: usize) -> Option<Note> {
    let doc = s.tab()?.doc.as_ref()?;
    page_notes(doc, page).into_iter().find(|n| n.annot.index == index)
}

/// The picked annotation's page and place in `/Annots`, as the shown document lists it.
pub fn picked(s: &App) -> Option<(usize, usize)> {
    let (page, r) = s.edit.mk.picked?;
    let tab = s.tab()?;
    let ed = tab.edit.editor.as_ref()?;
    tab.doc.as_ref()?.annots(page).iter().find(|a| annots::at(&ed.doc, page, a.index) == Some(r)).map(|a| (page, a.index))
}

/// The paper's kit: markers sit on the page, white in both appearances.
fn paper() -> &'static Kit {
    crate::chrome::kit(false)
}

/// Whether markers show: View ▸ Show notes.
pub fn markers_on() -> bool {
    crate::config::switch(SHOW).unwrap_or(true)
}

/// View ▸ Show notes: markers off (highlights stay: they're the page's marks) or on again,
/// remembered.
pub fn toggle_markers(s: &mut App) {
    crate::config::set(SHOW, (markers_on()).then_some(false));
    s.edit.nt.hover = None;
    s.mark_dirty();
}

/// A marker placed on its page (page-local view points): its note, where, its side, and whether
/// it's a markup's comment, beside the text (a note is where it was put).
#[derive(Clone, Debug)]
pub struct Placed {
    pub annot: PageAnnot,
    pub x: f32,
    pub y: f32,
    pub side: f32,
    pub comment: bool,
}


/// Page `p`'s markers at zoom `z`, `room` view points free beside the page. A note sits where
/// it was put (its rectangle's top left, where the spec anchors the icon). A markup's comment
/// never covers text: just past the end of its line nearer its words, level with it (the other
/// end when that would touch text), side by side with others there; with no room on the page,
/// just outside it; without room there either, a small badge over its last line's end.
pub fn placed(doc: &Document, p: usize, z: f32, room: f32) -> Vec<Placed> {
    let list = doc.annots(p);
    let pw = doc.page_size(p).map_or(612.0, |s| s.w);
    let tp = if list.iter().any(|a| listed(a) && !a.note()) { doc.text_page(p).ok() } else { None };
    let mut out: Vec<Placed> = Vec::new();
    for a in list.iter().filter(|a| listed(a)) {
        if a.note() {
            out.push(Placed { annot: a.clone(), x: a.rect[0] * z, y: a.rect[1] * z, side: MARKER, comment: false });
            continue;
        }
        let first = a.lines.first().copied().unwrap_or(a.rect);
        let (cx, cy) = ((first[0] + first[2]) / 2.0, (first[1] + first[3]) / 2.0);
        // The text line the comment's words are on: its ends.
        let line = tp.as_ref().and_then(|tp| tp.lines.iter().find(|l| l.bbox.y0 <= cy && l.bbox.y1 >= cy && l.bbox.x0 <= cx && l.bbox.x1 >= cx)).map(|l| (l.bbox.x0, l.bbox.x1));
        let (left, right) = line.unwrap_or((first[0], first[2]));
        let y = cy * z - SMALL / 2.0;
        // A box clear of every line of text, and on the page.
        let clear = |x: f32| {
            let (x0, y0, x1, y1) = (x / z, y / z, (x + SMALL) / z, (y + SMALL) / z);
            x0 >= 0.0 && x1 <= pw && tp.as_ref().is_none_or(|tp| !tp.lines.iter().any(|l| l.bbox.x0 < x1 && l.bbox.x1 > x0 && l.bbox.y0 < y1 && l.bbox.y1 > y0))
        };
        let near_right = cx >= (left + right) / 2.0;
        let ends = [(right * z + 6.0, 1.0), (left * z - 6.0 - SMALL, -1.0)];
        let order = if near_right { [ends[0], ends[1]] } else { [ends[1], ends[0]] };
        let spot = order.into_iter().find_map(|(x, away)| {
            // Side by side, away from the text, with those already level with it on that side.
            let mut x = x;
            while out.iter().any(|o| o.comment && o.side == SMALL && (o.y - y).abs() < SMALL && (o.x - x).abs() < SMALL) {
                x += away * (SMALL + 4.0);
            }
            clear(x).then_some(x)
        });
        let x = match spot {
            Some(x) => x,
            None if room >= SMALL + 12.0 => if near_right { pw * z + 8.0 } else { -SMALL - 8.0 },
            None => {
                let last = a.lines.last().copied().unwrap_or(a.rect);
                out.push(Placed { annot: a.clone(), x: last[2] * z - BADGE / 2.0, y: last[1] * z - BADGE * 0.8, side: BADGE, comment: true });
                continue;
            }
        };
        out.push(Placed { annot: a.clone(), x, y, side: SMALL, comment: true });
    }
    // In page order, the order Tab visits them in.
    out.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    out
}

/// The free view points beside the shown pages, each side.
pub fn room(s: &App, page: usize) -> f32 {
    let Some(tab) = s.tab() else { return 0.0 };
    let l = &tab.view.layout;
    let w = l.sizes.get(page).map_or(0.0, |z| z.w * l.zoom);
    ((s.viewport[0] - w) / 2.0).max(0.0)
}

/// The picked markup's comment marker, where its bubble opens.
pub fn picked_marker(s: &App, z: f32) -> Option<(f32, f32, f32)> {
    let (page, index) = picked(s)?;
    let doc = s.tab()?.doc.as_ref()?;
    placed(doc, page, z, room(s, page)).into_iter().find(|m| m.comment && m.annot.index == index).map(|m| (m.x, m.y, m.side))
}

/// The note whose marker is under page point `pt` of page `page` at zoom `z`, topmost first
/// (a markup's comment marker takes its own clicks: `markers`).
pub fn under(doc: &Document, page: usize, pt: [f64; 2], z: f32) -> Option<PageAnnot> {
    let (x, y) = (pt[0] as f32 * z, pt[1] as f32 * z);
    doc.annots(page).iter().rev().filter(|a| a.note() && a.reply_to.is_none()).find(|a| {
        let (mx, my) = (a.rect[0] * z, a.rect[1] * z);
        x >= mx - 2.0 && x <= mx + MARKER + 2.0 && y >= my - 2.0 && y <= my + MARKER + 2.0
    }).cloned()
}

/// A note or a markup's comment, from its marker (a click, Return or Space): picked, its bubble
/// open, its words taking the keys.
fn open_comment(s: &mut App, page: usize, index: usize) {
    select(s, page, index);
    markup::open_picked_bubble(s);
}

fn marker(side: f32) -> El {
    let c = &paper().c;
    // A white ring keeps it apart from what's under it (a figure, a dark band).
    el().size(side, side).radius(side / 4.0).fill(c.bg_icon_button_contrast).border(1.5, c.white).center().child(icon(&ic::COMMENT, side * 0.6).color(c.submit_fg))
}

/// Page `i`'s note markers at zoom `z`, and the hovered one's first lines. The picked one, while
/// it's dragged, is drawn where it would go (`markup::overlay` draws its ring).
pub fn markers(s: &App, doc: &Document, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    let off = markup::moving(s).filter(|_| picked(s).is_some_and(|(p, _)| p == i));
    let held = picked(s);
    let on = markers_on();
    let pw = doc.page_size(i).map_or(612.0, |s| s.w) * z;
    for m in placed(doc, i, z, room(s, i)) {
        let at = (i, m.annot.index);
        // Show notes off: none but the one picked (from the list), while it is.
        if !on && held != Some(at) {
            continue;
        }
        let (mut x, mut y) = (m.x, m.y);
        if let Some(o) = off
            && held == Some(at)
            && !m.comment
        {
            (x, y) = (x + o[0] as f32 * z, y + o[1] as f32 * z);
        }
        let hover = move |s: &mut App, on: bool, _tx: &mut Tx| {
            let h = &mut s.edit.nt.hover;
            if on {
                *h = Some(at);
            } else if *h == Some(at) {
                *h = None;
            }
        };
        // A button to assistive technology and the keyboard (Tab visits them in page order;
        // Return or Space opens the bubble), the arrow over it, as a form field's control.
        let dragged = off.is_some() && held == Some(at) && !m.comment;
        let mut mk = marker(m.side)
            .key(format!("note-{i}-{}", m.annot.index))
            .absolute(x, y)
            .role("button")
            .label(marker_name(doc, i, &m.annot))
            .focusable(true)
            .focus_ring(2.0, 1.0, k.c.border_focus)
            .cursor(if dragged { Cursor::Move } else { Cursor::Default })
            .on_hover_change(hover);
        if m.comment {
            // Beside the text, over nothing to select: it takes its own click.
            mk = mk.on_press(move |s: &mut App| open_comment(s, at.0, at.1)).press_on_return();
        } else {
            // A note's own press: a drag moves it, a click opens it (`markup::note_drag`).
            mk = mk.on_drag(move |s: &mut App, d: &mut rune::Drag, _tx: &mut Tx| {
                if d.phase == rune::Phase::Down {
                    select(s, at.0, at.1);
                }
                let z = s.tab().map_or(1.0, |t| t.view.layout.zoom) as f64;
                markup::note_drag(s, d.phase, [d.dx as f64 / z, d.dy as f64 / z]);
            });
            mk = mk.on_key(move |s: &mut App, ev: &KeyEvent, _tx: &mut Tx| match &ev.key {
                Key::Enter => {
                    open_comment(s, at.0, at.1);
                    true
                }
                Key::Text(t) if t == " " => {
                    open_comment(s, at.0, at.1);
                    true
                }
                _ => false,
            });
        }
        e = e.child(mk);
        let pointed = s.edit.nt.hover == Some(at);
        // Pointed at, a comment's words are outlined, so its marker says which.
        if pointed && m.comment {
            for r in &m.annot.lines {
                e = e.child(el().absolute(r[0] * z - 2.0, r[1] * z - 1.0).size((r[2] - r[0]) * z + 4.0, (r[3] - r[1]) * z + 2.0).radius(2.0).border(1.5, k.c.border_focus));
            }
        }
        // Its first lines while pointed at, at once (not after a tooltip's delay), unless its
        // bubble is open; on the side with room.
        if pointed
            && !(markup::bubble_open(s) && held == Some(at))
            && let Some(words) = m.annot.contents.as_deref()
        {
            let c = &k.c;
            // A comment's under its line, its words in sight; a note's beside it.
            let (cx, cy) = if m.comment {
                ((x.min(pw - 260.0)).max(0.0), y + m.side + 6.0)
            } else if x > pw / 2.0 {
                (x - 266.0, y)
            } else {
                (x + m.side + 6.0, y)
            };
            let card = col().key("note-preview").absolute(cx, cy).w(260.0).px(10.0).py(7.0).radius(k.radius.md).fill(c.bg_base).border(1.0, c.border_base).child(text(words.to_string()).font(k.ty.small).color(c.text_base).wrap().max_lines(4));
            e = e.child(k.elevate(card, &k.elevation.floating));
        }
    }
    e
}

// ---- The sidebar ----

/// Notes is open, beside the frame: the toolbar's button, View ▸ Notes, ⌥⌘4. A narrow window has
/// room for one sidebar: opening it closes the other.
pub fn toggle(s: &mut App) {
    s.edit.nt.open = !s.edit.nt.open;
    if s.edit.nt.open && cramped(s) {
        s.sidebar = false;
    }
    // Opened, the keys go to the list: its picked row, else its first.
    if s.edit.nt.open {
        s.edit.nt.focus = Some(Focus::List);
    }
    s.mark_dirty();
    crate::tiles::sync(s);
}

/// Whether a second sidebar would leave the pages too little room (with one open, the frame
/// that's left).
pub fn cramped(s: &App) -> bool {
    s.canvas[0] > 0.0 && s.canvas[0] - crate::chrome::SIDEBAR_W < 480.0
}

pub fn shown(s: &App) -> bool {
    s.edit.nt.open && s.tab().is_some_and(|t| t.doc.is_some() && !t.reading.on)
}

/// How many notes the document has, for the toolbar's button.
pub fn count(s: &App) -> usize {
    all(s).len()
}

/// Pick note `index` of page `page` (from the list, or Next and Previous note) and bring it
/// into view: the editor finds it by its place.
pub fn select(s: &mut App, page: usize, index: usize) {
    markup::close_bubble(s);
    let Some(r) = super::editor(s).and_then(|ed| annots::at(&ed.doc, page, index)) else { return };
    s.edit.mk.picked = Some((page, r));
    let Some(a) = s.tab().and_then(|t| t.doc.as_ref()).and_then(|d| d.annots(page).iter().find(|a| a.index == index).cloned()) else { return };
    let (viewport, scale) = (s.viewport, s.scale);
    let Some(tab) = s.tab_mut() else { return };
    let l = &tab.view.layout;
    if page >= l.len() {
        return;
    }
    let z = l.zoom;
    let (top, bottom) = (l.tops[page] + a.rect[1] * z, l.tops[page] + a.rect[3].max(a.rect[1] + MARKER / z) * z);
    if top < tab.view.scroll[1] || bottom > tab.view.scroll[1] + viewport[1] {
        tab.view.scroll[1] = top - viewport[1] * 0.35;
    }
    let x = l.lefts[page] + a.rect[0] * z;
    if x < tab.view.scroll[0] || x + MARKER > tab.view.scroll[0] + viewport[0] {
        tab.view.scroll[0] = x - viewport[0] * 0.2;
    }
    tab.view.apply_scroll(viewport, scale);
    crate::tiles::sync(s);
}

/// Next note (or previous), after the picked one or from the page in view.
pub fn step(s: &mut App, forward: bool) {
    let notes = all(s);
    if notes.is_empty() {
        return;
    }
    let at = picked(s).and_then(|(p, i)| notes.iter().position(|n| n.page == p && n.annot.index == i));
    let i = match (at, forward) {
        (Some(i), true) => (i + 1) % notes.len(),
        (Some(i), false) => (i + notes.len() - 1) % notes.len(),
        (None, _) => {
            let page = s.tab().map_or(0, |t| t.view.vis.current);
            let first = notes.iter().position(|n| n.page >= page).unwrap_or(0);
            if forward { first } else { (first + notes.len() - 1) % notes.len() }
        }
    };
    let n = &notes[i];
    select(s, n.page, n.annot.index);
    // Its marker takes the keys, so Return opens it and Tab goes on from it.
    s.edit.nt.focus = Some(Focus::Marker(n.page, n.annot.index));
}

fn start_edit(s: &mut App, page: usize, index: usize) {
    select(s, page, index);
    let words = note(s, page, index).and_then(|n| n.annot.contents).unwrap_or_default();
    s.edit.nt.text = TextEdit::new(words);
    s.edit.nt.editing = Some((page, index));
    s.edit.nt.focus = Some(Focus::Field);
}

/// The list's edit, kept: the note's words (an emptied one too, as the bubble keeps it).
fn commit_edit(s: &mut App) {
    let Some((page, index)) = s.edit.nt.editing.take() else { return };
    let words = s.edit.nt.text.text.trim().to_string();
    let Some(r) = super::editor(s).and_then(|ed| annots::at(&ed.doc, page, index)) else { return };
    let Some(mut m) = super::editor(s).and_then(|ed| annots::list(&ed.doc, page).ok()).and_then(|l| l.into_iter().find(|a| a.annot == r)).and_then(|a| a.markup) else { return };
    if m.contents.as_deref().unwrap_or("") == words {
        return;
    }
    m.contents = (!words.is_empty()).then_some(words);
    super::apply(s, Op::EditMarkup { page, annot: r, markup: m, date: annots::stamp().1 });
}

fn delete(s: &mut App, page: usize, index: usize) {
    s.edit.nt.editing = None;
    // The row after it takes the keys (the one before, for the last).
    if let Some(k) = visible(s).iter().position(|n| n.page == page && n.annot.index == index) {
        s.edit.nt.focus = Some(Focus::Row(k));
    }
    if let Some(r) = super::editor(s).and_then(|ed| annots::at(&ed.doc, page, index)) {
        s.edit.mk.picked = None;
        super::apply(s, Op::DeleteAnnots { items: vec![(page, r)] });
    }
}

/// A date as the list and the bubble say it ("3 Mar 2026").
pub fn day(iso: &str) -> String {
    super::document::day_text(iso)
}

/// What kind of note it is, in words.
fn kind(a: &PageAnnot) -> &'static str {
    match a.subtype.as_str() {
        "Highlight" => t::markup_highlight(),
        "Underline" => t::markup_underline(),
        "StrikeOut" => t::markup_strike_through(),
        _ => t::markup_note(),
    }
}

/// The colour a note was given, as a dot (none for one without).
pub fn dot(c: Option<[f32; 3]>, k: &Kit) -> Option<El> {
    let [r, g, b] = c?;
    Some(el().size(8.0, 8.0).radius(4.0).fill(Color { r, g, b, a: 1.0 }).border(1.0, k.c.border_base).a11y_hidden())
}

/// Who and when, as the list and the bubble head a note.
pub fn byline(a: &PageAnnot) -> String {
    [a.author.clone(), a.modified.as_deref().map(day)].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn row_el(s: &App, n: &Note, selected: bool, k: &Kit) -> El {
    let c = &k.c;
    let (page, index) = (n.page, n.annot.index);
    let editing = s.edit.nt.editing == Some((page, index));
    let words = n.annot.contents.clone().unwrap_or_default();
    let mut meta = row().w_full().gap(6.0).center_y().children(dot(n.annot.color, k)).child(text(kind(&n.annot)).font(k.ty.small).color(c.text_faint)).child(el().grow(1.0));
    let by = byline(&n.annot);
    if !by.is_empty() {
        meta = meta.child(text(by).font(k.ty.small).color(c.text_faint).truncate().shrink());
    }
    if selected && !editing {
        meta = meta.child(IconButton::new(&ic::TRASH).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Small).help(t::markup_delete_note()).on_press(move |s: &mut App| delete(s, page, index)).build(k).key("note-row-delete"));
    }
    let mut r = col()
        .key(format!("n-{page}-{index}"))
        .role("option")
        .label(if words.is_empty() { kind(&n.annot).to_string() } else { words.clone() })
        .w_full()
        .px(8.0)
        .py(7.0)
        .gap(3.0)
        .radius(k.radius.md)
        // Focusable while its field is open too: a row that stopped being so sent the keys to
        // the next row, which picked it.
        .focusable(true)
        .focus_selected(selected)
        .child(meta);
    if let Some(q) = &n.quote {
        r = r.child(text(q.clone()).font(k.ty.small).color(c.text_muted).wrap().max_lines(2));
    }
    r = if editing {
        r.child(
            text_input(&s.edit.nt.text, k.ty.ui)
                .key("note-row-text")
                .autofocus()
                .placeholder(t::markup_note().to_string(), c.text_faint)
                .w_full()
                .min_h(48.0)
                .max_lines(12)
                .px(6.0)
                .py(4.0)
                .radius(k.radius.sm)
                .fill(c.bg_base)
                .border(1.0, c.border_focus)
                .color(c.text_base)
                .caret(c.text_base, k.selection())
                .on_edit(|s: &mut App| &mut s.edit.nt.text)
                .on_focus_change(|s: &mut App, on: bool, _tx: &mut Tx| {
                    if !on {
                        commit_edit(s);
                    }
                }),
        )
    } else if words.is_empty() {
        r
    } else {
        r.child(text(words).font(k.ty.ui).color(c.text_base).wrap().max_lines(4))
    };
    if !n.replies.is_empty() {
        r = r.child(text(t::note_replies(n.replies.len() as u64)).font(k.ty.small).color(c.text_faint));
    }
    if editing {
        return r.fill(c.pressed);
    }
    let r = k.interactive(r.hover_group())
        .on_press(move |s: &mut App| {
            commit_edit(s);
            select(s, page, index);
        })
        .on_double_press(move |s: &mut App| start_edit(s, page, index))
        .on_focus_change(move |s: &mut App, on: bool, _tx: &mut Tx| {
            if on && picked(s) != Some((page, index)) {
                select(s, page, index);
            }
        })
        .on_key(move |s: &mut App, ev: &KeyEvent, _tx: &mut Tx| match ev.key {
            Key::Enter => {
                start_edit(s, page, index);
                true
            }
            Key::Backspace | Key::Delete => {
                delete(s, page, index);
                true
            }
            _ => false,
        });
    if selected { r.fill(c.pressed) } else { r }
}

/// The notes the list shows: all, or those its search finds.
fn visible(s: &App) -> Vec<Note> {
    let query = s.edit.nt.query.text.trim().to_lowercase();
    all(s)
        .iter()
        .filter(|n| query.is_empty() || [n.annot.contents.as_deref(), n.quote.as_deref(), n.annot.author.as_deref()].into_iter().flatten().chain(n.replies.iter().filter_map(|r| r.contents.as_deref())).any(|w| w.to_lowercase().contains(&query)))
        .cloned()
        .collect()
}

/// The element that takes the keys now, if the list or Next note asked for it (`app::poll`).
pub fn take_focus(s: &mut App) -> Option<String> {
    let f = s.edit.nt.focus.take()?;
    let row = |n: &Note| format!("n-{}-{}", n.page, n.annot.index);
    match f {
        Focus::Marker(page, index) => Some(format!("note-{page}-{index}")),
        _ if !shown(s) => None,
        Focus::Field => Some("note-row-text".into()),
        Focus::List => {
            let (rows, p) = (visible(s), picked(s));
            rows.iter().find(|n| Some((n.page, n.annot.index)) == p).or(rows.first()).map(row)
        }
        Focus::Row(k) => {
            let rows = visible(s);
            rows.get(k.min(rows.len().saturating_sub(1))).map(row)
        }
    }
}

/// The sidebar on the right: Notes, its count, the search field and the list by page.
pub fn sidebar(s: &App, k: &Kit) -> Option<El> {
    if !shown(s) {
        return None;
    }
    let c = &k.c;
    let notes = all(s);
    let query = s.edit.nt.query.text.trim().to_lowercase();
    let matches = |n: &&Note| query.is_empty() || [n.annot.contents.as_deref(), n.quote.as_deref(), n.annot.author.as_deref()].into_iter().flatten().chain(n.replies.iter().filter_map(|r| r.contents.as_deref())).any(|w| w.to_lowercase().contains(&query));
    let shown: Vec<&Note> = notes.iter().filter(matches).collect();
    let picked = picked(s);
    let close = IconButton::new(&ic::SIDEBAR).variant(IconButtonVariant::GhostMuted).help(t::close()).shortcut(crate::keymap::label("notes")).on_press(toggle).build(k).key("notes-close");
    let head = row()
        .key("notes-head")
        .w_full()
        .h(40.0)
        .pl(10.0)
        .pr(4.0)
        .gap(6.0)
        .center_y()
        .child(text(t::notes()).font(TextStyle { weight: 600.0, ..k.ty.ui }).color(c.text_base))
        .children((!notes.is_empty()).then(|| text(notes.len().to_string()).font(k.ty.ui.features(crate::chrome::TNUM)).color(c.text_faint)))
        .child(el().grow(1.0))
        .child(close);
    let mut side = col().key("notes").role("complementary").label(t::notes()).w(crate::chrome::SIDEBAR_W).h_full().min_h(0.0).child(head);
    if !notes.is_empty() {
        side = side.child(
            row().key("notes-search-row").w_full().px(6.0).pb(6.0).child(
                text_input(&s.edit.nt.query, k.ty.ui)
                    .key("notes-search")
                    .single_line()
                    .label(t::search_notes())
                    .placeholder(t::search_notes().to_string(), c.text_faint)
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .radius(k.radius.md)
                    .fill(c.bg_base)
                    .border(1.0, c.border_base)
                    .color(c.text_base)
                    .caret(c.text_base, k.selection())
                    .on_edit(|s: &mut App| &mut s.edit.nt.query),
            ),
        );
    }
    let empty = |words: String, button: El| col().key("notes-empty").w_full().grow(1.0).center().gap(10.0).px(16.0).child(text(words).font(k.ty.ui).color(c.text_muted).wrap().align(rune::Align::Center)).child(button);
    if notes.is_empty() {
        let add = Button::new(t::add_note()).on_press(|s: &mut App| markup::set_tool(s, markup::Tool::Note)).build(k).key("notes-add");
        return Some(side.child(empty(t::notes_empty().to_string(), add)));
    }
    if shown.is_empty() {
        let clear = Button::new(t::clear_search()).variant(ButtonVariant::Ghost).control_size(ControlSize::Regular).on_press(|s: &mut App| s.edit.nt.query = TextEdit::default()).build(k).key("notes-clear");
        return Some(side.child(empty(t::notes_no_match(s.edit.nt.query.text.trim()), clear)));
    }
    let mut list = col().key("notes-list").role("listbox").label(t::notes()).focus_group().w_full().grow(1.0).min_h(0.0).px(4.0).pb(8.0).scroll(ScrollSpec::default());
    let mut page = usize::MAX;
    for n in shown {
        if n.page != page {
            page = n.page;
            list = list.child(text(t::page_n(page as u64 + 1)).key(format!("notes-p{page}")).font(TextStyle { weight: 600.0, ..k.ty.small }).color(c.text_faint).pl(8.0).pt(10.0).pb(4.0));
        }
        list = list.child(row_el(s, n, picked == Some((n.page, n.annot.index)), k));
    }
    Some(side.child(list))
}
