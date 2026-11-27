//! Text in scans and images, recognised in the background so it can be selected, copied and
//! searched like the PDF's own text. Visible pages go first, then their neighbours; a page
//! that scrolls away is cancelled. What to recognise and how the words join the page's text is
//! decided in reader-core (`Document::ocr_regions`, `Document::recognize`).
//!
//! Two workers recognise at once (Vision runs two pages in about the time of one; more don't
//! help). Every page asked for ends in exactly one of: recognised (from the recogniser or the
//! on-disk cache), nothing to recognise, or failed after one retry (logged, and shown); a page
//! cancelled because it scrolled away is asked for again when it comes back.

use crate::app::App;
use reader_core::{CancelToken, Document, OcrCache, OcrEngine, OcrParams};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

type Key = (u64, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Queued,
    Running,
    /// Recognised; how many words it added.
    Done(usize),
    /// Nothing to recognise (a text page).
    Nothing,
    Failed,
}

enum Event {
    Started(Key),
    Finished(Key, usize, f32),
    Nothing(Key),
    Failed(Key, String),
    Cancelled(Key),
}

#[derive(Default)]
struct Shared {
    queue: VecDeque<(Document, usize)>,
    wanted: HashSet<Key>,
    running: Vec<(Key, CancelToken)>,
}

/// Pages recognised at once.
const WORKERS: usize = 2;

pub struct Ocr {
    state: HashMap<Key, State>,
    shared: Arc<(Mutex<Shared>, Condvar)>,
    events: Receiver<Event>,
    /// Vision is preparing its models: this binary's first recognition (`vision_marker`).
    preparing: Arc<AtomicBool>,
}

impl Default for Ocr {
    fn default() -> Self {
        let shared: Arc<(Mutex<Shared>, Condvar)> = Arc::default();
        let (tx, events) = channel();
        // One engine for both workers (built on first use), and the cache in the app's cache folder.
        let engine: Arc<Mutex<Option<Result<OcrEngine, String>>>> = Arc::default();
        let dir = crate::app::app_dirs().map(|d| d.cache().join("ocr"));
        let cache = dir.clone().map(|d| OcrCache::new(d, OcrCache::DEFAULT_MAX_BYTES));
        let preparing = Arc::new(AtomicBool::new(false));
        for i in 0..WORKERS {
            let (s, tx, engine, cache, dir, preparing) = (shared.clone(), tx.clone(), engine.clone(), cache.clone(), dir.clone(), preparing.clone());
            std::thread::Builder::new().name(format!("ocr-{i}")).spawn(move || worker(s, tx, engine, cache, dir, preparing, i == 0)).expect("spawn OCR worker");
        }
        Self { state: HashMap::new(), shared, events, preparing }
    }
}

impl Ocr {
    pub fn state(&self, doc: u64, page: usize) -> Option<State> {
        self.state.get(&(doc, page)).copied()
    }

    /// Recognition waits on Vision preparing its models (this binary's first run), not a hang.
    pub fn preparing(&self) -> bool {
        self.preparing.load(Ordering::Relaxed)
    }

    /// Document `old` gave way to `new` (an edit's preview): pages `(old, new)` keep what was
    /// recognised on them (`Document::set_ocr` moved the words); the rest are recognised again.
    pub fn carry(&mut self, old: u64, new: u64, pages: &[(usize, usize)]) {
        let to: HashMap<usize, Vec<usize>> = pages.iter().fold(HashMap::new(), |mut m, &(a, b)| {
            m.entry(a).or_default().push(b);
            m
        });
        let moved: Vec<(Key, State)> = self.state.extract_if(|k, _| k.0 == old).collect();
        for ((_, p), st) in moved {
            if matches!(st, State::Done(_) | State::Nothing) {
                for &q in to.get(&p).into_iter().flatten() {
                    self.state.insert((new, q), st);
                }
            }
        }
    }

    /// Work queued or running (headless snapshots wait for it).
    pub fn busy(&self) -> bool {
        let s = self.shared.0.lock().unwrap();
        !s.queue.is_empty() || !s.running.is_empty()
    }
}

/// Vision prepares its models on an app binary's first recognition: 25-54 s, again for the same
/// bytes at another path, and after an OS update. This marker says it's done for this
/// executable (path, size, modification time) and engine (its fingerprint, the OCR cache key's,
/// which carries the OS version). `None` off Vision, where there's nothing to prepare.
fn vision_marker(dir: &Path, engine: &OcrEngine) -> Option<PathBuf> {
    use reader_core::ocr::Recognizer;
    use std::hash::{Hash, Hasher};
    let id = engine.cache_id().filter(|id| id.contains("vision:"))?;
    let exe = std::env::current_exe().ok()?;
    let meta = std::fs::metadata(&exe).ok()?;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (exe, meta.len(), mtime, id).hash(&mut h);
    Some(dir.join(format!("vision-ready-{:016x}", h.finish())))
}

