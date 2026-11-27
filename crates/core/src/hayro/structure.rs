//! A tagged PDF's structure tree, for its headings (\`H1\`-\`H6\`, \`H\`).

use super::strings::decode_text_string;
use crate::backend::StructHeading;
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::object::{Array, Dict, Name, Object, ObjRef, String as PdfString};
use std::collections::HashMap;

/// Elements visited at most (a huge tree is cut short rather than read for seconds).
const MAX_ELEMENTS: usize = 1_000_000;

struct Ctx<'a> {
    pages: HashMap<ObjRef, usize>,
    roles: Option<Dict<'a>>,
    out: Vec<StructHeading>,
    seen: usize,
}

pub(crate) fn headings(pdf: &Pdf) -> Vec<StructHeading> {
    let xref = pdf.xref();
    let Some(root) = xref.get::<Dict<'_>>(xref.root_id()) else { return Vec::new() };
    let Some(tree) = root.get::<Dict<'_>>(b"StructTreeRoot") else { return Vec::new() };
    let pages = pdf.pages().iter().enumerate().filter_map(|(i, p)| p.raw().obj_id().map(|id| (ObjRef::from(id), i))).collect();
    let mut ctx = Ctx { pages, roles: tree.get::<Dict<'_>>(b"RoleMap"), out: Vec::new(), seen: 0 };
    kids(&mut ctx, &tree, None, None, 0);
    ctx.out
}

/// The standard type an element's /S maps to (through the role map, a few steps at most).
fn standard(ctx: &Ctx<'_>, s: &[u8]) -> Vec<u8> {
    let mut s = s.to_vec();
    for _ in 0..8 {
        match ctx.roles.as_ref().and_then(|r| r.get::<Name<'_>>(s.as_slice())) {
            Some(n) if n.as_ref() != s.as_slice() => s = n.as_ref().to_vec(),
            _ => break,
        }
    }
    s
}

fn level(s: &[u8]) -> Option<u8> {
    match s {
        b"H" => Some(1),
        [b'H', d @ b'1'..=b'6'] => Some(d - b'0'),
        _ => None,
    }
}


/// Walk an element's /K. \`heading\` collects marked-content ids for the heading being read.
fn kids(ctx: &mut Ctx<'_>, elem: &Dict<'_>, page: Option<usize>, heading: Option<usize>, depth: usize) {
    if depth > 64 {
        return;
    }
    let page = elem.get_ref(b"Pg").and_then(|r| ctx.pages.get(&r).copied()).or(page);
    if let Some(a) = elem.get::<Array<'_>>(b"K") {
        for k in a.iter::<Object<'_>>() {
            kid(ctx, k, page, heading, depth);
        }
    } else if let Some(k) = elem.get::<Object<'_>>(b"K") {
        kid(ctx, k, page, heading, depth);
    }
}

fn kid(ctx: &mut Ctx<'_>, k: Object<'_>, page: Option<usize>, heading: Option<usize>, depth: usize) {
    ctx.seen += 1;
    if ctx.seen > MAX_ELEMENTS {
        return;
    }
    match k {
        Object::Number(n) => {
            if let Some(h) = heading {
                let h = &mut ctx.out[h];
                h.page = h.page.or(page);
                if h.page == page {
                    h.mcids.push(n.as_i64() as i32);
                }
            }
        }
        Object::Dict(d) => {
            if d.get::<Name<'_>>(b"Type").is_some_and(|t| t.as_ref() == b"MCR") {
                let pg = d.get_ref(b"Pg").and_then(|r| ctx.pages.get(&r).copied()).or(page);
                if let (Some(h), Some(id)) = (heading, d.get::<i32>(b"MCID")) {
                    let h = &mut ctx.out[h];
                    h.page = h.page.or(pg);
                    if h.page == pg {
                        h.mcids.push(id);
                    }
                }
                return;
            }
            if d.get::<Name<'_>>(b"Type").is_some_and(|t| t.as_ref() == b"OBJR") {
                return;
            }
            let s = d.get::<Name<'_>>(b"S").map(|n| standard(ctx, n.as_ref())).unwrap_or_default();
            let mut heading = heading;
            if heading.is_none()
                && let Some(l) = level(&s)
            {
                let text = [b"ActualText".as_slice(), b"Alt", b"T"]
                    .iter()
                    .find_map(|k| d.get::<PdfString<'_>>(*k))
                    .map(|t| decode_text_string(t.as_bytes()))
                    .filter(|t| !t.trim().is_empty());
                let pg = d.get_ref(b"Pg").and_then(|r| ctx.pages.get(&r).copied()).or(page);
                ctx.out.push(StructHeading { level: l, page: pg, mcids: Vec::new(), text });
                heading = Some(ctx.out.len() - 1);
            }
            kids(ctx, &d, page, heading, depth + 1);
        }
        Object::Array(a) => {
            for k in a.iter::<Object<'_>>() {
                kid(ctx, k, page, heading, depth + 1);
            }
        }
        _ => {}
    }
}
