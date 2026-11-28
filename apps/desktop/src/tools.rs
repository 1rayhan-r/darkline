//! The tools row: the most-used commands as icon buttons in a second row under the toolbar,
//! shown and hidden by the toolbar's Tools button (⌥⌘T, View ▸ Tools). Each tool is a menu entry
//! with a tool id (`menu.rs`), so the row runs and greys out what the menus do and adds no
//! logic. It shows the ids in `App::tool_ids`, `DEFAULT` until someone picks their own: a later
//! Customize… only edits and saves that list. One extra row at a time: while markup mode is on,
//! its row takes this one's place.

use reader_i18n::t;
use crate::app::App;
use crate::menu::{self, Entry};
use rune::{Drag, El, Icon, Key, KeyEvent, Live, Phase, PopupItem, PopupMenu, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit};
use rune_theme_opencode::icons as ic;

/// Between two groups in a list of tool ids.
pub const SEP: &str = "|";

/// The row by default: pages, then what's written on them, then the file.
pub const DEFAULT: &[&str] = &["rotate-left", "rotate-right", "crop", SEP, "insert", "extract", SEP, "sign", "stamp", "number", SEP, "reduce", "encrypt", "print"];

/// The theme has the clockwise turn only; this is its mirror.
pub static ROTATE_LEFT: Icon = Icon { name: "rotate-counterclockwise", view: 16.0, body: r#"<g transform="matrix(-1 0 0 1 16 0)"><path d="M14.1992 8C14.1992 9.18669 13.8473 10.3467 13.188 11.3334C12.5288 12.3201 11.5917 13.0892 10.4953 13.5433C9.39897 13.9974 8.19257 14.1162 7.02868 13.8847C5.86479 13.6532 4.7957 13.0818 3.95658 12.2426C3.11747 11.4035 2.54602 10.3344 2.31451 9.17054C2.083 8.00666 2.20182 6.80026 2.65594 5.7039C3.11007 4.60754 3.87911 3.67047 4.8658 3.01118C5.85249 2.35189 7.01253 2 8.19922 2C9.87922 2 11.4859 2.66667 12.6926 3.82667L14.1992 5.33333M10.866 5.33333L14.1992 5.33333L14.1993 2" stroke="currentColor" stroke-linecap="square" stroke-linejoin="round"/></g>"# };

/// The theme has no printer; this one is drawn in its 16 pt stroke style.
pub static PRINTER: Icon = Icon { name: "printer", view: 16.0, body: r#"<path d="M4.5 6V2.5H11.5V6M4.5 11.5H2.5V6H13.5V11.5H11.5M4.5 9.5H11.5V13.5H4.5V9.5Z" fill="none" stroke="currentColor" stroke-linecap="square" stroke-linejoin="round"/>"# };

/// A button, the gap after it, a group's divider (its 1 pt and 6 pt each side) and the row's
/// padding, for working out what fits without reading the layout back.
const BUTTON: f32 = 28.0;
const GAP: f32 = 2.0;
const DIVIDER: f32 = 13.0;
const PAD: f32 = 6.0;

/// The row is showing: asked for, a tab open, and markup mode (the other row) off.
pub fn shown(s: &App) -> bool {
    s.tools && !s.edit.mk.on && !s.edit.cr.on && !crate::scan::shown(s) && s.tab().is_some()
}

/// The Tools button and ⌥⌘T. From markup mode it goes straight to the tools.
pub fn toggle(s: &mut App) {
    if s.edit.mk.on || s.edit.cr.on {
        if s.edit.mk.on {
            crate::edit::markup::toggle(s);
        }
        crate::edit::crop::close(s);
        s.tools = true;
    } else {
        s.tools = !s.tools;
    }
    s.mark_dirty();
}

/// The toolbar's Tools button, before Find.
pub fn button(s: &App, k: &Kit) -> El {
    IconButton::new(&ic::GRID_PLUS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(t::tools())
        .shortcut(crate::shortcuts::label("tools"))
        .expanded(shown(s))
        .on_press(toggle)
        .build(k)
        .key("tools")
        .preserve_focus_on_press(true)
}

/// The row's entries in order, `None` for a divider: the user's list or the default, ids no
/// entry has skipped, and no divider at either end or twice.
fn items(s: &App) -> Vec<Option<&'static Entry>> {
    let mut out: Vec<Option<&'static Entry>> = Vec::new();
    let mut ids: Vec<&str> = DEFAULT.to_vec();
    if let Some(own) = &s.tool_ids {
        ids = own.iter().map(String::as_str).collect();
    }
    for id in ids {
        if id == SEP {
            if out.last().is_some_and(Option::is_some) {
                out.push(None);
            }
        } else if let Some(e) = menu::tool(id) {
            out.push(Some(e));
        }
    }
    if out.last().is_some_and(Option::is_none) {
        out.pop();
    }
    out
}

fn tool_button(s: &App, k: &Kit, e: &'static Entry) -> El {
    let Some((id, icon)) = e.tool else { return el() };
    let mut b = IconButton::new(icon).variant(IconButtonVariant::GhostMuted).control_size(ControlSize::Large).help(e.name()).disabled(!e.is_enabled(s));
    let keys = crate::shortcuts::label(e.id());
    if !keys.is_empty() {
        b = b.shortcut(keys);
    }
    b.on_press_tx(move |s: &mut App, tx: &mut Tx| e.run(s, tx)).build(k).key(format!("tool-{id}")).preserve_focus_on_press(true)
}

/// ⋯ at the row's end for the tools a narrow window has no room for.
fn more(s: &App, k: &Kit, rest: Vec<&'static Entry>) -> El {
    let menu = rest.iter().fold(PopupMenu::new(), |m, e| match e.tool {
        Some((id, _)) => m.item(PopupItem::new(id, e.title()).enabled(e.is_enabled(s))),
        None => m,
    });
    IconButton::new(&ic::OUTLINE_DOTS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(t::more_tools())
        .on_press_tx(move |_: &mut App, tx: &mut Tx| {
            tx.popup_menu(menu.clone(), "tools-more", |s: &mut App, picked, tx: &mut Tx| {
                if let Some(e) = picked.and_then(menu::tool) {
                    e.run(s, tx);
                }
            })
        })
        .build(k)
        .key("tools-more")
        .preserve_focus_on_press(true)
}

/// The row under the toolbar while it's shown. What doesn't fit the frame's width goes into ⋯.
/// While it's being customised, its tools are dragged instead (`edit_row`).
pub fn row_el(s: &App, k: &Kit) -> Option<El> {
    if !shown(s) {
        return None;
    }
    if s.custom.open {
        return Some(frame_row(edit_row(s, k), s, k));
    }
    let items = items(s);
    let width = |i: &Option<&Entry>| if i.is_some() { BUTTON + GAP } else { DIVIDER + GAP };
    // Before the first layout the width isn't known: everything, until it is.
    let room = if s.canvas[0] > 0.0 { s.canvas[0] - 2.0 * PAD } else { f32::INFINITY };
    let mut fit = items.len();
    if items.iter().map(width).sum::<f32>() > room {
        let room = room - (BUTTON + GAP);
        let mut used = 0.0;
        fit = items.iter().take_while(|i| {
            used += width(i);
            used <= room
        }).count();
        while fit > 0 && items[fit - 1].is_none() {
            fit -= 1;
        }
    }
    let divider = || el().w(1.0).h(16.0).mx(6.0).fill(k.c.border_muted);
    let mut tools = row().key("tools-buttons").gap(GAP).center_y().min_w(0.0);
    for i in &items[..fit] {
        tools = tools.child(match i {
            Some(e) => tool_button(s, k, e),
            None => divider(),
        });
    }
    let rest: Vec<&'static Entry> = items[fit..].iter().flatten().copied().collect();
    if !rest.is_empty() {
        tools = tools.child(more(s, k, rest));
    }
    Some(frame_row(tools, s, k))
}

/// The row's band: the tools, the customise button at its end, the hairline under it.
fn frame_row(tools: El, s: &App, k: &Kit) -> El {
    col()
        .key("tools-row")
        .w_full()
        .h(crate::chrome::ROW_H)
        .child(row().w_full().grow(1.0).px(PAD).gap(8.0).center_y().child(row().grow(1.0).min_w(0.0).clip_soft(0.0).child(tools)).child(edit_button(s, k)))
        .child(el().w_full().h(1.0).fill(k.c.border_muted))
}


// ---- Customising the row ----

/// The row being customised: the grid of tools open, and a tool being dragged between them.
#[derive(Default)]
pub struct Custom {
    pub open: bool,
    drag: Option<Dragging>,
    /// The row's tiles and the grid, as last laid out, in window points: `[x, y, w, h]`.
    row_at: [f32; 4],
    grid_at: [f32; 4],
    tiles_at: [f32; 4],
}

/// A tool picked up: from the row (its index there) or the grid.
struct Dragging {
    id: &'static str,
    from: Option<usize>,
    /// The overlay's place at the press (the tool's square, in window points), the pointer's
    /// there, and the travel since.
    origin: [f32; 2],
    pointer: [f32; 2],
    travel: Live<[f32; 2]>,
    started: bool,
    zone: Zone,
}

/// Where a dragged tool would go if let go now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    /// Into the row, before the tool at this index (of the row without it).
    Row(usize),
    /// Just off the row: it shows as a ghost in its slot and goes back there.
    Ghost,
    /// Over the grid: back to it.
    Grid,
    /// Far enough off the row to be removed.
    Trash,
    /// From the grid, nowhere it can go.
    Away,
}

/// How far off the row a tool is dragged before it turns into the trash.
const THRESHOLD: f32 = 44.0;
/// Pointer travel before a press becomes a drag.
const SLOP: f32 = 4.0;
/// The grid's tiles: the tool's button over its name.
const TILE_W: f32 = 84.0;
// Room for a name on three lines under its button: translations run longer than a tile is wide.
const TILE_H: f32 = 82.0;
const TILE_GAP: f32 = 4.0;

/// The customise button at the row's end, and View ▸ Customize Toolbar….
fn edit_button(s: &App, k: &Kit) -> El {
    IconButton::new(&ic::SLIDERS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(t::customize_toolbar_help())
        .expanded(s.custom.open)
        .on_press(|s: &mut App| if s.custom.open { close(s) } else { customize(s) })
        .build(k)
        .key("tools-edit")
        .preserve_focus_on_press(true)
}

/// Opens the grid (and the row with it).
pub fn customize(s: &mut App) {
    if s.edit.mk.on {
        crate::edit::markup::toggle(s);
    }
    s.tools = true;
    s.custom.open = true;
    s.mark_dirty();
}

/// Closes the grid (Done, Esc, the customise button).
pub fn close(s: &mut App) {
    s.custom.open = false;
    s.custom.drag = None;
}

/// Every tool in the `entries` table, in its order: what the grid offers.
fn all_tools() -> impl Iterator<Item = &'static Entry> {
    menu::entries().iter().filter(|e| e.tool.is_some())
}

/// The row's ids as it shows them: tools and `SEP`s.
fn list(s: &App) -> Vec<&'static str> {
    items(s).into_iter().map(|i| i.and_then(|e| e.tool).map_or(SEP, |(id, _)| id)).collect()
}

fn width(id: &str) -> f32 {
    if id == SEP { DIVIDER } else { BUTTON }
}

/// Lays out `ids` from 0, a gap of `gap` points before index `at` (where a dragged tool would
/// land): each one's x.
fn xs(ids: &[&str], gap: Option<(usize, f32)>) -> (Vec<f32>, f32) {
    let mut x = 0.0;
    let mut out = Vec::with_capacity(ids.len());
    for (i, id) in ids.iter().enumerate() {
        if let Some((at, w)) = gap
            && at == i
        {
            x += w + GAP;
        }
        out.push(x);
        x += width(id) + GAP;
    }
    if let Some((at, w)) = gap
        && at >= ids.len()
    {
        x += w + GAP;
    }
    (out, x)
}

/// The row without the tool being dragged from it.
fn base(s: &App, d: &Dragging) -> Vec<&'static str> {
    let mut ids = list(s);
    if let Some(i) = d.from
        && i < ids.len()
    {
        ids.remove(i);
    }
    ids
}

