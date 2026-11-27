//! The page view: pages laid out in a continuous scroll, drawn from previews and sharp tiles,
//! with selection and search highlights, and the scroll, pinch and selection gestures.

use crate::app::App;
use crate::tab::Tab;
use crate::tiles::{Shown, preview_scale};
use reader_core::{Granularity, Point, Rect, Selection, TileKey, TileKind};
use rune::tok::{self, type_};
use rune::{Color, Cursor, Drag, El, GesturePhase, MagnifyEvent, Phase, WheelEvent, col, el, text};

pub fn canvas_bg(dark: bool) -> Color {
    if dark { Color { r: 0.11, g: 0.11, b: 0.12, a: 1.0 } } else { Color { r: 0.90, g: 0.90, b: 0.91, a: 1.0 } }
}

const SELECTION: Color = Color { r: 0.20, g: 0.47, b: 0.96, a: 0.32 };
const HIT: Color = Color { r: 1.0, g: 0.80, b: 0.0, a: 0.40 };
const HIT_CURRENT: Color = Color { r: 1.0, g: 0.50, b: 0.0, a: 0.55 };

fn place(e: El, r: Rect) -> El {
    e.absolute(r.x0, r.y0).size(r.width(), r.height())
}

/// One bitmap placed on its page at the current zoom.
fn bitmap(key: &TileKey, s: &Shown, zoom: f32) -> El {
    let k = zoom / key.scale();
    let name = match key.kind {
        TileKind::Tile { col, row } => format!("t{}-{col}-{row}", key.scale_q),
        TileKind::Preview => "preview".into(),
    };
    show(el().key(name).absolute(s.x as f32 * k, s.y as f32 * k).size(s.w as f32 * k, s.h as f32 * k), s)
}

fn show(e: El, s: &Shown) -> El {
    match &s.px {
        Some(px) => e.pixels(px),
        None => e.fill(s.solid),
    }
}

fn page(app: &App, tab: &Tab, i: usize, dark: bool) -> El {
    let l = &tab.layout;
    let r = l.page_rect(i);
    let z = l.zoom;
    let mut e = el()
        .key(format!("page-{i}"))
        .absolute(r.x0, r.y0 - tab.origin_y)
        .size(r.width(), r.height())
        .fill(Color::WHITE)
        .shadow(1.0, if dark { 6.0 } else { 3.0 }, Color { r: 0.0, g: 0.0, b: 0.0, a: if dark { 0.5 } else { 0.18 } });
    let Some(doc) = &tab.doc else { return e };
    let id = doc.id();
    let sz = l.sizes[i];
    let pk = TileKey::preview(id, i, preview_scale(sz.w, sz.h));
    if let Some(s) = app.tiles.get(&pk) {
        e = e.child(show(el().absolute(0.0, 0.0).size(r.width(), r.height()), s));
    }
    // Older-zoom tiles first, current ones over them.
    let current_q = TileKey::quantize(z * app.scale);
    let mut tiles: Vec<(&TileKey, &Shown)> =
        app.tiles.iter().filter(|(k, _)| k.doc == id && k.page as usize == i && matches!(k.kind, TileKind::Tile { .. })).collect();
    tiles.sort_by_key(|(k, _)| (k.scale_q == current_q, match k.kind {
        TileKind::Tile { col, row } => (row, col),
        TileKind::Preview => (0, 0),
    }));
    for (k, s) in tiles {
        e = e.child(bitmap(k, s, z));
    }
    // The GPU draws the page here once its scene is ready (over the preview).
    if let Some(g) = &app.gpu
        && g.has(id, i)
    {
        e = e.child(crate::gpu::effect(id, i).key("gpu").absolute(0.0, 0.0).size(r.width(), r.height()));
    }
    // Search hits, then the selection.
    for (n, h) in tab.search.hits_on(i).iter().enumerate() {
        let first = tab.search.hits.partition_point(|x| x.page < i);
        let color = if tab.search.current == Some(first + n) { HIT_CURRENT } else { HIT };
        for r in &h.rects {
            e = e.child(place(el(), scale_rect(r, z).inflate(1.0, 1.0)).fill(color).radius(2.0));
        }
    }
    // A quiet note while the page's text is being recognised; it takes no input.
    if app.ocr.state(id, i) == Some(crate::ocr::State::Running) {
        let w = 128.0;
        e = e.child(
            el().key(format!("ocr-{i}"))
                .absolute((r.width() - w - 10.0).max(4.0), 10.0)
                .size(w, 20.0)
                .radius(10.0)
                .center()
                .fill(Color { r: 0.0, g: 0.0, b: 0.0, a: 0.5 })
                .child(text("Recognizing text…").font(type_::LABEL).color(Color { r: 1.0, g: 1.0, b: 1.0, a: 0.92 })),
        );
    }
    if let Some(sel) = &tab.selection
        && let Some(tp) = doc.text_page(i).ok()
        && let Some(range) = sel.page_range(i, tp.chars.len())
    {
        for r in tp.range_rects(range) {
            e = e.child(place(el(), scale_rect(&r, z)).fill(SELECTION));
        }
    }
    e
}

