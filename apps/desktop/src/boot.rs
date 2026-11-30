//! The first milliseconds: before Rune builds its event loop or window, `main` reads the
//! session, opens the document the first frame will show and queues that view's renders, so
//! its pixels are ready when the first frame is built. Everything else (other tabs, outline,
//! text, OCR) waits until the first page is on screen.

use crate::app::{Opened, RENDER_BUDGET};
use crate::session::{self, Session};
use crate::tab::{Fit, Restore};
use reader_core::{Document, PageRenderer};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// A tab the launch will show, in order.
pub struct BootTab {
    pub id: u64,
    pub path: PathBuf,
    pub fit: Fit,
    pub restore: Option<Restore>,
    /// Its document is already being opened.
    pub started: bool,
    /// The second view of a document split against itself.
    pub second: Option<crate::session::SavedTab>,
}

pub struct Boot {
    pub renderer: Arc<PageRenderer>,
    pub tx: Sender<Opened>,
    pub rx: Mutex<Option<Receiver<Opened>>>,
    pub tabs: Mutex<Vec<BootTab>>,
    pub active: usize,
    pub sidebar: bool,
    pub recent: Vec<PathBuf>,
    /// The toolbar's own tools, as the session left them.
    pub tool_ids: Option<Vec<String>>,
    pub hide_labels: bool,
    pub folds: Vec<crate::session::Folds>,
    pub reading: Vec<PathBuf>,
    /// The split the session left, and whether the next split of two documents starts synced.
    pub split: Option<crate::session::SavedSplit>,
    pub sync_two: bool,
    /// The Settings page last open.
    pub settings_page: String,
}

static BOOT: OnceLock<Boot> = OnceLock::new();
static WAKER: Mutex<Option<rune::Waker>> = Mutex::new(None);

pub fn get() -> Option<&'static Boot> {
    BOOT.get()
}

/// Wake the UI (once Rune has given the app its waker).
pub fn wake() {
    if let Some(w) = WAKER.lock().unwrap().as_ref() {
        w();
    }
}

pub fn set_waker(w: rune::Waker) {
    *WAKER.lock().unwrap() = Some(w);
}

/// The viewer's size before the first layout: the window as it opens, less the chrome.
pub fn viewport_guess(sidebar: bool) -> [f32; 2] {
    crate::chrome::viewport_in(crate::WINDOW, sidebar, false)
}

/// The display scale the first frame is planned for (Rune reports the real one on the first
/// poll; a different one re-plans). Windows says it: the system's (the real one, the manifest
/// making the app per-monitor aware), most often 1, 1.25 or 1.5, where 2 had the first document
/// recorded and drawn twice, at 2 and then at the real scale. Elsewhere 2, as on most Macs.
pub fn scale_guess() -> f32 {
    #[cfg(windows)]
    {
        // SAFETY: reads the system's DPI; takes nothing.
        #[allow(unsafe_code)]
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() };
        if dpi > 0 {
            return dpi as f32 / 96.0;
        }
    }
    2.0
}

/// The files the command line names. Rune's own flags and their values (`--window-script FILE`)
/// and other options aren't, nor AppKit's defaults and their values (`-AppleLanguages "(de)"`,
/// `-NSRequiresAquaSystemAppearance YES`: a capital after one dash), which were opened as files.
/// After `--` every argument is a file: Windows' open command passes it so (`"…exe" -- "%1"`),
/// and a file may be named like an option.
pub fn file_args(extra: &[String]) -> Vec<&str> {
    let end = extra.iter().position(|a| a == "--").unwrap_or(extra.len());
    let mut files = Vec::new();
    let mut args = extra[..end].iter();
    while let Some(a) = args.next() {
        if a.strip_prefix('-').is_some_and(|f| f.starts_with(|c: char| c.is_ascii_uppercase())) {
            args.next();
        } else if !a.starts_with("--") {
            files.push(a.as_str());
        }
    }
    files.extend(extra.iter().skip(end + 1).map(String::as_str));
    files
}