/// The ids for the session: the default's unless changed.
fn save(s: &mut App, ids: Vec<&'static str>) {
    let ids: Vec<String> = ids.into_iter().map(String::from).collect();
    s.tool_ids = if ids.iter().map(String::as_str).eq(DEFAULT.iter().copied()) { None } else { Some(ids) };
    s.mark_dirty();
}

fn inside(r: [f32; 4], p: [f32; 2], pad: [f32; 2]) -> bool {
    p[0] >= r[0] - pad[0] && p[0] <= r[0] + r[2] + pad[0] && p[1] >= r[1] - pad[1] && p[1] <= r[1] + r[3] + pad[1]
}

/// Where the tool would go with the pointer at `p` (window points).
fn zone(s: &App, d: &Dragging, p: [f32; 2]) -> Zone {
    let r = s.custom.row_at;
    let mut ids = list(s);
    if let Some(i) = d.from {
        ids.remove(i.min(ids.len().saturating_sub(1)));
    }
    let (x, end) = xs(&ids, None);
    let band = [r[0], r[1], end.max(r[2]), r[3]];
    if inside(band, p, [24.0, 10.0]) {
        let at = p[0] - r[0];
        let slot = x.iter().zip(&ids).filter(|(x, id)| **x + width(id) / 2.0 < at).count();
        return Zone::Row(slot);
    }
    // Just off the row it stays the row's (a ghost); past the threshold, over the grid it goes
    // back there, anywhere else to the trash.
    let off = |v: f32, lo: f32, hi: f32| if v < lo { lo - v } else if v > hi { v - hi } else { 0.0 };
    let far = off(p[1], band[1], band[1] + band[3]).max(off(p[0], band[0], band[0] + band[2]));
    match (d.from, far > THRESHOLD, inside(s.custom.grid_at, p, [0.0, 0.0])) {
        (Some(_), false, _) => Zone::Ghost,
        (_, _, true) => Zone::Grid,
        (Some(_), true, false) => Zone::Trash,
        (None, _, false) => Zone::Away,
    }
}

