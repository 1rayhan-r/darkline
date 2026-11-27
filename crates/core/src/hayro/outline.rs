//! Outline (bookmarks), links within the document, and destinations.

use super::strings::decode_text_string;
use crate::outline::{LinkTarget, OutlineItem, PageLink};
use hayro_interpret::util::TransformExt;
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjRef, String as PdfString};
use std::collections::{HashMap, HashSet};

const MAX_ITEMS: usize = 20_000;

struct Ctx<'a> {
    pdf: &'a Pdf,
    root: Dict<'a>,
    pages: HashMap<ObjRef, usize>,
    seen: HashSet<ObjRef>,
    count: usize,
}

fn context(pdf: &Pdf) -> Option<Ctx<'_>> {
    let xref = pdf.xref();
    let root = xref.get::<Dict<'_>>(xref.root_id())?;
    let pages = pdf
        .pages()
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.raw().obj_id().map(|id| (ObjRef::from(id), i)))
        .collect();
    Some(Ctx { pdf, root, pages, seen: HashSet::new(), count: 0 })
}

pub(crate) fn read(pdf: &Pdf) -> Vec<OutlineItem> {
    let Some(mut ctx) = context(pdf) else { return Vec::new() };
    let Some(outlines) = ctx.root.get::<Dict<'_>>(b"Outlines") else { return Vec::new() };
    children(&mut ctx, &outlines, 0)
}

/// Page `page`'s links to places in the document and to URIs.
pub(crate) fn links(pdf: &Pdf, page: usize) -> Vec<PageLink> {
    let Some(p) = pdf.pages().get(page) else { return Vec::new() };
    let Some(annots) = p.raw().get::<Array<'_>>(b"Annots") else { return Vec::new() };
    let Some(ctx) = context(pdf) else { return Vec::new() };
    let tr = p.initial_transform(true).to_kurbo();
    let mut out = Vec::new();
    for a in annots.iter::<Dict<'_>>().take(MAX_ITEMS) {
        if a.get::<Name<'_>>(b"Subtype").is_none_or(|s| s.as_str() != "Link") {
            continue;
        }
        let uri = a.get::<Dict<'_>>(b"A").filter(|act| act.get::<Name<'_>>(b"S").is_some_and(|s| s.as_str() == "URI")).and_then(|act| act.get::<PdfString<'_>>(b"URI")).map(|u| String::from_utf8_lossy(u.as_bytes()).into_owned());
        let target = match (uri, destination(&ctx, &a)) {
            (Some(u), _) => LinkTarget::Uri(u),
            (None, Some((Some(page), top))) => LinkTarget::Page { page, top },
            _ => continue,
        };
        let Some(r) = a.get::<Array<'_>>(b"Rect").map(|r| r.iter::<f64>().collect::<Vec<_>>()).filter(|r| r.len() == 4) else { continue };
        let pts = [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])].map(|(x, y)| tr * kurbo::Point::new(x, y));
        let (xs, ys) = (pts.map(|p| p.x as f32), pts.map(|p| p.y as f32));
        let rect = [xs.iter().copied().fold(f32::MAX, f32::min), ys.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max), ys.iter().copied().fold(f32::MIN, f32::max)];
        out.push(PageLink { rect, target });
    }
    out
}

fn children(ctx: &mut Ctx<'_>, parent: &Dict<'_>, depth: usize) -> Vec<OutlineItem> {
    let mut out = Vec::new();
    if depth > 64 {
        return out;
    }
    let mut next = parent.get::<Dict<'_>>(b"First");
    while let Some(item) = next {
        if let Some(id) = item.obj_id()
            && !ctx.seen.insert(id.into()) {
                break;
            }
        ctx.count += 1;
        if ctx.count > MAX_ITEMS {
            break;
        }
        let title = item.get::<PdfString<'_>>(b"Title").map(|s| decode_text_string(s.as_bytes())).unwrap_or_default();
        let (page, top) = destination(ctx, &item).unwrap_or((None, None));
        let kids = children(ctx, &item, depth + 1);
        let open = item.get::<i64>(b"Count").is_some_and(|n| n > 0);
        out.push(OutlineItem { title, page, top, open, children: kids });
        next = item.get::<Dict<'_>>(b"Next");
    }
    out
}

