//! A new document from pages of other documents: only the objects the chosen pages reach are
//! copied (references to pages left out become null, links to them are dropped), and the
//! outline, form fields, layers and attachments come along where they still apply.

use super::{dict_get, inherited, num, resolve};
use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};
use reader_core::{Error, ErrorKind, Result};
use std::collections::{HashMap, HashSet};

/// One output page: page `page` (0-based) of source `source`, rotated by `rotate` degrees more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pick {
    pub source: usize,
    pub page: usize,
    pub rotate: i32,
}

#[derive(Clone, Debug)]
pub enum OutlineMode {
    /// Keep each source's outline entries that point at kept pages (and their parents).
    Keep,
    /// One top-level entry per source, titled with these names, holding that source's outline.
    Files(Vec<String>),
    /// No outline.
    None,
}

#[derive(Clone, Debug)]
pub struct AssembleOptions {
    pub outline: OutlineMode,
    /// Carry form fields whose widgets are on kept pages.
    pub forms: bool,
    /// Carry the documents' attachment lists.
    pub attachments: bool,
    /// The source whose metadata (info dictionary, XMP) and viewer settings the result takes.
    pub metadata_from: usize,
}

impl Default for AssembleOptions {
    fn default() -> Self {
        Self { outline: OutlineMode::Keep, forms: true, attachments: true, metadata_from: 0 }
    }
}

/// What is known about one source.
struct Src<'a> {
    doc: &'a Document,
    ids: Vec<ObjectId>,
    all: HashSet<ObjectId>,
    /// Source page -> its first copy in the output.
    kept: HashMap<ObjectId, ObjectId>,
    /// Annotation -> the page listing it.
    annot_page: HashMap<ObjectId, ObjectId>,
    names: HashMap<Vec<u8>, Object>,
    map: HashMap<ObjectId, ObjectId>,
}

fn is_annotation(d: &Dictionary) -> bool {
    d.has(b"Subtype") && d.has(b"Rect") && !d.has(b"Kids") || d.get(b"Type").and_then(|t| t.as_name()).is_ok_and(|t| t == b"Annot")
}

/// Flatten a name tree into `out`.
fn name_tree(doc: &Document, node: &Object, depth: usize, seen: &mut HashSet<ObjectId>, out: &mut Vec<(Vec<u8>, Object)>) {
    if depth > 32 {
        return;
    }
    if let Object::Reference(id) = node
        && !seen.insert(*id)
    {
        return;
    }
    let Ok(d) = resolve(doc, node).as_dict() else { return };
    if let Some(Object::Array(names)) = dict_get(doc, d, b"Names") {
        for pair in names.chunks(2) {
            if let [k, v] = pair
                && let Object::String(k, _) = resolve(doc, k)
            {
                out.push((k.clone(), v.clone()));
            }
        }
    }
    if let Some(Object::Array(kids)) = dict_get(doc, d, b"Kids") {
        for k in kids {
            name_tree(doc, k, depth + 1, seen, out);
        }
    }
}

fn named_dests(doc: &Document) -> HashMap<Vec<u8>, Object> {
    let mut out = HashMap::new();
    let Ok(cat) = doc.catalog() else { return out };
    if let Some(Object::Dictionary(d)) = dict_get(doc, cat, b"Dests") {
        for (k, v) in d.iter() {
            out.insert(k.clone(), v.clone());
        }
    }
    if let Some(Object::Dictionary(names)) = dict_get(doc, cat, b"Names")
        && let Ok(tree) = names.get(b"Dests")
    {
        let mut v = Vec::new();
        name_tree(doc, tree, 0, &mut HashSet::new(), &mut v);
        out.extend(v);
    }
    out
}

impl<'a> Src<'a> {
    fn new(doc: &'a Document) -> Self {
        let ids = super::page_ids(doc);
        let mut annot_page = HashMap::new();
        for &p in &ids {
            if let Ok(d) = doc.get_dictionary(p)
                && let Some(Object::Array(a)) = dict_get(doc, d, b"Annots")
            {
                for r in a.iter().filter_map(|o| o.as_reference().ok()) {
                    annot_page.insert(r, p);
                }
            }
        }
        Src { doc, all: ids.iter().copied().collect(), ids, kept: HashMap::new(), annot_page, names: named_dests(doc), map: HashMap::new() }
    }

