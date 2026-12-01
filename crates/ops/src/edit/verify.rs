//! An edit of page text is checked before it's kept, and undone otherwise (`text::edit`): what
//! it wrote reads back as typed, in glyphs its fonts draw (`text` checks that), and beyond the
//! text it changed nothing: the page's marked content (the structure tree's hold on it) and its
//! nesting are as they were, and the page renders the same outside the edited area.

use super::content::Operation;
use crate::pdf::{EditDoc, Obj};
use reader_core::{CancelToken, Document, Point, RenderRequest, Result};

/// What a page's operators hold that an edit of its text must leave as it was: the marked-content
/// ids they open, in order, and how far `q`/`Q` and `BT`/`ET` are left open at the end.
#[derive(Debug, PartialEq)]
pub(crate) struct Structure {
    mcids: Vec<i64>,
    q: i64,
    bt: i64,
}

pub(crate) fn structure(ops: &[Operation]) -> Structure {
    let mut s = Structure { mcids: Vec::new(), q: 0, bt: 0 };
    for o in ops {
        match o.operator.as_str() {
            "q" => s.q += 1,
            "Q" => s.q -= 1,
            "BT" => s.bt += 1,
            "ET" => s.bt -= 1,
            "BDC" => {
                if let Some(Obj::Dict(p)) = o.operands.get(1)
                    && let Some(id) = p.get(b"MCID").and_then(|x| x.as_f64())
                {
                    s.mcids.push(id as i64);
                }
            }
            _ => {}
        }
    }
    s
}

/// How many pixels of page `page` differ between two states of a document outside `area` (page
/// space from the displayed top-left: x0, y0, x1, y1), drawn at 72 dpi as the reader draws it.
/// None when the page doesn't render before the edit (nothing to compare with).
pub(crate) fn changed_outside(before: &EditDoc, after: &EditDoc, page: usize, area: [f64; 4]) -> Result<Option<usize>> {
    let base = Document::from_engine(after.source(0).pdf.clone())?;
    let draw = |d: &EditDoc| -> Result<reader_core::Bitmap> {
        let doc = if d.history().is_empty() { base.clone() } else { base.with_overlay(d.overlay()?)? };
        doc.render(&RenderRequest::page(page, 1.0), &CancelToken::new())
    };
    let Ok(a) = draw(before) else { return Ok(None) };
    let b = draw(after)?;
    if (a.width, a.height) != (b.width, b.height) {
        return Ok(Some((a.width * a.height) as usize));
    }
    let (w, h) = (a.width as usize, a.height as usize);
    let inside = within(&a, area);
    let mut n = 0;
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            if a.data[i..i + 4] != b.data[i..i + 4] && !inside(x, y) {
                n += 1;
            }
        }
    }
    Ok(Some(n))
}

/// Whether a bitmap's pixel (x, y) is in `area` (page space): every corner mapped (a page turned
/// maps x to y).
fn within(a: &reader_core::Bitmap, area: [f64; 4]) -> impl Fn(usize, usize) -> bool + use<> {
    let t = a.page_to_pixel;
    let corners = [(area[0], area[1]), (area[2], area[1]), (area[0], area[3]), (area[2], area[3])].map(|(x, y)| t.apply(Point::new(x as f32, y as f32)));
    let (x0, x1) = corners.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
    let (y0, y1) = corners.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
    move |x: usize, y: usize| (x as f32 + 1.0) > x0 && (x as f32) < x1 && (y as f32 + 1.0) > y0 && (y as f32) < y1
}

/// Whether `area` of page `page` (page space, as [`changed_outside`] takes it) is blank, one colour
/// throughout and on the page, drawn at 72 dpi.
pub(crate) fn blank(d: &EditDoc, page: usize, area: [f64; 4]) -> Result<bool> {
    let base = Document::from_engine(d.source(0).pdf.clone())?;
    let doc = if d.history().is_empty() { base } else { base.with_overlay(d.overlay()?)? };
    let a = doc.render(&RenderRequest::page(page, 1.0), &CancelToken::new())?;
    let inside = within(&a, area);
    let (w, h) = (a.width as usize, a.height as usize);
    let t = a.page_to_pixel;
    let far = t.apply(Point::new(area[2] as f32, area[3] as f32));
    if far.x > w as f32 || far.y > h as f32 {
        return Ok(false);
    }
    let mut first: Option<&[u8]> = None;
    for y in 0..h {
        for x in 0..w {
            if inside(x, y) {
                let i = (y * w + x) * 4;
                let px = &a.data[i..i + 4];
                if *first.get_or_insert(px) != px {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}