fn destination(ctx: &Ctx<'_>, item: &Dict<'_>) -> Option<(Option<usize>, Option<f32>)> {
    if let Some(d) = item.get::<Object<'_>>(b"Dest") {
        return resolve(ctx, d, 0);
    }
    let action = item.get::<Dict<'_>>(b"A")?;
    let kind = action.get::<Name<'_>>(b"S")?;
    if kind.as_str() != "GoTo" {
        return None;
    }
    resolve(ctx, action.get::<Object<'_>>(b"D")?, 0)
}

fn resolve(ctx: &Ctx<'_>, dest: Object<'_>, depth: u8) -> Option<(Option<usize>, Option<f32>)> {
    if depth > 4 {
        return None;
    }
    match dest {
        Object::Array(a) => Some(explicit(ctx, &a)),
        Object::Dict(d) => resolve(ctx, d.get::<Object<'_>>(b"D")?, depth + 1),
        Object::Name(n) => resolve(ctx, named(ctx, n.as_ref())?, depth + 1),
        Object::String(s) => resolve(ctx, named(ctx, s.as_bytes())?, depth + 1),
        _ => None,
    }
}

fn explicit(ctx: &Ctx<'_>, a: &Array<'_>) -> (Option<usize>, Option<f32>) {
    let mut it = a.raw_iter();
    let page = match it.next() {
        Some(MaybeRef::Ref(r)) => ctx.pages.get(&r).copied(),
        Some(MaybeRef::NotRef(Object::Number(n))) => Some(n.as_f64().max(0.0) as usize),
        _ => None,
    };
    let page = page.filter(|p| *p < ctx.pages.len().max(1));
    let mut flex = a.flex_iter();
    let _ = flex.next::<Object<'_>>();
    let kind = flex.next::<Name<'_>>();
    // The view's top-left corner in user space (a null left counts as 0).
    let corner = match kind.as_ref().map(|n| n.as_str()) {
        Some("XYZ") => {
            let left = flex.next::<f32>();
            flex.next::<f32>().map(|t| (left, t))
        }
        Some("FitH") | Some("FitBH") => flex.next::<f32>().map(|t| (None, t)),
        Some("FitR") => {
            let left = flex.next::<f32>();
            let _b = flex.next::<f32>();
            let _r = flex.next::<f32>();
            flex.next::<f32>().map(|t| (left, t))
        }
        _ => None,
    };
    // PDF user space (y up) to page space (y down, rotated, cropped): on a page turned a
    // quarter, the top comes from the corner's x.
    let top = match (page, corner) {
        (Some(p), Some((l, t))) => ctx.pdf.pages().get(p).map(|page| {
            let tr = page.initial_transform(true).to_kurbo();
            let pt = tr * kurbo::Point::new(l.unwrap_or(0.0) as f64, t as f64);
            pt.y.max(0.0) as f32
        }),
        _ => None,
    };
    (page, top)
}

fn named<'a>(ctx: &Ctx<'a>, name: &[u8]) -> Option<Object<'a>> {
    if let Some(names) = ctx.root.get::<Dict<'_>>(b"Names")
        && let Some(tree) = names.get::<Dict<'_>>(b"Dests")
        && let Some(found) = name_tree(&tree, name, 0)
    {
        return Some(found);
    }
    ctx.root.get::<Dict<'_>>(b"Dests")?.get::<Object<'_>>(name)
}

fn name_tree<'a>(node: &Dict<'a>, key: &[u8], depth: u8) -> Option<Object<'a>> {
    if depth > 32 {
        return None;
    }
    if let Some(names) = node.get::<Array<'_>>(b"Names") {
        let mut it = names.flex_iter();
        loop {
            let k = it.next::<PdfString<'_>>()?;
            let v = it.next::<Object<'_>>()?;
            if k.as_bytes() == key {
                return Some(v);
            }
        }
    }
    let kids = node.get::<Array<'_>>(b"Kids")?;
    for kid in kids.iter::<Dict<'_>>() {
        if let Some(limits) = kid.get::<Array<'_>>(b"Limits") {
            let mut l = limits.flex_iter();
            if let (Some(lo), Some(hi)) = (l.next::<PdfString<'_>>(), l.next::<PdfString<'_>>())
                && (key < lo.as_bytes() || key > hi.as_bytes())
            {
                continue;
            }
        }
        if let Some(found) = name_tree(&kid, key, depth + 1) {
            return Some(found);
        }
    }
    None
}