    /// A destination (explicit array, name or string, or a dict with /D) as an explicit array.
    fn explicit(&self, o: &Object, depth: usize) -> Option<Object> {
        if depth > 4 {
            return None;
        }
        match resolve(self.doc, o) {
            a @ Object::Array(_) => Some(a.clone()),
            Object::String(s, _) | Object::Name(s) => self.names.get(s).and_then(|d| self.explicit(d, depth + 1)),
            Object::Dictionary(d) => d.get(b"D").ok().and_then(|d| self.explicit(d, depth + 1)),
            _ => None,
        }
    }

    fn dest_page(&self, dest: &Object) -> Option<ObjectId> {
        match dest {
            Object::Array(a) => a.first().and_then(|o| o.as_reference().ok()),
            _ => None,
        }
    }

    /// The page a link or outline item goes to inside the document, if it goes to one.
    fn target_page(&self, d: &Dictionary) -> Option<Option<ObjectId>> {
        if let Ok(dest) = d.get(b"Dest") {
            return Some(self.explicit(dest, 0).and_then(|e| self.dest_page(&e)));
        }
        let a = dict_get(self.doc, d, b"A")?.as_dict().ok()?;
        if a.get(b"S").and_then(|s| s.as_name()).ok()? != b"GoTo" {
            return None;
        }
        Some(a.get(b"D").ok().and_then(|x| self.explicit(x, 0)).and_then(|e| self.dest_page(&e)))
    }

    fn dropped(&self, id: ObjectId) -> bool {
        if self.all.contains(&id) {
            return !self.kept.contains_key(&id);
        }
        if let Some(p) = self.annot_page.get(&id)
            && !self.kept.contains_key(p)
        {
            return true;
        }
        let Ok(d) = self.doc.get_dictionary(id) else { return false };
        if !is_annotation(d) {
            return false;
        }
        if let Ok(p) = d.get(b"P").and_then(|p| p.as_reference())
            && self.all.contains(&p)
            && !self.kept.contains_key(&p)
        {
            return true;
        }
        // A link into a page that isn't kept goes nowhere: drop it.
        d.get(b"Subtype").and_then(|s| s.as_name()).is_ok_and(|s| s == b"Link") && self.target_page(d).is_some_and(|t| t.is_none_or(|p| !self.kept.contains_key(&p)))
    }
}

struct Copier<'s, 'a> {
    src: &'s mut Src<'a>,
    out: &'s mut Document,
}

impl Copier<'_, '_> {
    fn reference(&mut self, id: ObjectId) -> Option<ObjectId> {
        if let Some(n) = self.src.kept.get(&id) {
            return Some(*n);
        }
        if let Some(n) = self.src.map.get(&id) {
            return Some(*n);
        }
        if self.src.dropped(id) {
            return None;
        }
        let obj = self.src.doc.get_object(id).ok()?;
        let new = self.out.new_object_id();
        self.src.map.insert(id, new);
        let copied = self.object(obj);
        self.out.objects.insert(new, copied);
        Some(new)
    }

    fn object(&mut self, o: &Object) -> Object {
        match o {
            Object::Reference(id) => self.reference(*id).map(Object::Reference).unwrap_or(Object::Null),
            Object::Array(a) => Object::Array(
                a.iter()
                    .filter_map(|x| {
                        let c = self.object(x);
                        // Drop references that went nowhere (left-out pages, their annotations).
                        (!(matches!(x, Object::Reference(_)) && matches!(c, Object::Null))).then_some(c)
                    })
                    .collect(),
            ),
            Object::Dictionary(d) => Object::Dictionary(self.dict(d)),
            Object::Stream(s) => {
                let mut n = s.clone();
                n.dict = self.dict(&s.dict);
                Object::Stream(n)
            }
            other => other.clone(),
        }
    }

    fn dict(&mut self, d: &Dictionary) -> Dictionary {
        let mut out = Dictionary::new();
        let goto = d.get(b"S").and_then(|s| s.as_name()).is_ok_and(|s| s == b"GoTo");
        for (k, v) in d.iter() {
            // Named destinations become explicit, so they survive without the names tree.
            let v = if (k == b"Dest" || (goto && k == b"D")) && matches!(resolve(self.src.doc, v), Object::String(..) | Object::Name(_)) {
                match self.src.explicit(v, 0) {
                    Some(e) => e,
                    None => continue,
                }
            } else {
                v.clone()
            };
            let c = self.object(&v);
            if matches!(v, Object::Reference(_)) && matches!(c, Object::Null) {
                continue;
            }
            out.set(k.clone(), c);
        }
        out
    }
}