/// Called first thing in `main` (not for headless runs, which open synchronously).
pub fn start(session_on: bool) {
    let args: Vec<PathBuf> = file_args(rune::extra_args()).into_iter().map(|a| std::fs::canonicalize(a).unwrap_or_else(|_| PathBuf::from(a))).collect();
    let sess: Option<Session> = if session_on {
        crate::app::app_dirs().and_then(|d| session::load(d.state()))
    } else {
        None
    };
    let mut tabs: Vec<BootTab> = Vec::new();
    let mut active = 0;
    let mut sidebar = false;
    let mut next = 1u64;
    if let Some(s) = &sess {
        sidebar = s.sidebar;
        for t in &s.tabs {
            tabs.push(BootTab {
                id: next,
                path: t.path.clone(),
                fit: Fit::parse(&t.fit),
                restore: Some(t.restore()),
                started: false,
                second: t.second.as_deref().cloned(),
            });
            next += 1;
        }
        active = s.active.min(tabs.len().saturating_sub(1));
    }
    for a in args {
        match tabs.iter().position(|t| t.path == a) {
            Some(i) => active = i,
            None => {
                tabs.push(BootTab { id: next, path: a, fit: Fit::Width, restore: None, started: false, second: None });
                next += 1;
                active = tabs.len() - 1;
            }
        }
    }
    let renderer = Arc::new(PageRenderer::new(0, RENDER_BUDGET));
    let (tx, rx) = channel();
    let split = sess.as_ref().and_then(|s| s.split.clone());
    if let Some(t) = tabs.get_mut(active) {
        t.started = true;
        // In a split, the first page renders for its pane.
        let guess = viewport_guess(sidebar);
        let viewport = split.as_ref().filter(|sp| sp.tabs[sp.focus.min(1)] == active).map_or(guess, |sp| crate::split::guess(guess, sp));
        open(t.id, t.path.clone(), Some((t.fit, t.restore, viewport, scale_guess())), renderer.clone(), tx.clone());
    }
    let sync_two = sess.as_ref().is_some_and(|s| s.sync_two);
    let settings_page = sess.as_ref().map(|s| s.settings_page.clone()).unwrap_or_default();
    let (recent, tool_ids, hide_labels, folds, reading) = sess.map(|s| (s.recent, s.tool_ids, s.hide_labels, s.folds, s.reading)).unwrap_or_default();
    let _ = BOOT.set(Boot { renderer, tx, rx: Mutex::new(Some(rx)), tabs: Mutex::new(tabs), active, sidebar, recent, tool_ids, hide_labels, folds, reading, split, sync_two, settings_page });
}

/// Open a document on a worker: send it as soon as it parses (queuing its first view's renders
/// when `prerender` says how it will be shown), then its outline.
pub fn open(id: u64, path: PathBuf, prerender: Option<(Fit, Option<Restore>, [f32; 2], f32)>, renderer: Arc<PageRenderer>, tx: Sender<Opened>) {
    std::thread::Builder::new().name("open".into()).spawn(move || {
        reader_core::memtag::set(reader_core::memtag::Tag::Open);
        open_now(id, path, prerender, renderer, tx)
    }).expect("spawn open");
}

