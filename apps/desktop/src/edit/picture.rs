//! Adding images: a PNG or JPEG dropped on a page lands where it's dropped; Edit ▸ Add Image…
//! puts one in the middle of the page in view. Either way it's placed at the size its file
//! records (at most half the page), drawn into the page's content as an image (see
//! `reader_ops::edit::picture`), and picked, with markup's Select tool, so it can be dragged
//! into place, resized by its corners with its shape kept, or removed with ⌫. Each step is one
//! edit, undone like the others; saving is an incremental update.

use super::markup::Tool;
use super::sign::{corner_at, dragged, frame};
use crate::app::App;
use reader_ops::edit::Op;
use reader_ops::edit::picture::{self as engine, ImageData, Placed};
use rune::{El, FileDialogOptions, PointerEvent, Tx, el};
use rune_kit::Kit;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

const KINDS: [&str; 3] = ["png", "jpg", "jpeg"];

#[derive(Clone)]
struct Grab {
    page: usize,
    id: String,
    from: [f64; 2],
    start: [f64; 4],
    rect: [f64; 4],
    corner: Option<usize>,
}

/// Each page's added images, for the document shown (keyed by its id: an edit shows a new one).
type Images = RefCell<HashMap<(u64, usize), Rc<Vec<Placed>>>>;

#[derive(Default)]
pub struct State {
    /// The picked image: its page and id.
    pub picked: Option<(usize, String)>,
    grab: Option<Grab>,
    /// Where files being dragged over a page are: the page and the point (page space).
    drop_at: Option<(usize, [f64; 2])>,
    /// The page images are being dragged over, ringed in the accent.
    drop_over: Option<usize>,
    cache: Images,
}

fn placed(s: &App, page: usize) -> Rc<Vec<Placed>> {
    let Some(tab) = s.tab() else { return Rc::default() };
    let (Some(doc), Some(ed)) = (tab.doc.as_ref(), tab.edit.editor.as_ref()) else { return Rc::default() };
    let key = (doc.id(), page);
    let mut cache = s.edit.pi.cache.borrow_mut();
    if let Some(p) = cache.get(&key) {
        return p.clone();
    }
    cache.retain(|k, _| k.0 == key.0);
    let p = Rc::new(engine::placed(&ed.doc, page).unwrap_or_default());
    cache.insert(key, p.clone());
    p
}

/// Put the image in file `path` on page `page`, centred on `at` (page space), and pick it.
fn insert(s: &mut App, page: usize, at: [f64; 2], path: &Path) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            s.edit.error = Some(format!("Can't read {name}: {e}"));
            return;
        }
    };
    let natural = match engine::natural_size(&name, &bytes) {
        Ok(n) => n,
        Err(e) => {
            s.edit.error = Some(format!("Can't add {name}: {e}"));
            return;
        }
    };
    let Some(size) = s.tab().and_then(|t| t.layout.sizes.get(page).copied()) else { return };
    let (pw, ph) = (size.w as f64, size.h as f64);
    let k = (pw * 0.5 / natural[0]).min(ph * 0.5 / natural[1]).min(1.0);
    let (w, h) = (natural[0] * k, natural[1] * k);
    let x = (at[0] - w / 2.0).clamp(0.0, (pw - w).max(0.0));
    let y = (at[1] - h / 2.0).clamp(0.0, (ph - h).max(0.0));
    let id = reader_ops::edit::annots::stamp().0;
    let image = ImageData { name: name.clone(), bytes: Arc::new(bytes) };
    if super::apply(s, Op::AddImage { page, rect: [x, y, x + w, y + h], image, id: id.clone() }).is_some() {
        if s.trace {
            eprintln!("trace: image {name} added to page {} at {:?}", page + 1, [x, y, x + w, y + h].map(|v| v.round()));
        }
        // Picked in markup mode, to be dragged into place.
        if !s.edit.mk.on {
            super::markup::toggle(s);
        }
        s.edit.mk.tool = Tool::Select;
        s.edit.mk.picked = None;
        s.edit.pi.picked = Some((page, id));
    }
}

/// Edit ▸ Add Image…: the middle of the page in view.
pub fn add_dialog(s: &mut App, tx: &mut Tx) {
    if !s.tab().is_some_and(|t| t.doc.is_some()) {
        return;
    }
    let options = FileDialogOptions { title: "Add Image".into(), ..Default::default() }.filter("Images", &KINDS);
    tx.open_files(options, |s: &mut App, result, _tx| {
        let Ok(Some(paths)) = result else { return };
        let viewport = s.viewport;
        let Some(tab) = s.tab_mut() else { return };
        let page = tab.current_page(viewport);
        let Some(size) = tab.layout.sizes.get(page).copied() else { return };
        // The middle of what shows of the page, else of the page.
        let l = &tab.layout;
        let top = (tab.scroll[1] - l.tops[page]) / l.zoom;
        let mid_y = (top + viewport[1] / l.zoom / 2.0).clamp(0.0, size.h);
        for (n, p) in paths.iter().enumerate() {
            insert(s, page, [size.w as f64 / 2.0 + 18.0 * n as f64, mid_y as f64 + 18.0 * n as f64], p);
        }
    });
}