/// An outline entry ready to write.
struct OItem {
    title: Object,
    target: Option<(Vec<u8>, Object)>,
    open: bool,
    extra: Vec<(Vec<u8>, Object)>,
    children: Vec<OItem>,
}

fn read_outline(c: &mut Copier, first: Option<ObjectId>, depth: usize, seen: &mut HashSet<ObjectId>, budget: &mut usize) -> Vec<OItem> {
    let mut out = Vec::new();
    let mut cur = first;
    while let Some(id) = cur {
        if depth > 64 || *budget == 0 || !seen.insert(id) {
            break;
        }
        *budget -= 1;
        let Ok(d) = c.src.doc.get_dictionary(id) else { break };
        let d = d.clone();
        let children = read_outline(c, d.get(b"First").and_then(|f| f.as_reference()).ok(), depth + 1, seen, budget);
        let mut points_elsewhere = false;
        let target = match c.src.target_page(&d) {
            Some(Some(p)) if c.src.kept.contains_key(&p) => {
                let dest = d.get(b"Dest").ok().or_else(|| dict_get(c.src.doc, &d, b"A").and_then(|a| a.as_dict().ok()).and_then(|a| a.get(b"D").ok())).and_then(|x| c.src.explicit(x, 0));
                dest.map(|e| (b"Dest".to_vec(), c.object(&e)))
            }
            Some(_) => {
                points_elsewhere = true;
                None
            }
            None => d.get(b"A").ok().map(|a| (b"A".to_vec(), c.object(a))),
        };
        let open = d.get(b"Count").ok().and_then(|n| num(n)).is_some_and(|n| n > 0.0);
        let extra = [b"C".as_slice(), b"F"].iter().filter_map(|k| d.get(k).ok().map(|v| (k.to_vec(), v.clone()))).collect();
        if target.is_none() && points_elsewhere {
            // An entry for a page left out: its kept children take its place, so pieces of a
            // split document don't each repeat it.
            out.extend(children);
        } else if target.is_some() || !children.is_empty() {
            out.push(OItem { title: d.get(b"Title").cloned().unwrap_or(Object::String(vec![], StringFormat::Literal)), target, open, extra, children });
        }
        cur = d.get(b"Next").and_then(|n| n.as_reference()).ok();
    }
    out
}

fn visible_count(items: &[OItem]) -> i64 {
    items.iter().map(|i| 1 + if i.open { visible_count(&i.children) } else { 0 }).sum()
}

fn write_outline(out: &mut Document, items: Vec<OItem>, parent: ObjectId) -> Option<(ObjectId, ObjectId)> {
    let ids: Vec<ObjectId> = items.iter().map(|_| out.new_object_id()).collect();
    for (i, item) in items.into_iter().enumerate() {
        let mut d = Dictionary::new();
        d.set("Title", item.title);
        d.set("Parent", Object::Reference(parent));
        if i > 0 {
            d.set("Prev", Object::Reference(ids[i - 1]));
        }
        if i + 1 < ids.len() {
            d.set("Next", Object::Reference(ids[i + 1]));
        }
        if let Some((k, v)) = item.target {
            d.set(k, v);
        }
        for (k, v) in item.extra {
            d.set(k, v);
        }
        let n = visible_count(&item.children);
        let open = item.open;
        if let Some((f, l)) = write_outline(out, item.children, ids[i]) {
            d.set("First", Object::Reference(f));
            d.set("Last", Object::Reference(l));
            d.set("Count", Object::Integer(if open { n } else { -n }));
        }
        out.objects.insert(ids[i], Object::Dictionary(d));
    }
    Some((*ids.first()?, *ids.last()?))
}

/// Does the field subtree rooted at `id` have a widget in `kept`?
fn field_has(doc: &Document, id: ObjectId, kept: &HashSet<ObjectId>, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    if kept.contains(&id) {
        return true;
    }
    let Ok(d) = doc.get_dictionary(id) else { return false };
    match dict_get(doc, d, b"Kids") {
        Some(Object::Array(kids)) => kids.iter().filter_map(|k| k.as_reference().ok()).any(|k| field_has(doc, k, kept, depth + 1)),
        _ => false,
    }
}

