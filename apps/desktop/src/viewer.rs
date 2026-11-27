//! The page view: pages laid out in a continuous scroll, drawn from previews and sharp tiles,
//! with selection and search highlights, and the scroll, pinch and selection gestures.

use crate::app::App;
use crate::tab::Tab;
use crate::tiles::{Shown, preview_scale};
use reader_core::{Granularity, Point, Rect, Selection, TileKey, TileKind};
use rune::{Color, Cursor, Drag, El, GesturePhase, MagnifyEvent, Phase, PointerPress, WheelEvent, el};
use rune_kit::Kit;
use std::sync::OnceLock;

/// The ground the pages sit on: a light grey under white paper in light, the frame's own dark
/// around it in dark (docs/design.md).
fn canvas(k: &Kit, dark: bool) -> Color {
    if dark { k.c.bg_base } else { k.c.layer_02 }
}

/// Highlights paint on the paper, which is white in both appearances, so they take the theme's
/// light colours whatever the mode: hits in amber, the current hit in ember, the selection in
/// the accent.
struct Ink {
    selection: Color,
    hit: Color,
    current: Color,
}

fn ink() -> &'static Ink {
    static INK: OnceLock<Ink> = OnceLock::new();
    INK.get_or_init(|| Ink {
        selection: crate::chrome::kit(false).c.bg_accent.alpha(0.28),
        hit: rune_theme_opencode::scale("amber", false, 9).alpha(0.40),
        current: rune_theme_opencode::ember(false, 9).alpha(0.45),
    })
}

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

fn page(app: &App, tab: &Tab, i: usize, k: &Kit) -> El {
    let l = &tab.layout;
    let r = l.page_rect(i);
    let z = l.zoom;
    let mut e = k.elevate(el().key(format!("page-{i}")).absolute(r.x0, r.y0 - tab.origin_y).size(r.width(), r.height()).fill(Color::WHITE), &k.elevation.raised);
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
        let color = if tab.search.current == Some((i, n)) { ink().current } else { ink().hit };
        for r in &h.rects {
            e = e.child(place(el(), scale_rect(r, z).inflate(1.0, 1.0)).fill(color).radius(2.0));
        }
    }
    if let Some(sel) = &tab.selection
        && let Some(tp) = doc.text_page(i).ok()
        && let Some(range) = sel.page_range(i, tp.chars.len())
    {
        for r in tp.range_rects(range) {
            e = e.child(place(el(), scale_rect(&r, z)).fill(ink().selection));
        }
    }
    crate::edit::markup::overlay(app, i, z, k, e)
}

fn scale_rect(r: &Rect, z: f32) -> Rect {
    Rect::new(r.x0 * z, r.y0 * z, r.x1 * z, r.y1 * z)
}

/// Where a view point lands: page and page-space point.
fn hit(tab: &Tab, x: f32, y: f32) -> (usize, Point) {
    tab.layout.to_page(Point::new(tab.scroll[0] + x, tab.scroll[1] + y))
}

fn on_drag(s: &mut App, d: &mut Drag) {
    if crate::edit::markup::on_drag(s, d) {
        return;
    }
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
    crate::edit::markup::after_select(s, d.phase);
}

/// The pages, with the find bar and the status pill floating over them.
pub fn viewer(app: &App, k: &Kit, dark: bool) -> El {
    let mut over = Vec::new();
    over.extend(crate::chrome::find_bar(app, k));
    if let Some(tab) = app.tab()
        && let Some(doc) = &tab.doc
    {
        // While a page in view has its text recognised.
        let vis = tab.layout.range(tab.scroll[1], tab.scroll[1] + app.viewport[1]);
        if vis.clone().any(|i| app.ocr.state(doc.id(), i) == Some(crate::ocr::State::Running)) {
            over.push(crate::chrome::pill("Recognizing text…", k));
        }
    }
    rune::col().key("canvas").grow(1.0).w_full().min_h(0.0).child(pages(app, k, dark)).children(over)
}

fn pages(app: &App, k: &Kit, dark: bool) -> El {
    let mut world = el().key("world").absolute(0.0, 0.0).origin(0.0, 0.0);
    let mut body = el()
        .key("viewport")
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .clip_soft(0.0)
        .fill(if app.tab().is_some_and(|t| t.doc.is_some()) { canvas(k, dark) } else { k.c.bg_base })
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
        .on_drag(|s: &mut App, d: &mut Drag, _tx: &mut rune::Tx| on_drag(s, d))
        .on_secondary_press(|s: &mut App, p: PointerPress, tx: &mut rune::Tx| crate::chrome::page_menu(s, p, tx));
    let Some(tab) = app.tab() else {
        return body.child(crate::chrome::empty(app, k));
    };
    if let Some(err) = &tab.error {
        return body.child(crate::chrome::failed(&tab.title, err, k));
    }
    if tab.doc.is_none() {
        return body;
    }
    body = body.cursor(crate::edit::markup::cursor(app).unwrap_or(Cursor::Text));
    let l = &tab.layout;
    world = world.size(l.width, (l.height - tab.origin_y).max(1.0)).live_offset(&tab.offset).live_scale(&tab.scale);
    let vis = l.range(tab.scroll[1] - 1.0, tab.scroll[1] + app.viewport[1] / tab.pinch.min(1.0) + 1.0);
    for i in vis {
        world = world.child(page(app, tab, i, k));
    }
    body = body.child(world);
    body
}