pub fn open_now(id: u64, path: PathBuf, prerender: Option<(Fit, Option<Restore>, [f32; 2], f32)>, renderer: Arc<PageRenderer>, tx: Sender<Opened>) {
    let t0 = Instant::now();
    crate::launch::mark("doc.open.begin");
    let result = Document::open_with_password(&path, crate::edit::document::password(&path).as_deref());
    crate::launch::mark("doc.open.done");
    let ms = t0.elapsed().as_secs_f32() * 1000.0;
    match &result {
        Ok(doc) => tracing::debug!("opened {} ({} pages) in {ms:.1} ms", path.display(), doc.page_count()),
        Err(e) => tracing::warn!("can't open {}: {e}", path.display()),
    }
    let doc = result.as_ref().ok().cloned();
    if let (Some(doc), Some((fit, restore, viewport, scale))) = (&doc, prerender) {
        // A long document is laid out with provisional sizes (exact for the restored page);
        // the UI does the same, and both re-lay out when the exact sizes arrive below.
        let anchor: Vec<usize> = restore.map(|r| r.page).into_iter().collect();
        let sizes = Arc::new(doc.page_sizes_quick(&anchor).0);
        // A restored spread or grid as the tab will show it (the file's hints read only then).
        let arrange = match restore.filter(|r| r.per_row > 1) {
            Some(r) => {
                let info = doc.info();
                crate::layout::Arrange { per_row: r.per_row, cover: r.cover.unwrap_or(info.cover_alone()), r2l: r.r2l.unwrap_or(info.right_to_left()) }
            }
            None => crate::layout::Arrange::default(),
        };
        let (layout, scroll) = crate::tab::initial_view(sizes, fit, restore, arrange, viewport, scale);
        // CPU tiles for the first frame, with the GPU on too: it draws the pages once its
        // pipelines are in and their scenes recorded (src/gpu.rs).
        renderer.want(crate::tiles::plan(doc, &layout, scroll, viewport, scale).jobs);
        crate::launch::mark("doc.prerender.queued");
    }
    let _ = tx.send(Opened::Doc { tab: id, result: result.map_err(|e| e.to_string()), ms });
    wake();
    // Every page's size, for a long document whose sizes weren't known (one walk of the page
    // tree, beside the first renders).
    if let Some(doc) = &doc
        && !doc.page_sizes_known()
    {
        let sizes = doc.page_sizes();
        crate::launch::mark("doc.sizes.done");
        let _ = tx.send(Opened::Sizes { tab: id, sizes });
        wake();
    }
    // The outline can take tens of milliseconds on a big book; it waits for the first page.
    if let Some(doc) = doc {
        crate::launch::wait_page_shown();
        let rows = crate::app::outline_rows(&doc.outline());
        if !rows.is_empty() {
            let _ = tx.send(Opened::Outline { tab: id, rows });
            wake();
        }
        let t0 = Instant::now();
        // Reading the fields opens the file a second time for editing (its cross-reference
        // table and page tree), which a long document without a form shouldn't pay for.
        let fields = if doc.info().has_form { crate::edit::forms::load(&path) } else { Vec::new() };
        if !fields.is_empty() {
            if std::env::var_os(crate::brand::env_var("TRACE")).is_some() {
                eprintln!("trace: form: {} fields read in {:.1} ms", fields.len(), t0.elapsed().as_secs_f32() * 1000.0);
            }
            let _ = tx.send(Opened::Form { tab: id, fields });
            wake();
        }
    }
}

#[cfg(test)]
mod tests {
    /// Security (H-2): Windows' open command passes the file after `--`; from there every
    /// argument is a file, even one named like an option.
    #[test]
    fn after_a_double_dash_every_argument_is_a_file() {
        let args = ["--flag", "a.pdf", "--", "--window-script", "-b.pdf"].map(String::from);
        assert_eq!(super::file_args(&args), ["a.pdf", "--window-script", "-b.pdf"]);
    }

    /// AppKit's defaults on the command line (Xcode's scheme, a translator's
    /// `-AppleLanguages "(de)"`) and their values aren't files.
    #[test]
    fn appkit_defaults_are_not_files() {
        let args = ["-AppleLanguages", "(de)", "a.pdf", "-NSRequiresAquaSystemAppearance", "YES", "b.pdf", "--", "-C.pdf"].map(String::from);
        assert_eq!(super::file_args(&args), ["a.pdf", "b.pdf", "-C.pdf"]);
    }
}