/// Page `i` takes dropped images (at zoom `z`); in markup mode, the picked one's frame.
pub fn page(s: &App, i: usize, z: f32, k: &Kit, mut e: El) -> El {
    e = e
        .accepts_extensions(&KINDS)
        .on_drop_hover(move |s: &mut App, over: bool, tx: &mut Tx| {
            tx.instant();
            if over {
                s.edit.pi.drop_over = Some(i);
            } else if s.edit.pi.drop_over == Some(i) {
                s.edit.pi.drop_over = None;
            }
        })
        .on_drop_move(move |s: &mut App, p: PointerEvent, _tx: &mut Tx| s.edit.pi.drop_at = Some((i, [(p.x / z) as f64, (p.y / z) as f64])))
        .on_drop_files(move |s: &mut App, files: &[PathBuf], _tx: &mut Tx| {
            s.edit.pi.drop_over = None;
            let at = s.edit.pi.drop_at.take().filter(|d| d.0 == i).map(|d| d.1);
            let Some(size) = s.tab().and_then(|t| t.layout.sizes.get(i).copied()) else { return };
            let at = at.unwrap_or([size.w as f64 / 2.0, size.h as f64 / 2.0]);
            for (n, f) in files.iter().enumerate() {
                insert(s, i, [at[0] + 18.0 * n as f64, at[1] + 18.0 * n as f64], f);
            }
        });
    // Pinned over the page, since the tiles paint over the page's own border.
    if s.edit.pi.drop_over == Some(i) {
        e = e.child(el().key("image-drop-ring").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).border(2.0, k.c.border_focus));
    }
    if !s.edit.mk.on {
        return e;
    }
    let rect = match &s.edit.pi.grab {
        Some(g) if g.page == i => Some(g.rect),
        Some(_) => None,
        None => s.edit.pi.picked.as_ref().filter(|p| p.0 == i).and_then(|(_, id)| placed(s, i).iter().find(|p| &p.id == id).map(|p| p.rect)),
    };
    match rect {
        Some(r) => frame(e, r, z, k),
        None => e,
    }
}

/// With markup's Select tool: an added image grabbed to move or (by a corner of the picked one)
/// resize. False leaves the press to markup.
pub fn on_drag(s: &mut App, page: usize, pt: [f64; 2], d: &rune::Drag) -> bool {
    use rune::Phase;
    match d.phase {
        Phase::Down => {
            if s.edit.mk.tool != Tool::Select {
                return false;
            }
            let z = s.tab().map_or(1.0, |t| t.layout.zoom);
            let list = placed(s, page);
            let picked = s.edit.pi.picked.as_ref().filter(|p| p.0 == page).and_then(|(_, id)| list.iter().find(|p| &p.id == id));
            let corner = picked.and_then(|p| corner_at(&p.rect, pt, z).map(|c| (p.clone(), Some(c))));
            let body = || list.iter().rev().find(|p| pt[0] >= p.rect[0] && pt[0] <= p.rect[2] && pt[1] >= p.rect[1] && pt[1] <= p.rect[3]).map(|p| (p.clone(), None));
            let Some((p, corner)) = corner.or_else(body) else {
                s.edit.pi.picked = None;
                return false;
            };
            s.edit.mk.picked = None;
            s.edit.pi.picked = Some((page, p.id.clone()));
            s.edit.pi.grab = Some(Grab { page, id: p.id, from: pt, start: p.rect, rect: p.rect, corner });
            true
        }
        Phase::Move => {
            let Some(size) = s.edit.pi.grab.as_ref().and_then(|g| s.tab().and_then(|t| t.layout.sizes.get(g.page).copied())) else { return false };
            let Some(g) = s.edit.pi.grab.as_mut() else { return false };
            g.rect = dragged(g.start, g.corner, g.from, pt, [size.w as f64, size.h as f64]);
            true
        }
        Phase::Up => {
            let Some(g) = s.edit.pi.grab.take() else { return false };
            if g.rect.iter().zip(g.start).any(|(a, b)| (a - b).abs() > 0.25) {
                if s.trace {
                    eprintln!("trace: image moved on page {} to {:?}", g.page + 1, g.rect.map(|v| v.round()));
                }
                super::apply(s, Op::MoveImage { page: g.page, id: g.id, rect: g.rect });
            }
            true
        }
    }
}

/// ⌫ on the picked image.
pub fn delete(s: &mut App) -> bool {
    let Some((page, id)) = s.edit.pi.picked.take() else { return false };
    super::apply(s, Op::RemoveImage { page, id });
    true
}

/// Markup mode closing, or Esc: nothing picked.
pub fn reset(s: &mut App) -> bool {
    s.edit.pi.grab = None;
    s.edit.pi.picked.take().is_some()
}