/// A press and drag on a tool, in the row (`from`) or the grid. Moves only move the live
/// travel unless the target changes, so a drag draws no new view on most frames.
/// `elem` is the pressed element's place and `origin` its square's, in window points.
fn on_drag(s: &mut App, d: &mut Drag, tx: &mut Tx, id: &'static str, from: Option<usize>, elem: [f32; 2], origin: [f32; 2]) {
    match d.phase {
        Phase::Down => {
            let pointer = [elem[0] + d.start_x, elem[1] + d.start_y];
            s.custom.drag = Some(Dragging { id, from, origin, pointer, travel: Live::new([0.0, 0.0]), started: false, zone: Zone::Ghost });
            tx.live_only();
        }
        Phase::Move => {
            let Some(drag) = &s.custom.drag else { return };
            if !drag.started && d.dx.hypot(d.dy) < SLOP {
                tx.live_only();
                return;
            }
            drag.travel.set([d.dx, d.dy]);
            let p = [drag.pointer[0] + d.dx, drag.pointer[1] + d.dy];
            let z = zone(s, drag, p);
            let Some(drag) = &mut s.custom.drag else { return };
            if drag.started && z == drag.zone {
                tx.live_only();
                return;
            }
            drag.started = true;
            drag.zone = z;
        }
        Phase::Up => {
            let Some(drag) = s.custom.drag.take() else { return };
            if !drag.started || d.cancelled() {
                return;
            }
            let mut ids = list(s);
            if let Some(i) = drag.from {
                ids.remove(i.min(ids.len().saturating_sub(1)));
            }
            match (drag.zone, drag.from) {
                (Zone::Row(at), _) => {
                    ids.insert(at.min(ids.len()), drag.id);
                    save(s, ids);
                }
                (Zone::Grid | Zone::Trash, Some(_)) => save(s, ids),
                _ => {}
            }
        }
    }
}

