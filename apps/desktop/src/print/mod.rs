//! Printing (`docs/decisions.md`, "Printing"): core writes the print-ready PDF
//! (`reader_ops::print`) and the system's own print path and dialog take it from there; there is
//! no print dialog of our own. macOS: the print panel as a sheet on the window, with a small
//! accessory for our two options (`macos.rs`). Linux: the desktop portal's dialog (`portal.rs`).
//! File ▸ Save as PDF… writes the same job to a file.
//!
//! Everything slow (opening the file for writing, writing the job) runs on a worker; the UI
//! thread only shows the dialog. Failures show in the status pill for a few seconds.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod parent;

use crate::app::App;
use reader_ops::edit::EditDoc;
use reader_ops::print::{PrintOptions, PrintPermission};
use rune::{FileDialogOptions, Tx};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// How long a print error stays in the pill.
const ERROR_FOR: Duration = Duration::from_secs(6);

/// A job on its way to the system: the tab's document as shown (edits included).
pub struct Job {
    pub doc: EditDoc,
    /// The document's file (for the log when printing fails).
    pub path: PathBuf,
    pub title: String,
    /// The page the view is on (0-based): the dialogs' "current page" and macOS's "Selection".
    pub current: usize,
    /// Pages selected in the sidebar, when more than one is (macOS's "Selection").
    pub selected: Vec<usize>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub permission: PrintPermission,
    /// What the OS is handed, when the platform wants it before its dialog opens.
    pub handoff: Option<Handoff>,
}

/// What the OS's print path is handed for a job, decided in one place ([`prepare`]). Today a
/// print-ready PDF written in full (a copy of the pages: 17,150 pages of the Arm manual take
/// seconds). The research on huge files (`pdf-reader-research/printing-fast.md`) weighs
/// alternatives that slot in here as variants: the original file passed through when nothing
/// needs changing, pages drawn lazily as the print operation asks for them, or a cloned file
/// with an incremental update.
pub enum Handoff {
    /// A print-ready PDF in the temporary folder (`reader_ops::print::print_document`).
    Written(PathBuf),
}

impl Handoff {
    /// The PDF to give the system.
    pub fn path(&self) -> &Path {
        match self {
            Handoff::Written(p) => p,
        }
    }