/// Build a document from `picks`. Returns it and warnings about what couldn't come along.
pub fn assemble(sources: &[&Document], picks: &[Pick], o: &AssembleOptions) -> Result<(Document, Vec<String>)> {
    if picks.is_empty() {
        return Err(Error::new(ErrorKind::InvalidArgument, "no pages selected"));
    }
    let version = sources.iter().map(|d| d.version.clone()).max().unwrap_or_else(|| "1.7".into());
    let mut out = Document::with_version(version);
    let mut srcs: Vec<Src> = sources.iter().map(|d| Src::new(d)).collect();
    let mut warnings = Vec::new();
    let pages_root = out.new_object_id();
    // Page ids first, so references between kept pages resolve wherever they appear.
    let mut slots = Vec::with_capacity(picks.len());
    for p in picks {
        let s = srcs.get_mut(p.source).ok_or_else(|| Error::new(ErrorKind::InvalidArgument, "bad source"))?;
        let pid = *s.ids.get(p.page).ok_or_else(|| Error::page(p.page, s.ids.len()))?;
        let first = !s.kept.contains_key(&pid);
        let new = out.new_object_id();
        if first {
            s.kept.insert(pid, new);
        }
        slots.push((pid, new, first));
    }
    let mut kids = Vec::new();
    let mut dup_widgets = false;
    for (p, &(pid, new, first)) in picks.iter().zip(&slots) {
        let s = &mut srcs[p.source];
        let doc = s.doc;
        let src_dict = doc.get_dictionary(pid).map_err(|e| Error::new(ErrorKind::InvalidPdf, format!("page {}: {e}", p.page + 1)))?.clone();
        let mut c = Copier { src: s, out: &mut out };
        let mut d = Dictionary::new();
        for (k, v) in src_dict.iter() {
            if matches!(k.as_slice(), b"Parent" | b"B" | b"StructParents" | b"Annots" | b"Rotate") {
                continue;
            }
            d.set(k.clone(), c.object(v));
        }
        for key in [b"Resources".as_slice(), b"MediaBox", b"CropBox"] {
            if !src_dict.has(key)
                && let Some(v) = inherited(doc, pid, key)
            {
                let v = v.clone();
                d.set(key, c.object(&v));
            }
        }
        let rot = inherited(doc, pid, b"Rotate").and_then(|r| num(resolve(doc, r))).unwrap_or(0.0) as i32 + p.rotate;
        if rot.rem_euclid(360) != 0 {
            d.set("Rotate", Object::Integer(rot.rem_euclid(360) as i64));
        }
        if let Some(Object::Array(annots)) = dict_get(doc, &src_dict, b"Annots").cloned() {
            let mut list = Vec::new();
            for a in &annots {
                if first {
                    let c2 = c.object(a);
                    if !matches!(c2, Object::Null) {
                        list.push(c2);
                    }
                    continue;
                }
                // A duplicate page gets its own copies of its annotations (an annotation
                // belongs to one page); widgets stay with the first copy.
                let Ok(ad) = resolve(doc, a).as_dict() else { continue };
                if ad.get(b"Subtype").and_then(|s| s.as_name()).is_ok_and(|s| s == b"Widget") {
                    dup_widgets = true;
                    continue;
                }
                let mut nd = c.dict(ad);
                nd.remove(b"Popup");
                nd.remove(b"Parent");
                nd.set("P", Object::Reference(new));
                list.push(Object::Reference(c.out.add_object(Object::Dictionary(nd))));
            }
            if !list.is_empty() {
                d.set("Annots", Object::Array(list));
            }
        }
        d.set("Type", Object::Name(b"Page".to_vec()));
        d.set("Parent", Object::Reference(pages_root));
        out.objects.insert(new, Object::Dictionary(d));
        kids.push(Object::Reference(new));
    }
    if dup_widgets {
        warnings.push("form fields on duplicated pages appear on the first copy only".into());
    }
    let mut pages = Dictionary::new();
    pages.set("Type", Object::Name(b"Pages".to_vec()));
    pages.set("Count", Object::Integer(kids.len() as i64));
    pages.set("Kids", Object::Array(kids));
    out.objects.insert(pages_root, Object::Dictionary(pages));

    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", Object::Reference(pages_root));

    // Outline.
    let mut top: Vec<OItem> = Vec::new();
    if !matches!(o.outline, OutlineMode::None) {
        for (i, s) in srcs.iter_mut().enumerate() {
            let first = s.doc.catalog().ok().and_then(|cat| dict_get(s.doc, cat, b"Outlines")).and_then(|ol| ol.as_dict().ok()).and_then(|ol| ol.get(b"First").and_then(|f| f.as_reference()).ok());
            let mut c = Copier { src: s, out: &mut out };
            let mut budget = 200_000;
            let items = read_outline(&mut c, first, 0, &mut HashSet::new(), &mut budget);
            match &o.outline {
                OutlineMode::Files(names) => {
                    let Some(first_page) = picks.iter().zip(&slots).find(|(p, _)| p.source == i).map(|(_, s)| s.1) else { continue };
                    let title = names.get(i).cloned().unwrap_or_else(|| format!("Document {}", i + 1));
                    let dest = Object::Array(vec![Object::Reference(first_page), Object::Name(b"Fit".to_vec())]);
                    top.push(OItem { title: Object::String(crate::util::encode_text(&title), StringFormat::Literal), target: Some((b"Dest".to_vec(), dest)), open: false, extra: vec![], children: items });
                }
                _ => top.extend(items),
            }
        }
    }
    if !top.is_empty() {
        let root = out.new_object_id();
        let n = visible_count(&top);
        let mut od = Dictionary::new();
        od.set("Type", Object::Name(b"Outlines".to_vec()));
        if let Some((f, l)) = write_outline(&mut out, top, root) {
            od.set("First", Object::Reference(f));
            od.set("Last", Object::Reference(l));
            od.set("Count", Object::Integer(n));
        }
        out.objects.insert(root, Object::Dictionary(od));
        catalog.set("Outlines", Object::Reference(root));
    }

    // Form fields with widgets on kept pages.
    if o.forms {
        let mut fields = Vec::new();
        let mut form = Dictionary::new();
        let mut names = HashSet::new();
        let mut xfa = false;
        for s in srcs.iter_mut() {
            let doc = s.doc;
            let Some(af) = doc.catalog().ok().and_then(|cat| dict_get(doc, cat, b"AcroForm")).and_then(|a| a.as_dict().ok()).cloned() else { continue };
            xfa |= af.has(b"XFA");
            let kept_widgets: HashSet<ObjectId> = s.annot_page.iter().filter(|(_, p)| s.kept.contains_key(p)).map(|(a, _)| *a).collect();
            let top_fields: Vec<ObjectId> = match dict_get(doc, &af, b"Fields") {
                Some(Object::Array(f)) => f.iter().filter_map(|x| x.as_reference().ok()).collect(),
                _ => vec![],
            };
            let mut c = Copier { src: s, out: &mut out };
            for k in [b"DR".as_slice(), b"DA", b"Q", b"NeedAppearances"] {
                if !form.has(k)
                    && let Ok(v) = af.get(k)
                {
                    let v = v.clone();
                    let cv = c.object(&v);
                    form.set(k, cv);
                }
            }
            for f in top_fields {
                if !field_has(doc, f, &kept_widgets, 0) {
                    continue;
                }
                let Some(nf) = c.reference(f) else { continue };
                // The same field name in two merged files would make them one field: rename.
                if let Ok(Object::Dictionary(d)) = c.out.get_object_mut(nf)
                    && let Ok(Object::String(t, _)) = d.get(b"T").cloned()
                {
                    let base = crate::util::decode_text(&t);
                    let mut name = base.clone();
                    let mut n = 2;
                    while !names.insert(name.clone()) {
                        name = format!("{base}_{n}");
                        n += 1;
                    }
                    if name != base {
                        d.set("T", Object::String(crate::util::encode_text(&name), StringFormat::Literal));
                    }
                }
                fields.push(Object::Reference(nf));
            }
        }
        if xfa {
            warnings.push("XFA form data is not carried over; the AcroForm fields are".into());
        }
        if !fields.is_empty() {
            form.set("Fields", Object::Array(fields));
            catalog.set("AcroForm", Object::Dictionary(form));
        }
    }

    // Layers.
    let mut ocgs = Vec::new();
    let mut off = Vec::new();
    let mut order = Vec::new();
    for s in srcs.iter_mut() {
        let doc = s.doc;
        let Some(ocp) = doc.catalog().ok().and_then(|cat| dict_get(doc, cat, b"OCProperties")).and_then(|a| a.as_dict().ok()).cloned() else { continue };
        let mut c = Copier { src: s, out: &mut out };
        if let Some(Object::Array(g)) = dict_get(doc, &ocp, b"OCGs").cloned() {
            for x in g {
                let cx = c.object(&x);
                if !matches!(cx, Object::Null) && !ocgs.contains(&cx) {
                    ocgs.push(cx);
                }
            }
        }
        if let Some(Object::Dictionary(d)) = dict_get(doc, &ocp, b"D").cloned() {
            if let Some(Object::Array(a)) = dict_get(doc, &d, b"OFF").cloned() {
                off.extend(a.iter().map(|x| c.object(x)).filter(|x| !matches!(x, Object::Null)));
            }
            if let Some(Object::Array(a)) = dict_get(doc, &d, b"Order").cloned() {
                order.extend(a.iter().map(|x| c.object(x)).filter(|x| !matches!(x, Object::Null)));
            }
        }
    }
    if !ocgs.is_empty() {
        let mut d = Dictionary::new();
        d.set("OFF", Object::Array(off));
        if !order.is_empty() {
            d.set("Order", Object::Array(order));
        }
        let mut ocp = Dictionary::new();
        ocp.set("OCGs", Object::Array(ocgs));
        ocp.set("D", Object::Dictionary(d));
        catalog.set("OCProperties", Object::Dictionary(ocp));
    }

    // Attachments.
    if o.attachments {
        let mut entries: Vec<(Vec<u8>, Object)> = Vec::new();
        for s in srcs.iter_mut() {
            let doc = s.doc;
            let Some(tree) = doc.catalog().ok().and_then(|cat| dict_get(doc, cat, b"Names")).and_then(|n| n.as_dict().ok()).and_then(|n| n.get(b"EmbeddedFiles").ok()).cloned() else { continue };
            let mut v = Vec::new();
            name_tree(doc, &tree, 0, &mut HashSet::new(), &mut v);
            let mut c = Copier { src: s, out: &mut out };
            for (k, val) in v {
                let cv = c.object(&val);
                if matches!(cv, Object::Null) {
                    continue;
                }
                let mut key = k.clone();
                let mut n = 2;
                while entries.iter().any(|(e, _)| *e == key) {
                    key = [k.as_slice(), format!(" ({n})").as_bytes()].concat();
                    n += 1;
                }
                entries.push((key, cv));
            }
        }
        if !entries.is_empty() {
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            let mut arr = Vec::new();
            for (k, v) in entries {
                arr.push(Object::String(k, StringFormat::Literal));
                arr.push(v);
            }
            let mut tree = Dictionary::new();
            tree.set("Names", Object::Array(arr));
            let mut names = Dictionary::new();
            names.set("EmbeddedFiles", Object::Dictionary(tree));
            catalog.set("Names", Object::Dictionary(names));
        }
    }

    // Metadata and viewer settings from one source.
    let m = o.metadata_from.min(srcs.len() - 1);
    let mdoc = srcs[m].doc;
    let tagged = srcs.iter().any(|s| s.doc.catalog().is_ok_and(|c| c.has(b"StructTreeRoot")));
    if tagged {
        warnings.push("the structure tree (tags for accessibility) is not carried over".into());
    }
    if let Ok(cat) = mdoc.catalog() {
        let cat = cat.clone();
        let mut c = Copier { src: &mut srcs[m], out: &mut out };
        for k in [b"ViewerPreferences".as_slice(), b"PageLayout", b"Lang", b"Metadata"] {
            if let Ok(v) = cat.get(k) {
                let v = v.clone();
                let cv = c.object(&v);
                if !matches!(cv, Object::Null) {
                    catalog.set(k, cv);
                }
            }
        }
        if let Ok(Object::Name(mode)) = cat.get(b"PageMode")
            && (mode.as_slice() != b"UseOutlines" || catalog.has(b"Outlines"))
        {
            catalog.set("PageMode", Object::Name(mode.clone()));
        }
    }
    if let Ok(info) = mdoc.trailer.get(b"Info") {
        let info = info.clone();
        let mut c = Copier { src: &mut srcs[m], out: &mut out };
        let ci = c.object(&info);
        let ci = match ci {
            Object::Dictionary(d) => Object::Reference(out.add_object(Object::Dictionary(d))),
            other => other,
        };
        if !matches!(ci, Object::Null) {
            out.trailer.set("Info", ci);
        }
    }
    let root = out.add_object(Object::Dictionary(catalog));
    out.trailer.set("Root", Object::Reference(root));
    Ok((out, warnings))
}