/// Keys on a tool in the row being customised: ⌫ or Delete gives it back to the grid, ⌥← and
/// ⌥→ move it along the row.
fn tile_key(s: &mut App, e: &KeyEvent, i: usize) -> bool {
    let mut ids = list(s);
    if i >= ids.len() {
        return false;
    }
    match e.key {
        Key::Backspace | Key::Delete => {
            ids.remove(i);
        }
        Key::Left if e.mods.alt && i > 0 => ids.swap(i, i - 1),
        Key::Right if e.mods.alt && i + 1 < ids.len() => ids.swap(i, i + 1),
        _ => return false,
    }
    save(s, ids);
    true
}

/// A tool's square, as the row and the dragged overlay draw it.
fn square(k: &Kit, id: &'static str, icon: &'static Icon) -> El {
    let c = &k.c;
    if id == SEP {
        return el().size(DIVIDER, BUTTON).center().child(el().w(1.0).h(16.0).fill(c.border_strong));
    }
    el().size(BUTTON, BUTTON).radius(k.radius.md).center().child(rune::icon(icon, 16.0).color(c.icon_base))
}

fn icon_of(id: &str) -> &'static Icon {
    menu::tool(id).and_then(|e| e.tool).map_or(&ic::OUTLINE_DOTS, |(_, i)| i)
}