    /// The job is printed or cancelled: let go of what was made for it.
    pub fn done(&self) {
        match self {
            Handoff::Written(p) => {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// Make what the OS is handed for `doc` printed with `o`.
pub fn prepare(doc: &EditDoc, o: &PrintOptions) -> Result<Handoff, String> {
    let out = job_path();
    let r = reader_ops::print::print_document(doc, o, &out).map_err(|e| reader_log::chain(&e))?;
    let t = &r.timings;
    trace(&format!(
        "print job: {} pages, {} bytes in {:.1} ms (fields {:.1}, pages {:.1}, write {:.1}, images {:.1})",
        r.pages, r.bytes, t.total_ms, t.fields_ms, t.pages_ms, t.write_ms, t.images_ms
    ));
    Ok(Handoff::Written(out))
}

/// What a platform's print path tells the app.
pub enum Event {
    /// The job is open (and prepared, if the platform asked): show the dialog.
    Ready(Box<Job>),
    /// Something went wrong; the words to show.
    Failed(Failure),
    /// The dialog closed (printed or cancelled).
    Done,
    /// No system print dialog here (Linux without a portal): offer Save as PDF.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    NoDialog(Failure),
}

/// A print failure: the words the pill shows, and for the log every cause and the document's
/// path (never its contents).
pub struct Failure {
    pub shown: String,
    /// The error and its causes, on one line (`reader_log::chain`).
    pub cause: String,
    pub path: PathBuf,
}

impl Failure {
    pub fn new(shown: impl Into<String>, cause: impl Into<String>, path: &Path) -> Failure {
        Failure { shown: shown.into(), cause: cause.into(), path: path.to_path_buf() }
    }

    /// What the pill says.
    fn pill(&self) -> String {
        if self.cause.is_empty() { self.shown.clone() } else { format!("{}: {}", self.shown, self.cause) }
    }

    /// Cold path: the failure in the log, at error level.
    fn log(&self) {
        reader_log::error!("printing: {} ({}): {}", self.shown, self.path.display(), self.cause);
    }
}

/// Sends events to the app and wakes it.
#[derive(Clone)]
pub struct Events {
    tx: Sender<Event>,
    wake: Option<rune::Waker>,
}

impl Events {
    pub fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        if let Some(w) = &self.wake {
            w();
        }
    }
}

/// A platform's print path. Windows slots in here (`docs/decisions.md`).
pub trait PrintPath {
    /// The job to prepare before the dialog opens (macOS previews and prints it), or `None`
    /// when the dialog's settings shape it (Linux prepares after its dialog).
    fn before_dialog(&self, job: &Job) -> Option<PrintOptions>;
    /// Show the system's print dialog for `job` on the window, from the UI thread, returning at
    /// once; what happens next goes to `events`.
    fn print(&self, job: Job, window: Option<&rune::WindowHandle>, events: Events);
}

#[cfg(target_os = "macos")]
fn system() -> Option<impl PrintPath> {
    Some(macos::Panel)
}

#[cfg(target_os = "linux")]
fn system() -> Option<impl PrintPath> {
    Some(portal::Portal)
}

/// Windows: not yet (its print path is built and tested on a Windows machine).
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn system() -> Option<Unsupported> {
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
struct Unsupported;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl PrintPath for Unsupported {
    fn before_dialog(&self, _: &Job) -> Option<PrintOptions> {
        None
    }
    fn print(&self, _: Job, _: Option<&rune::WindowHandle>, _: Events) {}
}

thread_local! {
    /// The window, for parenting the dialogs (`App::on_window`).
    static WINDOW: RefCell<Option<rune::WindowHandle>> = const { RefCell::new(None) };
}

/// `App::on_window`: keep the window's handle for the dialogs.
pub fn on_window(w: &rune::WindowHandle) {
    WINDOW.with(|c| *c.borrow_mut() = Some(w.clone()));
}

/// The app's printing state.
pub struct Printing {
    tx: Sender<Event>,
    rx: Receiver<Event>,
    /// A job is being prepared or its dialog is open (a second ⌘P waits for it).
    pub busy: bool,
    /// Shown since.
    pub preparing: Option<Instant>,
    pub error: Option<(String, Instant)>,
}

impl Default for Printing {
    fn default() -> Self {
        let (tx, rx) = channel();
        Printing { tx, rx, busy: false, preparing: None, error: None }
    }
}

/// What the status pill says about printing, if anything.
pub fn pill(s: &App) -> Option<String> {
    if let Some((e, at)) = &s.print.error
        && at.elapsed() < ERROR_FOR
    {
        return Some(e.clone());
    }
    // Only a job that takes a moment to write says so (a long document).
    s.print.preparing.filter(|t| t.elapsed() > Duration::from_millis(250)).map(|_| "Preparing to print…".to_string())
}

fn events(s: &App) -> Events {
    Events { tx: s.print.tx.clone(), wake: s.waker.clone() }
}

/// The active tab as printing sees it.
struct Source {
    /// The editor's document, when the tab has edits (else the file is opened on the worker).
    doc: Option<EditDoc>,
    path: PathBuf,
    title: String,
    current: usize,
    selected: Vec<usize>,
}

fn source(s: &App) -> Option<Source> {
    let tab = s.tab()?;
    tab.doc.as_ref()?;
    let doc = tab.edit.editor.as_ref().map(|e| e.doc.clone());
    let selected = if tab.edit.selected.len() > 1 { tab.edit.selected.iter().copied().collect() } else { vec![] };
    Some(Source { doc, path: tab.path.clone(), title: tab.title.clone(), current: tab.current_page(s.viewport), selected })
}

fn open_doc(doc: Option<EditDoc>, path: &Path) -> Result<EditDoc, String> {
    match doc {
        Some(d) => Ok(d),
        None => reader_ops::Bytes::open(path).and_then(|b| reader_ops::edit::open(std::sync::Arc::new(b), None, Some(path))).map_err(|e| reader_log::chain(&e)),
    }
}

fn refused() -> String {
    "This document doesn't allow printing".into()
}

/// File ▸ Print… (⌘P).
pub fn open(s: &mut App, _tx: &mut Tx) {
    if s.print.busy {
        return;
    }
    let Some(Source { doc, path, title, current, selected }) = source(s) else { return };
    trace("print asked");
    let Some(sys) = system() else {
        s.print.error = Some(("Printing isn't available on this system yet; use Save as PDF".into(), Instant::now()));
        return;
    };
    s.print.busy = true;
    s.print.preparing = Some(Instant::now());
    s.print.error = None;
    let ev = events(s);
    let _ = std::thread::Builder::new().name("print-job".into()).spawn(move || {
        let t0 = Instant::now();
        let doc = match open_doc(doc, &path) {
            Ok(d) => d,
            Err(e) => return ev.send(Event::Failed(Failure::new(format!("Can't print {title}"), e, &path))),
        };
        let permission = reader_ops::print::permission(&doc);
        if permission == PrintPermission::Denied {
            return ev.send(Event::Failed(Failure::new(refused(), "", &path)));
        }
        trace(&format!("print document open in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        let mut job = Job { doc, path, title, current, selected, permission, handoff: None };
        if let Some(o) = sys.before_dialog(&job) {
            match prepare(&job.doc, &o) {
                Ok(h) => job.handoff = Some(h),
                Err(e) => return ev.send(Event::Failed(Failure::new(format!("Can't print {}", job.title), e, &job.path))),
            }
        }
        ev.send(Event::Ready(Box::new(job)));
    });
}

/// Where a job's print-ready PDF goes: the system's temporary folder (removed after printing).
pub fn job_path() -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("{}-print", crate::brand::BUNDLE_ID));
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{}-{}.pdf", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

fn trace(what: &str) {
    if std::env::var_os(crate::brand::env_var("TRACE")).is_some() {
        eprintln!("trace: {:>7.1} ms {what}", crate::app::process_ms());
    }
}

/// From the app's poll: show a dialog whose job is ready, take failures. True when something changed.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let mut changed = false;
    while let Ok(e) = s.print.rx.try_recv() {
        changed = true;
        match e {
            Event::Ready(job) => {
                s.print.preparing = None;
                trace("print dialog opening");
                if let Some(sys) = system() {
                    let window = WINDOW.with(|w| w.borrow().clone());
                    sys.print(*job, window.as_ref(), events(s));
                }
            }
            Event::Failed(f) => {
                f.log();
                s.print.busy = false;
                s.print.preparing = None;
                s.print.error = Some((f.pill(), Instant::now()));
                tx.wake_after(ERROR_FOR);
            }
            Event::Done => {
                #[cfg(target_os = "macos")]
                macos::release();
                s.print.busy = false;
                s.print.preparing = None;
            }
            Event::NoDialog(f) => {
                s.print.busy = false;
                s.print.preparing = None;
                f.log();
                s.print.error = Some(("No print dialog on this desktop: save as PDF and print that".into(), Instant::now()));
                tx.wake_after(ERROR_FOR);
                save_as_pdf(s, tx);
            }
        }
    }
    if s.print.preparing.is_some() {
        // The pill appears if writing takes a while.
        tx.wake_after(Duration::from_millis(260));
    }
    changed
}

/// File ▸ Save as PDF…: the print-ready PDF of every page (annotations flattened by their Print
/// flag, form values drawn, nothing interactive left) written to a file.
pub fn save_as_pdf(s: &mut App, tx: &mut Tx) {
    let Some(Source { doc, path, title, .. }) = source(s) else { return };
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Document".into());
    let options = FileDialogOptions { title: "Save as PDF".into(), file_name: Some(format!("{stem} (print).pdf")), directory: path.parent().map(Path::to_path_buf), ..Default::default() }.filter("PDF", &["pdf"]);
    let ev = events(s);
    tx.save_file(options, move |s: &mut App, result, _tx| {
        let Ok(Some(out)) = result else { return };
        if same_file(&out, &path) {
            s.print.error = Some(("Choose another name: that's the document itself".into(), Instant::now()));
            return;
        }
        let ev = ev.clone();
        let _ = std::thread::Builder::new().name("print-save".into()).spawn(move || {
            let r = open_doc(doc, &path).and_then(|d| {
                if reader_ops::print::permission(&d) == PrintPermission::Denied {
                    return Err(refused());
                }
                let o = PrintOptions::all(d.page_count());
                let tmp = out.with_extension("pdf.tmp");
                let r = reader_ops::print::print_document(&d, &o, &tmp).map_err(|e| reader_log::chain(&e)).and_then(|_| std::fs::rename(&tmp, &out).map_err(|e| reader_log::chain(&e)));
                if r.is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
                r
            });
            if let Err(e) = r {
                ev.send(Event::Failed(Failure::new(format!("Can't save {title} as PDF"), e, &path)));
            }
        });
    });
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