fn scale_rect(r: &Rect, z: f32) -> Rect {
    Rect::new(r.x0 * z, r.y0 * z, r.x1 * z, r.y1 * z)
}

/// Where a view point lands: page and page-space point.
fn hit(tab: &Tab, x: f32, y: f32) -> (usize, Point) {
    tab.layout.to_page(Point::new(tab.scroll[0] + x, tab.scroll[1] + y))
}

fn on_drag(s: &mut App, d: &mut Drag) {
    let Some(tab) = s.tab() else { return };
    let Some(doc) = tab.doc.clone() else { return };
    if tab.layout.len() == 0 || tab.pinch != 1.0 {
        return;
    }
    let (p, pt) = hit(tab, d.x, d.y);
    let Ok(tp) = doc.text_page(p) else { return };
    let caret = tp.caret_at(pt);
    if s.trace {
        eprintln!("trace: drag {:?} clicks {} at {:.1},{:.1} -> page {p} ({:.1},{:.1}) caret {caret}", d.phase, d.clicks, d.x, d.y, pt.x, pt.y);
    }
    let Some(tab) = s.tab_mut() else { return };
    match d.phase {
        Phase::Down => {
            let g = match d.clicks {
                0 | 1 => Granularity::Char,
                2 => Granularity::Word,
                _ => Granularity::Line,
            };
            // A double or triple click takes the word or line of the character under it; a
            // single press starts an empty selection at the caret that a drag grows.
            let at = if g == Granularity::Char { Some(caret) } else { tp.char_near(pt) };
            tab.selection = at.map(|i| Selection::start(&tp, i, g));
        }
        Phase::Move => {
            if let Some(sel) = &mut tab.selection {
                sel.extend(&tp, caret);
            }
        }
        Phase::Up => {
            if tab.selection.is_some_and(|sel| sel.is_empty()) {
                tab.selection = None;
            }
        }
    }
}

pub fn viewer(app: &App, dark: bool) -> El {
    let t = tok::theme(dark);
    let mut world = el().key("world").absolute(0.0, 0.0).origin(0.0, 0.0);
    let mut body = el()
        .key("viewport")
        .grow(1.0)
        .h_full()
        .clip_soft(0.0)
        .fill(canvas_bg(dark))
        .cursor(Cursor::Text)
        .on_layout_tx(|s: &mut App, r: [f32; 4], tx: &mut rune::Tx| {
            if (r[2] - s.viewport[0]).abs() > 0.5 || (r[3] - s.viewport[1]).abs() > 0.5 {
                if s.viewport[0] == 0.0 {
                    crate::launch::mark("app.viewport");
                    crate::app::mark(s, "viewport laid out");
                }
                s.viewport = [r[2], r[3]];
                s.relayout();
            } else {
                tx.live_only();
            }
        })
        .on_wheel(|s: &mut App, e: WheelEvent, tx: &mut rune::Tx| {
            if e.mods.cmd {
                s.pinch(-e.dy / 200.0, [e.x, e.y]);
                tx.wake_after(std::time::Duration::from_millis(60));
                tx.live_only();
                return true;
            }
            if !s.scroll_by(-e.dx, -e.dy) {
                tx.live_only();
            }
            true
        })
        .on_magnify(|s: &mut App, e: MagnifyEvent, tx: &mut rune::Tx| {
            s.pinch(e.delta, [e.x, e.y]);
            if e.phase == GesturePhase::Ended && !e.wheel {
                s.commit_pinch();
            } else {
                tx.wake_after(std::time::Duration::from_millis(60));
                tx.live_only();
            }
            true
        })
        .on_drag(|s: &mut App, d: &mut Drag, _tx: &mut rune::Tx| on_drag(s, d));
    let Some(tab) = app.tab() else {
        return body.child(
            col().w_full().h_full().center().gap(8.0)
                .child(text("Open a PDF").font(type_::TITLE).color(t.text))
                .child(text(format!("{}, or drop files here", crate::keys::shortcut("O"))).font(type_::BODY).color(t.text_secondary)),
        );
    };
    if let Some(err) = &tab.error {
        return body.child(
            col().w_full().h_full().center().gap(6.0)
                .child(text(format!("Can't open {}", tab.title)).font(type_::TITLE).color(t.text))
                .child(text(err.clone()).font(type_::BODY).color(t.text_secondary)),
        );
    }
    if tab.doc.is_none() {
        return body;
    }
    let l = &tab.layout;
    world = world.size(l.width, (l.height - tab.origin_y).max(1.0)).live_offset(&tab.offset).live_scale(&tab.scale);
    let vis = l.range(tab.scroll[1] - 1.0, tab.scroll[1] + app.viewport[1] / tab.pinch.min(1.0) + 1.0);
    for i in vis {
        world = world.child(page(app, tab, i, dark));
    }
    body = body.child(world);
    body
}