/// The row being customised: every tool at its place, the gap a dragged one would land in (or
/// its ghost, in its slot), neighbours springing aside as the gap moves. The tool being dragged
/// keeps its element (it holds the pointer) as the ghost, or unseen; only its square takes a new
/// key, so it mounts again as the drag ends and flies from the pointer to where it lands.
fn edit_row(s: &App, k: &Kit) -> El {
    let drag = s.custom.drag.as_ref().filter(|d| d.started);
    let ids = match drag {
        Some(d) => base(s, d),
        None => list(s),
    };
    let gap = drag.and_then(|d| match (d.zone, d.from) {
        (Zone::Row(at), _) => Some((at, width(d.id))),
        (Zone::Ghost, Some(i)) => Some((i, width(d.id))),
        _ => None,
    });
    let (x, end) = xs(&ids, gap);
    let mut tiles = el().key("tools-buttons").size(end.max(BUTTON), BUTTON).animated_changes().on_layout_tx(|s: &mut App, r: [f32; 4], tx: &mut Tx| {
        s.custom.row_at = r;
        tx.live_only();
    });
    let tile = |id: &'static str, key: String, at: f32, from: usize, square_key: &'static str, shown: f32| {
        let mut sq = square(k, id, icon_of(id)).key(square_key);
        if square_key == "square" && id != SEP {
            sq = sq.matched(format!("tool-{id}"));
        }
        // Its focus ring inside it: the row clips to the tools' height.
        let mut t = el().key(key).focusable(true).focus_ring(2.0, -2.0, k.c.border_focus).focus_ring_radius(k.radius.md).on_key(move |s: &mut App, e: &KeyEvent, _: &mut Tx| tile_key(s, e, from)).absolute(at, 0.0).size(width(id), BUTTON).opacity(shown).cursor(rune::Cursor::Grab).child(sq).on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
            // Where it was when pressed: its place in the row as it was then.
            let (xs_now, _) = xs(&list(s), None);
            let at = [s.custom.row_at[0] + xs_now.get(from).copied().unwrap_or(0.0), s.custom.row_at[1]];
            on_drag(s, d, tx, id, Some(from), at, at)
        });
        if id != SEP {
            t = t.role("button").label(menu::tool(id).map_or(id, |e| e.name()).to_string());
        }
        t
    };
    // Indices in the full row, for the drag each tile starts.
    let from = drag.and_then(|d| d.from);
    let mut seps = 0;
    for (i, id) in ids.iter().copied().enumerate() {
        let full = match from {
            Some(f) if i >= f => i + 1,
            _ => i,
        };
        let key = if id == SEP {
            seps += 1;
            format!("sep-{seps}")
        } else {
            format!("tile-{id}")
        };
        tiles = tiles.child(tile(id, key, x[i], full, "square", 1.0));
    }
    if let Some(d) = drag
        && let Some(f) = d.from
    {
        let ghost = d.zone == Zone::Ghost;
        let at = gap.map_or(0.0, |(g, _)| xs(&ids, None).0.get(g).copied().unwrap_or(end - width(d.id) - GAP));
        let key = if d.id == SEP { "sep-drag".to_string() } else { format!("tile-{}", d.id) };
        tiles = tiles.child(tile(d.id, key, at, f, "ghost", if ghost { 0.3 } else { 0.0 }));
    }
    tiles
}

