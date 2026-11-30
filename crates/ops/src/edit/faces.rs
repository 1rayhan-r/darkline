//! The document's own fonts as one set, for the characters an edit needs that a run's font lacks.
//! A subset (`ABCDEF+LiberationSerif`) holds only the glyphs its own text used, but a face is
//! usually embedded as many subsets across a document (the Arm manual has 6,713 font objects, eight
//! of them LiberationSerif), which between them have far more: an edit sets what its run's font
//! lacks in a sibling subset of the same face (the same name, subtype and code width) before any
//! standard font.
//!
//! The index is built only as far as an edit needs it, from the font dictionaries in the pages'
//! resources and their forms' (never their content): the edited page's fonts first, then the document's in page order from where the
//! last search stopped, until every character asked for has a font or there are no more pages. A
//! face's fonts are opened (to see which characters they draw) only when that face is asked for.
//! It's kept per document (shared by its copies) and, with a cache folder set
//! ([`set_font_cache_dir`]), on disk across sessions, keyed by the file's bytes as the OCR cache is
//! (a changed file misses): an entry is only a hint, each font it names is opened and checked
//! before it's used, and one that doesn't match is dropped and the index rebuilt.

use super::text::{Face, face_key};
use crate::pdf::{EditDoc, Obj, Ref};
use hayro_font::FontCache;
use reader_core::store::Store;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

const FORMAT: &str = "reader-edit-fonts/1";

/// Entries unused for 30 days go; the folder stays under 20 MB (the Arm manual's, its 17,150
/// pages looked through, is 281 KB).
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
const MAX_BYTES: u64 = 20 << 20;

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// Keep documents' font indexes in `dir` across sessions (the app's private cache folder), or
/// nowhere (`None`, the default: in memory only).
pub fn set_font_cache_dir(dir: Option<PathBuf>) {
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = dir.map(|d| Store::new(d, FORMAT, MAX_BYTES, Some(MAX_AGE)));
}

/// What's known so far: how far through the pages the search got, and per face (its key: name,
/// subtype, code width) its font objects in the order found, with the characters each sets once
/// it's been opened.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Found {
    next: usize,
    faces: BTreeMap<String, Vec<Member>>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Member {
    num: u32,
    gn: u16,
    chars: Option<String>,
}

/// A document's index (see the module's notes).
#[derive(Default)]
pub struct Index {
    loaded: bool,
    key: Option<String>,
    found: Found,
    seen: HashSet<(u32, u16)>,
    /// Forms whose resources have been looked through.
    forms: HashSet<(u32, u16)>,
    /// Fonts whose characters came from disk and haven't been checked against the font yet.
    hints: HashSet<(u32, u16)>,
    dirty: bool,
}

impl Index {
    /// The entry on disk for this document, once (only a document read from one file has one).
    fn load(&mut self, d: &EditDoc) {
        if std::mem::replace(&mut self.loaded, true) || d.source_count() != 1 {
            return;
        }
        let Some(store) = STORE.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let key = store.key(&[&reader_core::store::file_key((*d.source(0).bytes).as_ref())]);
        if let Some(found) = store.get(&key).and_then(|s| serde_json::from_str::<Found>(&s).ok()).filter(|f| f.next <= d.page_count()) {
            for m in found.faces.values().flatten() {
                self.seen.insert((m.num, m.gn));
                if m.chars.is_some() {
                    self.hints.insert((m.num, m.gn));
                }
            }
            self.found = found;
        }
        self.key = Some(key);
    }

