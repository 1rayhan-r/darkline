//! The document's own fonts as one set, for the characters an edit needs that a run's font lacks.
//! A subset (`ABCDEF+LiberationSans`) holds only the glyphs its own text used, but a face is
//! usually embedded as many subsets across a document (the Arm manual has 6,713 font objects, 345
//! of them LiberationSans), which between them have far more: an edit sets what its run's font
//! lacks in a sibling subset of the same face (the same name, subtype and code width) before any
//! standard font.
//!
//! The index comes from the font dictionaries in the pages' resources and their forms' (never
//! their content). An edit's own look ([`Search::Full`]) goes only as far as it must: the edited
//! page's fonts, then the pages in order from where the last look stopped, until every character
//! has a font or there are no more pages, opening a face's fonts only when that face is asked for.
//! The app builds it ahead instead, on a worker, when Edit text starts ([`prepare`]: every page's
//! fonts, and those of the faces on the page opened), and what it shows while typing looks only at
//! what's known ([`Search::Indexed`]), so nothing waits on it.
//!
//! It's kept per document (shared by its copies) and, with a cache folder set
//! ([`set_font_cache_dir`]), on disk across sessions under a cheap key of the file
//! ([`reader_core::store::quick_file_key`]: its size, time and first and last MiB). Two files can
//! share a key, so an entry is only a hint: a font it names is opened before it's used, and if it
//! isn't of the face or doesn't set what the entry says, the entry is dropped and the index built
//! again.

use super::text::{Face, face_key};
use crate::pdf::{EditDoc, Obj, Ref};
use hayro_font::FontCache;
use reader_core::store::Store;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

const FORMAT: &str = "reader-edit-fonts/2";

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

/// How far a look for a character in the document's other subsets goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Search {
    /// As far as it must: pages' resources read, fonts opened.
    Full,
    /// Only what's known already ([`prepare`]); no more is read than the one font that confirms
    /// a remembered entry before it's used.
    Indexed,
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
    /// Pages [`prepare`] has done, or is doing.
    prepared: HashSet<usize>,
    /// Counts what changes what an indexed look finds (a [`prepare`] done, the index dropped).
    generation: u64,
}

fn lock(d: &EditDoc) -> MutexGuard<'_, Index> {
    d.faces.lock().unwrap_or_else(|e| e.into_inner())
}