/// The grid under the row while customising: every tool not in the row (and a divider, always),
/// to drag onto the row; the row's own come back here when dragged off it.
pub fn grid_el(s: &App, k: &Kit) -> Option<El> {
    if !s.custom.open || !shown(s) {
        return None;
    }
    let c = &k.c;
    let in_row = list(s);
    let pool: Vec<(&'static str, &'static str, &'static Icon)> =
        all_tools().filter_map(|e| e.tool.map(|(id, icon)| (id, e.name(), icon))).filter(|(id, _, _)| !in_row.contains(id)).chain([(SEP, t::divider(), &ic::OUTLINE_DOTS)]).collect();
    let dragging = s.custom.drag.as_ref().filter(|d| d.started);
    let width = (s.canvas[0] - 2.0 * crate::chrome::INSET - 24.0).max(TILE_W);
    let cols = ((width + TILE_GAP) / (TILE_W + TILE_GAP)).floor().max(1.0) as usize;
    let rows = pool.len().div_ceil(cols);
    let mut grid = el()
        .key("tools-grid-tiles")
        .size(cols as f32 * (TILE_W + TILE_GAP) - TILE_GAP, rows as f32 * (TILE_H + TILE_GAP) - TILE_GAP)
        .animated_changes()
        .on_layout_tx(|s: &mut App, r: [f32; 4], tx: &mut Tx| {
            s.custom.tiles_at = r;
            tx.live_only();
        });
    for (n, (id, name, icon)) in pool.into_iter().enumerate() {
        let (x, y) = ((n % cols) as f32 * (TILE_W + TILE_GAP), (n / cols) as f32 * (TILE_H + TILE_GAP));
        let lifted = dragging.is_some_and(|d| d.from.is_none() && d.id == id && id != SEP);
        // Keyed apart while lifted, so it mounts again as it's let go and the tool flies home.
        let mut sq = square(k, id, icon).fill(c.layer_02).key(if lifted { "lifted" } else { "square" });
        if !lifted && id != SEP {
            sq = sq.matched(format!("tool-{id}-grid"));
        }
        let tile = col()
            .key(format!("grid-{id}"))
            .absolute(x, y)
            .size(TILE_W, TILE_H)
            .pt(6.0)
            .gap(4.0)
            .items_center()
            .radius(k.radius.md)
            .opacity(if lifted { 0.3 } else { 1.0 })
            .role("button")
            .label(t::tools_add(name))
            .help(t::tools_add_help(name))
            .cursor(rune::Cursor::Grab)
            .focusable(true)
            .focus_ring(2.0, 1.0, c.border_focus)
            .focus_ring_radius(k.radius.md)
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut App| {
                let mut ids = list(s);
                ids.push(id);
                save(s, ids);
            })
            .on_drag(move |s: &mut App, d: &mut Drag, tx: &mut Tx| {
                let tile = [s.custom.tiles_at[0] + x, s.custom.tiles_at[1] + y];
                on_drag(s, d, tx, id, None, tile, [tile[0] + (TILE_W - BUTTON) / 2.0, tile[1] + 6.0])
            })
            .child(sq)
            .child(text(name.to_string()).font(k.ty.small).color(c.text_muted).max_lines(3).align(rune::Align::Center).max_w(TILE_W - 8.0));
        grid = grid.child(tile);
    }
    let over = dragging.is_some_and(|d| d.zone == Zone::Grid);
    let head = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(text(t::tools_customize_note()).font(k.ty.ui).color(c.text_muted).grow(1.0).truncate())
        .child(Button::new(t::reset_to_default()).variant(ButtonVariant::Ghost).disabled(s.tool_ids.is_none()).on_press(|s: &mut App| {
            s.tool_ids = None;
            s.mark_dirty();
        }).build(k).key("tools-reset").preserve_focus_on_press(true))
        .child(Button::new(t::done()).on_press(close).build(k).key("tools-done").preserve_focus_on_press(true));
    let panel = col()
        .key("tools-grid")
        .pin(Some(crate::chrome::INSET), Some(crate::chrome::INSET), Some(crate::chrome::INSET), None)
        .padding(12.0)
        .gap(12.0)
        .radius(10.0)
        .fill(c.bg_base)
        .border(if over { 2.0 } else { 1.0 }, if over { c.border_focus } else { c.border_base })
        .hit()
        .animated_changes()
        .on_layout_tx(|s: &mut App, r: [f32; 4], tx: &mut Tx| {
            s.custom.grid_at = r;
            tx.live_only();
        })
        .child(head)
        .child(grid);
    Some(k.elevate(panel, &k.elevation.floating))
}