#[allow(clippy::too_many_arguments)]
fn worker(
    shared: Arc<(Mutex<Shared>, Condvar)>,
    tx: Sender<Event>,
    engine: Arc<Mutex<Option<Result<OcrEngine, String>>>>,
    cache: Option<OcrCache>,
    dir: Option<PathBuf>,
    preparing: Arc<AtomicBool>,
    housekeeper: bool,
) {
    let mut recognised = false;
    let trace = std::env::var_os(crate::brand::env_var("TRACE")).is_some();
    loop {
        let (doc, page, cancel) = {
            let (lock, cv) = &*shared;
            let mut s = lock.lock().unwrap();
            loop {
                if let Some((doc, page)) = s.queue.pop_front() {
                    if s.wanted.contains(&(doc.id(), page)) {
                        let cancel = CancelToken::new();
                        s.running.push(((doc.id(), page), cancel.clone()));
                        break (doc, page, cancel);
                    }
                    let _ = tx.send(Event::Cancelled((doc.id(), page)));
                    continue;
                }
                if std::mem::take(&mut recognised) && s.running.is_empty() {
                    drop(s);
                    trim_heap();
                    s = lock.lock().unwrap();
                    continue;
                }
                // Idle: let go of closed documents' render caches, now and every second.
                if housekeeper {
                    drop(s);
                    reader_core::trim_thread_caches();
                    s = lock.lock().unwrap();
                }
                if !s.queue.is_empty() {
                    continue;
                }
                s = cv.wait_timeout(s, std::time::Duration::from_secs(1)).unwrap().0;
            }
        };
        let key = (doc.id(), page);
        let event = match doc.ocr_regions(page) {
            Ok(r) if r.is_empty() => Event::Nothing(key),
            Ok(_) => {
                recognised = true;
                let _ = tx.send(Event::Started(key));
                let engine = engine
                    .lock()
                    .unwrap()
                    .get_or_insert_with(|| OcrEngine::platform_default(bundled_models().as_deref(), Vec::new(), false).map_err(|e| e.to_string()))
                    .clone();
                match engine {
                    Err(e) => Event::Failed(key, e),
                    Ok(engine) => {
                        let marker = dir.as_deref().and_then(|d| vision_marker(d, &engine)).filter(|m| !m.exists());
                        if marker.is_some() && !preparing.swap(true, Ordering::Relaxed) && trace {
                            eprintln!("trace: {:>7.1} ms OCR: Vision prepares its models (this binary's first run)", crate::app::process_ms());
                        }
                        // One retry: a recogniser can fail once (the Neural Engine busy, memory
                        // pressure) and work the next time.
                        let mut result = doc.recognize_cached(page, &engine, OcrParams::default(), cache.as_ref(), &cancel);
                        if matches!(&result, Err(e) if e.kind != reader_core::ErrorKind::Cancelled) && !cancel.is_cancelled() {
                            result = doc.recognize_cached(page, &engine, OcrParams::default(), cache.as_ref(), &cancel);
                        }
                        if let (Some(m), Ok(_)) = (&marker, &result) {
                            let _ = std::fs::create_dir_all(m.parent().unwrap_or(Path::new(".")));
                            let _ = std::fs::write(m, b"");
                            if preparing.swap(false, Ordering::Relaxed) && trace {
                                eprintln!("trace: {:>7.1} ms OCR: Vision ready", crate::app::process_ms());
                            }
                        }
                        match result {
                            Ok(o) => Event::Finished(key, o.word_count(), o.ms),
                            Err(e) if e.kind == reader_core::ErrorKind::Cancelled => Event::Cancelled(key),
                            Err(e) => Event::Failed(key, e.to_string()),
                        }
                    }
                }
            }
            Err(e) => Event::Failed(key, e.to_string()),
        };
        shared.0.lock().unwrap().running.retain(|(k, _)| *k != key);
        match &event {
            // Cold path, always logged: the page shows as not recognised.
            Event::Failed(_, msg) => tracing::error!("OCR: page {} not recognised: {msg}", page + 1),
            Event::Cancelled(_) if trace => eprintln!("trace: {:>7.1} ms OCR page {} cancelled", crate::app::process_ms(), page + 1),
            _ => {}
        }
        let _ = tx.send(event);
        if let Some(w) = WAKER.lock().unwrap().as_ref() {
            w();
        }
    }
}