impl Index {
    /// The entry on disk for this document, once (only a document read from one file has one).
    fn load(&mut self, d: &EditDoc) {
        if std::mem::replace(&mut self.loaded, true) || d.source_count() != 1 {
            return;
        }
        let Some(store) = STORE.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let src = d.source(0);
        let modified = src.path.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
        let key = store.key(&[&reader_core::store::quick_file_key((*src.bytes).as_ref(), modified)]);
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
        (self.found, self.seen, self.forms, self.hints, self.prepared) = Default::default();
        self.dirty = true;
        self.generation += 1;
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

    /// The next page's fonts noted, if there's a page left.
    fn discover_next(&mut self, d: &EditDoc) -> bool {
        if self.found.next >= d.page_count() {
            return false;
        }
        let p = self.found.next;
        self.discover(d, p);
        self.found.next += 1;
        self.dirty = true;
        true
    }

    fn member(&self, face: &str, i: usize) -> Option<Member> {
        self.found.faces.get(face).and_then(|v| v.get(i)).cloned()
    }

    /// Record what member `i` of `face` sets (as opened from the font itself).
    fn set_chars(&mut self, face: &str, i: usize, chars: &str) {
        if let Some(x) = self.found.faces.get_mut(face).and_then(|v| v.get_mut(i)) {
            self.hints.remove(&(x.num, x.gn));
            x.chars = Some(chars.to_string());
            self.dirty = true;
        }
    }
}

/// The characters font `r` sets, sorted, if it's a font of `face`.
fn chars_of(d: &EditDoc, face: &str, r: Ref) -> Option<String> {
    d.get_dict(r).filter(|x| face_key(x) == face)?;
    let cache = FontCache::new();
    let f = Face::load(d, &cache, &Obj::Ref(r));
    let mut c: Vec<char> = f.inverse().keys().copied().collect();
    c.sort_unstable();
    Some(c.into_iter().collect())
}

/// For each of `need` it can, a font of the document of face `face` (not `own`, the run's own)
/// that sets it, looking as far as `search` allows (see the module's notes).
pub(crate) fn siblings(d: &EditDoc, page: usize, face: &str, own: Option<Ref>, need: &[char], search: Search) -> HashMap<char, Ref> {
    let mut out = HashMap::new();
    if need.is_empty() {
        return out;
    }
    let mut idx = lock(d);
    idx.load(d);
    if search == Search::Full {
        idx.discover(d, page);
    }
    let mut left: Vec<char> = need.to_vec();
    let mut i = 0;
    loop {
        while !left.is_empty() {
            let Some(m) = idx.member(face, i) else { break };
            let r = Ref { src: 0, num: m.num, gn: m.gn };
            let hint = idx.hints.contains(&(m.num, m.gn));
            let chars = match m.chars {
                _ if Some(r) == own => None,
                Some(c) if !hint => Some(c),
                // From disk, and of no use here: not opened.
                Some(c) if !left.iter().any(|ch| c.contains(*ch)) => Some(c),
                // From disk, and to be used: checked against the font first.
                Some(c) => match chars_of(d, face, r) {
                    Some(fresh) if fresh == c => {
                        idx.set_chars(face, i, &fresh);
                        Some(fresh)
                    }
                    _ => {
                        idx.reset();
                        if search == Search::Full {
                            idx.discover(d, page);
                        }
                        (i, out, left) = (0, HashMap::new(), need.to_vec());
                        continue;
                    }
                },
                None if search == Search::Indexed => None,
                None => {
                    let c = chars_of(d, face, r).unwrap_or_default();
                    idx.set_chars(face, i, &c);
                    Some(c)
                }
            };
            if let Some(chars) = chars {
                left.retain(|ch| {
                    let has = chars.contains(*ch);
                    if has {
                        out.insert(*ch, r);
                    }
                    !has
                });
            }
            i += 1;
        }
        if left.is_empty() || search == Search::Indexed {
            break;
        }
        // On through the pages until the face has another font, or there are no more.
        let before = idx.found.faces.get(face).map_or(0, Vec::len);
        while idx.found.faces.get(face).map_or(0, Vec::len) == before && idx.discover_next(d) {}
        if idx.found.faces.get(face).map_or(0, Vec::len) == before {
            break;
        }
    }
    idx.save();
    out
}

/// The faces of page `page`'s own fonts (those its text can be edited in).
fn page_faces(d: &EditDoc, page: usize) -> Vec<String> {
    let Ok(pid) = d.page(page) else { return vec![] };
    let res = d.inherited(pid, b"Resources").map(|o| d.resolve(&o)).and_then(|o| o.as_dict().cloned()).unwrap_or_default();
    let fonts = d.dget(&res, b"Font").and_then(|f| f.as_dict().cloned()).unwrap_or_default();
    let mut out: Vec<String> = fonts.iter().filter_map(|(_, v)| d.resolve(v).as_dict().map(face_key)).collect();
    out.sort();
    out.dedup();
    out
}

/// Build the index ahead, for text edits on page `page`: every page's fonts noted, and those of
/// the faces of the page's fonts opened (those remembered from disk are checked when used). For a worker: the
/// index is locked one page or one font at a time, so a look made meanwhile waits for no more than
/// that and finds what's done so far. Nothing to do for a page done (or being done) already.
pub fn prepare(d: &EditDoc, page: usize) {
    {
        let mut idx = lock(d);
        if !idx.prepared.insert(page) {
            return;
        }
        idx.load(d);
        idx.discover(d, page);
    }
    while lock(d).discover_next(d) {}
    let faces = page_faces(d, page);
    // Again from the start if the index is dropped meanwhile (a look found a remembered font that
    // didn't match).
    'again: for _ in 0..2 {
        let generation = lock(d).generation;
        for face in &faces {
            let mut i = 0;
            loop {
                // (Each lock let go before the next: the guard of a `while let` lives through its body.)
                let Some(m) = lock(d).member(face, i) else { break };
                // Remembered ones are checked when a look would use them, not here.
                if m.chars.is_none() {
                    let fresh = chars_of(d, face, Ref { src: 0, num: m.num, gn: m.gn }).unwrap_or_default();
                    let mut idx = lock(d);
                    if idx.generation != generation {
                        drop(idx);
                        prepare_from_scratch(d, page);
                        continue 'again;
                    }
                    idx.set_chars(face, i, &fresh);
                }
                i += 1;
            }
        }
        break;
    }
    let mut idx = lock(d);
    idx.generation += 1;
    idx.save();
}

/// After the index was dropped: the pages' fonts noted again.
fn prepare_from_scratch(d: &EditDoc, page: usize) {
    {
        let mut idx = lock(d);
        idx.prepared.insert(page);
        idx.discover(d, page);
    }
    while lock(d).discover_next(d) {}
}

/// Counts what changes what an indexed look ([`Search::Indexed`]) finds: a look made again once
/// it changes may find more.
pub fn generation(d: &EditDoc) -> u64 {
    lock(d).generation
}