/// The dragged tool, over everything, following the pointer through its live travel: its
/// square, or the trash once it's far enough off the row to be removed.
pub fn drag_el(s: &App, k: &Kit) -> Option<El> {
    let d = s.custom.drag.as_ref().filter(|d| d.started)?;
    let c = &k.c;
    let trash = d.zone == Zone::Trash;
    let sq = if trash {
        el().size(BUTTON, BUTTON).radius(k.radius.md).center().fill(c.danger.bg).border(1.0, c.danger.border).child(rune::icon(&ic::TRASH, 16.0).color(c.danger.fg))
    } else {
        square(k, d.id, icon_of(d.id)).fill(c.bg_base).border(1.0, c.border_base)
    };
    // Its flight id: the row's tile where it lands (or goes back), else the grid's.
    let id = match (d.zone, d.from) {
        (Zone::Row(_), _) | (Zone::Ghost, Some(_)) => format!("tool-{}", d.id),
        _ => format!("tool-{}-grid", d.id),
    };
    let e = sq.key("tool-drag").absolute(d.origin[0], d.origin[1]).live_offset(&d.travel).matched(id).cursor(rune::Cursor::Grabbing);
    Some(k.elevate(e, &k.elevation.floating))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real view, a tab open and the grid out.
    fn runtime() -> rune::Runtime<App> {
        let mut state = crate::app::init();
        state.open_path("no-such.pdf".into());
        let mut rt = rune::Runtime::new(state, crate::view, crate::WINDOW, rune::Env::new(true, 2.0));
        rt.update(|s, _| customize(s));
        for f in 0..3 {
            rt.frame(f as f64 / 60.0);
        }
        rt
    }

    fn drag(rt: &mut rune::Runtime<App>, key: &str, to: (f32, f32)) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        rt.pointer_down(x, y);
        rt.frame(0.1);
        for i in 1..=8 {
            let f = i as f32 / 8.0;
            rt.pointer_move(x + (to.0 - x) * f, y + (to.1 - y) * f);
            rt.frame(0.1 + i as f64 / 120.0);
        }
        rt.pointer_up(to.0, to.1);
        rt.frame(0.3);
        rt.frame(0.5);
    }

    fn row(rt: &rune::Runtime<App>) -> Vec<&'static str> {
        list(&rt.state).into_iter().filter(|id| *id != SEP).collect()
    }

    #[test]
    fn tools_drag_off_the_row_onto_it_and_back() {
        let mut rt = runtime();
        assert_eq!(row(&rt).first(), Some(&"rotate-left"));
        // A little way off: a ghost, and back where it was.
        let (x, y) = rt.find("tile-rotate-left").unwrap();
        drag(&mut rt, "tile-rotate-left", (x, y + 30.0));
        assert_eq!(row(&rt).first(), Some(&"rotate-left"), "a short drag snaps back");
        assert!(rt.state.tool_ids.is_none(), "nothing changed, nothing saved");
        // Far off: removed, and the grid offers it.
        drag(&mut rt, "tile-rotate-left", (x + 500.0, y + 400.0));
        assert!(!row(&rt).contains(&"rotate-left"), "dragged to the trash");
        assert!(rt.find("grid-rotate-left").is_some(), "back in the grid");
        // From the grid onto the row's start.
        let (rx, ry) = rt.find("tile-rotate-right").unwrap();
        drag(&mut rt, "grid-rotate-left", (rx - 10.0, ry));
        assert_eq!(row(&rt).first(), Some(&"rotate-left"), "back at the start");
        assert!(rt.state.tool_ids.is_none(), "the default again: nothing kept");
        // Esc closes the grid (the app's key handler, which a bare runtime doesn't install).
        rt.update(|s, tx| {
            crate::keys::on_key(s, &rune::KeyEvent::from(rune::Key::Escape), tx);
        });
        rt.frame(0.6);
        assert!(!rt.state.custom.open);
    }

    #[test]
    fn tools_move_and_go_back_from_the_keyboard() {
        let mut rt = runtime();
        let key = |k: Key, alt: bool| {
            let mut e = KeyEvent::from(k);
            e.mods.alt = alt;
            e
        };
        rt.update(|s, _| {
            assert!(tile_key(s, &key(Key::Right, true), 0));
        });
        assert_eq!(&row(&rt)[..2], ["rotate-right", "rotate-left"], "⌥→ moves it right");
        rt.update(|s, _| {
            assert!(!tile_key(s, &key(Key::Right, false), 1), "a bare arrow moves focus, not the tool");
            assert!(tile_key(s, &key(Key::Left, true), 1));
            assert!(tile_key(s, &key(Key::Backspace, false), 0));
        });
        assert_eq!(row(&rt).first(), Some(&"rotate-right"), "⌫ gives it back to the grid");
        rt.frame(0.6);
        assert!(rt.find("grid-rotate-left").is_some());
    }

    #[test]
    fn the_grid_offers_every_tool_not_in_the_row() {
        let rt = runtime();
        let in_row = list(&rt.state);
        for e in all_tools() {
            let (id, _) = e.tool.unwrap();
            let shown = rt.find(&format!("grid-{id}")).is_some();
            assert_eq!(shown, !in_row.contains(&id), "{id}: in the row {}, in the grid {shown}", in_row.contains(&id));
        }
    }
}