/// Give memory the allocator has freed back to the system. Recognising a page frees hundreds of
/// MB of buffers on the recogniser's threads, which glibc keeps in per-thread arenas (Linux, at
/// rest: the arXiv paper 542 -> 447 MB, a scan 455 -> 354 MB); macOS's malloc keeps freed regions
/// too (closing ten heavy tabs left 305 MB of them).
pub(crate) fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only returns free memory to the system and takes no pointers.
    unsafe {
        libc::malloc_trim(0);
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: usize) -> usize;
        }
        // SAFETY: a null zone means every zone; goal 0 releases all it can. Only free pages go.
        unsafe {
            malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
}

/// PP-OCR models shipped with the app, if any: inside the macOS bundle
/// (`Contents/Resources/ocr-models`) or a Linux package (`<prefix>/share/<BUNDLE_ID>/ocr-models`,
/// next to `<prefix>/bin`); otherwise reader-ocr looks in `$READER_OCR_MODELS` or
/// `~/.cache/reader-ocr/models`. On macOS Apple Vision needs no models.
fn bundled_models() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?.parent()?;
    [root.join("Resources/ocr-models"), root.join("share").join(crate::brand::BUNDLE_ID).join("ocr-models")].into_iter().find(|d| d.is_dir())
}

static WAKER: Mutex<Option<rune::Waker>> = Mutex::new(None);

pub fn set_waker(w: rune::Waker) {
    *WAKER.lock().unwrap() = Some(w);
}

/// Ask for the pages on screen (first) and a couple either side; cancel what scrolled away.
pub fn visible(s: &mut App, doc: &Document, vis: std::ops::Range<usize>) {
    if vis.is_empty() {
        return;
    }
    let id = doc.id();
    let n = doc.page_count();
    let near: Vec<usize> = (vis.start.saturating_sub(2)..(vis.end + 2).min(n)).filter(|p| !vis.contains(p)).collect();
    let (lock, cv) = &*s.ocr.shared;
    let mut sh = lock.lock().unwrap();
    sh.wanted = vis.clone().chain(near.iter().copied()).map(|p| (id, p)).collect();
    for (k, c) in &sh.running {
        if !sh.wanted.contains(k) {
            c.cancel();
        }
    }
    let mut added = false;
    // A page already analysed and known to need no OCR (it has a text layer) isn't queued.
    let needs = |p: usize| doc.ocr_regions_known(p).is_none_or(|r| !r.is_empty());
    for p in vis.clone().rev() {
        if let Entry::Vacant(e) = s.ocr.state.entry((id, p)) {
            if !needs(p) {
                e.insert(State::Nothing);
                continue;
            }
            sh.queue.push_front((doc.clone(), p));
            e.insert(State::Queued);
            added = true;
        }
    }
    for p in near {
        if let Entry::Vacant(e) = s.ocr.state.entry((id, p)) {
            if !needs(p) {
                e.insert(State::Nothing);
                continue;
            }
            sh.queue.push_back((doc.clone(), p));
            e.insert(State::Queued);
            added = true;
        }
    }
    if added {
        cv.notify_all();
    }
}

/// Apply finished work. Returns the documents whose text changed, so the view redraws and a
/// running search can include the new words.
pub fn finished(s: &mut App) -> Vec<(u64, usize)> {
    let mut changed = Vec::new();
    while let Ok(e) = s.ocr.events.try_recv() {
        match e {
            Event::Started(k) => {
                s.ocr.state.insert(k, State::Running);
                changed.push(k);
            }
            Event::Finished(k, words, ms) => {
                if s.trace {
                    eprintln!("trace: {:>7.1} ms OCR page {} done: {words} words in {ms:.0} ms", crate::app::process_ms(), k.1 + 1);
                }
                s.ocr.state.insert(k, State::Done(words));
                changed.push(k);
            }
            Event::Nothing(k) => {
                s.ocr.state.insert(k, State::Nothing);
            }
            Event::Failed(k, msg) => {
                tracing::warn!("OCR failed on page {} of document {}: {msg}", k.1 + 1, k.0);
                s.ocr.state.insert(k, State::Failed);
                changed.push(k);
            }
            Event::Cancelled(k) => {
                // Asked for again when it comes back on screen.
                s.ocr.state.remove(&k);
                changed.push(k);
            }
        }
    }
    changed
}