    fn save(&mut self) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let (Some(key), Some(store)) = (&self.key, STORE.lock().unwrap_or_else(|e| e.into_inner()).clone()) else { return };
        if let Ok(json) = serde_json::to_string(&self.found) {
            store.put(key, &json);
        }
    }

    /// Start over (what was on disk didn't match the document).
    fn reset(&mut self) {
        (self.found, self.seen, self.forms, self.hints, self.dirty) = (Found::default(), HashSet::new(), HashSet::new(), HashSet::new(), true);
    }

    /// Note page `page`'s fonts under their faces, and those of the forms it draws (a figure's
    /// fonts are often only there): their dictionaries only.
    fn discover(&mut self, d: &EditDoc, page: usize) {
        let Ok(pid) = d.page(page) else { return };
        let Some(res) = d.inherited(pid, b"Resources").map(|o| d.resolve(&o)).and_then(|o| o.as_dict().cloned()) else { return };
        let mut todo = vec![res];
        while let Some(res) = todo.pop() {
            for (_, v) in d.dget(&res, b"Font").and_then(|f| f.as_dict().cloned()).unwrap_or_default().iter() {
                let Some(r) = v.as_ref().filter(|r| r.src == 0) else { continue };
                if !self.seen.insert((r.num, r.gn)) {
                    continue;
                }
                let Some(dict) = d.get_dict(r) else { continue };
                self.found.faces.entry(face_key(&dict)).or_default().push(Member { num: r.num, gn: r.gn, chars: None });
                self.dirty = true;
            }
            for (_, v) in d.dget(&res, b"XObject").and_then(|f| f.as_dict().cloned()).unwrap_or_default().iter() {
                let Some(r) = v.as_ref().filter(|r| r.src == 0) else { continue };
                if !self.forms.insert((r.num, r.gn)) {
                    continue;
                }
                let Some(x) = d.get_dict(r).filter(|x| x.name(b"Subtype") == Some(b"Form")) else { continue };
                todo.extend(d.dget(&x, b"Resources").and_then(|o| o.as_dict().cloned()));
            }
        }
    }
}

/// The characters font `r` sets, sorted.
fn chars_of<'a>(d: &'a EditDoc, cache: &FontCache<'a>, r: Ref) -> String {
    let mut c: Vec<char> = Face::load(d, cache, &Obj::Ref(r)).inverse().keys().copied().collect();
    c.sort_unstable();
    c.into_iter().collect()
}

/// For each of `need` it can, a font of the document of face `face` (not `own`, the run's own)
/// that sets it, looking no further than it must (see the module's notes).
pub(crate) fn siblings(d: &EditDoc, page: usize, face: &str, own: Option<Ref>, need: &[char]) -> HashMap<char, Ref> {
    let mut out = HashMap::new();
    if need.is_empty() {
        return out;
    }
    let shared = d.faces.clone();
    let mut idx = shared.lock().unwrap_or_else(|e| e.into_inner());
    idx.load(d);
    idx.discover(d, page);
    let cache = FontCache::new();
    let pages = d.page_count();
    let mut left: Vec<char> = need.to_vec();
    let mut i = 0;
    'search: loop {
        while !left.is_empty() {
            let Some(m) = idx.found.faces.get(face).and_then(|v| v.get(i)).cloned() else { break };
            let r = Ref { src: 0, num: m.num, gn: m.gn };
            if Some(r) == own {
                i += 1;
                continue;
            }
            let chars = match m.chars {
                Some(c) if !idx.hints.contains(&(m.num, m.gn)) => c,
                // From disk: checked against the font, if it would be used.
                Some(c) if !left.iter().any(|ch| c.contains(*ch)) => c,
                Some(c) => {
                    let fresh = chars_of(d, &cache, r);
                    if fresh != c {
                        idx.reset();
                        idx.discover(d, page);
                        (i, out) = (0, HashMap::new());
                        left = need.to_vec();
                        continue 'search;
                    }
                    idx.hints.remove(&(m.num, m.gn));
                    fresh
                }
                None => {
                    let c = chars_of(d, &cache, r);
                    if let Some(x) = idx.found.faces.get_mut(face).and_then(|v| v.get_mut(i)) {
                        x.chars = Some(c.clone());
                    }
                    idx.dirty = true;
                    c
                }
            };
            left.retain(|ch| {
                let has = chars.contains(*ch);
                if has {
                    out.insert(*ch, r);
                }
                !has
            });
            i += 1;
        }
        if left.is_empty() || idx.found.next >= pages {
            break;
        }
        // On through the pages until the face has another font, or there are no more.
        let before = idx.found.faces.get(face).map_or(0, Vec::len);
        while idx.found.next < pages && idx.found.faces.get(face).map_or(0, Vec::len) == before {
            let p = idx.found.next;
            idx.discover(d, p);
            idx.found.next += 1;
            idx.dirty = true;
        }
    }
    idx.save();
    out
}
