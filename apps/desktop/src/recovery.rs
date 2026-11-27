//! Never losing work (docs/decisions.md, "Never losing work"). Each edited tab's unsaved
//! operations go to a journal in the app's data folder (`reader_ops::edit::journal`) a second
//! after the last edit, written on a thread of its own; saving the document or discarding its
//! changes deletes it. After a crash or a kill, the next launch looks for journals once the first
//! page is up and offers each document's changes back: restoring opens the file as it is now and
//! replays them into the tab's history, unsaved, to review, undo or save. A file that changed on
//! disk since is said so, and restoring it is a choice, never automatic.

use crate::app::App;
use reader_ops::edit::EditDoc;
use reader_ops::edit::journal::{self, Fit, Journal};
use rune::{El, Tx, Waker, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};

/// A journal is written this long after the last edit, and a stream of edits waits no longer
/// than `MOST`.
const QUIET: Duration = Duration::from_secs(1);
const MOST: Duration = Duration::from_secs(5);

/// A journal found at launch, offered back.
pub struct Found {
    pub file: PathBuf,
    pub journal: Journal,
    pub fit: Fit,
}

enum Job {
    Write { dir: PathBuf, doc: Box<EditDoc>, mtime: i128 },
    Remove { dir: PathBuf, path: PathBuf },
    Delete(PathBuf),
    Scan { dir: PathBuf, waker: Option<Waker>, back: Sender<Vec<Found>> },
    Flush(SyncSender<()>),
}

/// What's watched of one tab's editor.
struct Watch {
    /// The revision last journaled (or found clean), and the last one seen.
    written: u64,
    seen: u64,
    /// When the revision last changed, and when it first did since the last write.
    since: Option<Instant>,
    first: Option<Instant>,
    /// The file's modified time when editing started.
    mtime: i128,
}

#[derive(Default)]
pub struct Recovery {
    jobs: Option<Sender<Job>>,
    tabs: HashMap<u64, Watch>,
    scanned: bool,
    found_rx: Option<Receiver<Vec<Found>>>,
    /// Journals from a session that didn't end, and whether the question about them is open.
    pub found: Vec<Found>,
    pub offer: bool,
    /// Restores waiting for their tab's document to open.
    pending: Vec<(u64, Found)>,
    /// When each tab was last saved, as the toolbar says it.
    saved: HashMap<u64, String>,
    /// A save that failed, and why: asked about in a dialog, never only logged.
    pub failed: Option<(u64, String)>,
}

fn dir(s: &App) -> Option<PathBuf> {
    // Tooling runs (snapshots, scripts) keep no journals, as they keep no session.
    s.use_session().then(|| s.dirs.as_ref().map(|d| d.data().join("recovery"))).flatten()
}

fn send(s: &mut App, job: Job) {
    let tx = s.recovery.jobs.get_or_insert_with(|| {
        let (tx, rx) = channel();
        if let Err(e) = std::thread::Builder::new().name("recovery".into()).spawn(move || worker(rx)) {
            tracing::warn!("can't start keeping unsaved changes: {e}");
        }
        tx
    });
    let _ = tx.send(job);
}

fn worker(rx: Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        match job {
            Job::Write { dir, doc, mtime } => {
                let r = Journal::of(&doc, mtime).map_err(|e| e.to_string()).and_then(|j| j.write(&dir).map_err(|e| reader_log::chain(&e)));
                if let Err(e) = r {
                    tracing::warn!("can't keep the unsaved changes of {}: {e}", doc.source(0).path.as_deref().unwrap_or(Path::new("?")).display());
                }
            }
            Job::Remove { dir, path } => {
                if let Err(e) = journal::remove(&dir, &path) {
                    tracing::warn!("can't delete the recovery journal of {}: {e}", path.display());
                }
            }
            Job::Delete(file) => {
                if let Err(e) = std::fs::remove_file(&file)
                    && e.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!("can't delete {}: {e}", file.display());
                }
            }
            Job::Scan { dir, waker, back } => {
                let _ = back.send(scan(&dir));
                if let Some(w) = waker {
                    w();
                }
            }
            Job::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// The journals a session that didn't end left behind (one whose process still runs is another
/// window's). Each is moved under a name of its own, so a journal this session writes for the
/// same file can't replace it before it's answered.
fn scan(dir: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    for file in journal::list(dir) {
        let j = match Journal::read(&file) {
            Ok(j) => j,
            Err(e) => {
                tracing::warn!("{}: {e}", file.display());
                continue;
            }
        };
        if j.pid != std::process::id() && alive(j.pid) {
            continue;
        }
        let file = if file.file_name().is_some_and(|n| n.to_string_lossy() == journal::file_name(&j.file.path)) {
            let aside = file.with_extension(format!("{}.{}", j.written, journal::EXT));
            std::fs::rename(&file, &aside).map(|_| aside).unwrap_or(file)
        } else {
            file
        };
        let fit = j.fit();
        tracing::info!("unsaved changes found for {}: {} edit(s), {fit:?}", j.file.path.display(), j.ops.len());
        out.push(Found { file, journal: j, fit });
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.journal.written));
    out
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    #[allow(unsafe_code)]
    let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
fn alive(_: u32) -> bool {
    false
}

fn mtime(path: &Path) -> i128 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as i128)
}

/// Journals edits that have settled, looks for old journals once the first page is up, and
/// finishes restores whose documents have opened. True when the view changed.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    // Nothing to do while reading (this runs every frame of a scroll).
    let r = &s.recovery;
    if r.scanned && r.found_rx.is_none() && r.pending.is_empty() && r.tabs.is_empty() && s.tabs.iter().all(|t| t.edit.editor.as_ref().is_none_or(|e| !journal::allowed(&e.doc))) {
        return false;
    }
    let Some(dir) = dir(s) else { return false };
    let mut changed = false;
    if !s.recovery.scanned && s.released {
        s.recovery.scanned = true;
        let (back, rx) = channel();
        s.recovery.found_rx = Some(rx);
        let waker = s.waker.clone();
        send(s, Job::Scan { dir: dir.clone(), waker, back });
    }
    if let Some(rx) = &s.recovery.found_rx
        && let Ok(found) = rx.try_recv()
    {
        s.recovery.found_rx = None;
        if !found.is_empty() {
            s.recovery.found = found;
            s.recovery.offer = true;
            changed = true;
        }
    }
    let now = Instant::now();
    let mut jobs = Vec::new();
    let r = &mut s.recovery;
    r.tabs.retain(|id, _| s.tabs.iter().any(|t| t.id == *id && t.edit.editor.is_some()));
    for tab in &s.tabs {
        let Some(ed) = &tab.edit.editor else { continue };
        // Never in clear: an encrypted document's edits aren't journaled (journal::allowed).
        if !journal::allowed(&ed.doc) {
            continue;
        }
        let w = r.tabs.entry(tab.id).or_insert_with(|| Watch { written: 0, seen: 0, since: None, first: None, mtime: mtime(&tab.path) });
        let rev = ed.doc.revision();
        if rev == w.written {
            (w.since, w.first) = (None, None);
            continue;
        }
        if rev != w.seen || w.since.is_none() {
            w.seen = rev;
            w.since = Some(now);
            w.first.get_or_insert(now);
        }
        let at = (w.since.unwrap_or(now) + QUIET).min(w.first.unwrap_or(now) + MOST);
        if now >= at {
            jobs.push(if tab.edit.dirty() { Job::Write { dir: dir.clone(), doc: Box::new(ed.doc.clone()), mtime: w.mtime } } else { Job::Remove { dir: dir.clone(), path: tab.path.clone() } });
            (w.written, w.since, w.first) = (rev, None, None);
        } else {
            tx.wake_after(at - now);
        }
    }
    for j in jobs {
        send(s, j);
    }
    changed | finish_restores(s, &dir)
}

/// Restores whose tab has its document now.
fn finish_restores(s: &mut App, dir: &Path) -> bool {
    let mut changed = false;
    let mut i = 0;
    while i < s.recovery.pending.len() {
        let id = s.recovery.pending[i].0;
        match s.tabs.iter().position(|t| t.id == id) {
            Some(t) if s.tabs[t].doc.is_none() && s.tabs[t].error.is_none() => i += 1,
            Some(t) if s.tabs[t].doc.is_some() => {
                let (_, found) = s.recovery.pending.remove(i);
                restore_now(s, t, found, dir);
                changed = true;
            }
            // The document didn't open, or its tab was closed: the journal stays for next time.
            _ => {
                s.recovery.pending.remove(i);
            }
        }
    }
    changed
}

fn restore_now(s: &mut App, i: usize, found: Found, dir: &Path) {
    let path = s.tabs[i].path.clone();
    let name = s.tabs[i].title.clone();
    if s.tabs[i].edit.dirty() {
        s.edit.error = Some(format!("{name} has changes of its own: save or discard them, then restore the others"));
        return;
    }
    let j = &found.journal;
    let mut doc = match j.open(crate::edit::document::password(&path).as_deref()) {
        Ok(d) => d,
        Err(e) => {
            s.edit.error = Some(format!("Can't restore the changes to {name}: {e}"));
            return;
        }
    };
    let (keys, ckeys) = (doc.page_keys(), doc.content_keys());
    let (n, err) = j.replay(&mut doc);
    tracing::info!("restored {n} of {} unsaved change(s) to {}", j.ops.len(), path.display());
    if n == 0 {
        s.edit.error = Some(format!("None of the changes apply to {name} as it is now{}", err.map(|e| format!(" ({e})")).unwrap_or_default()));
        return;
    }
    let rev = doc.revision();
    if !crate::edit::restore(s, i, doc, keys, ckeys) {
        return;
    }
    if let Some(e) = err {
        s.edit.error = Some(format!("Restored {n} of {} changes: the rest don't apply to the file as it is now ({e})", j.ops.len()));
    }
    // Journaled again under the file's own name before the found one goes.
    if let Some(ed) = &s.tabs[i].edit.editor {
        let job = Job::Write { dir: dir.to_path_buf(), doc: Box::new(ed.doc.clone()), mtime: mtime(&path) };
        s.recovery.tabs.insert(s.tabs[i].id, Watch { written: rev, seen: rev, since: None, first: None, mtime: mtime(&path) });
        send(s, job);
    }
    send(s, Job::Delete(found.file));
}

/// Tab `i` was saved to its file: its journal goes and the toolbar says when.
pub fn saved(s: &mut App, i: usize) {
    let Some(tab) = s.tabs.get(i) else { return };
    let (id, path) = (tab.id, tab.path.clone());
    s.recovery.saved.insert(id, local_hhmm());
    s.recovery.failed = None;
    s.recovery.tabs.remove(&id);
    if let Some(dir) = dir(s) {
        send(s, Job::Remove { dir, path });
    }
}

/// Saving tab `i` failed: the file is as it was and the edits stay (journaled); the dialog says
/// so, unless the unsaved-changes question, which shows the error itself, is open.
pub fn save_failed(s: &mut App, i: usize, why: &str) {
    if let Some(tab) = s.tabs.get(i) {
        s.recovery.failed = Some((tab.id, why.to_string()));
    }
}

/// "Couldn't save": why, that nothing was lost, and Save As… to put it somewhere else.
pub fn failed_dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some((id, why)) = &s.recovery.failed else { return };
    if s.edit.closing.is_some() {
        return;
    }
    let Some(tab) = s.tabs.iter().find(|t| t.id == *id) else { return };
    let close = |s: &mut App| s.recovery.failed = None;
    let actions = row()
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .child(rune::el().grow(1.0))
        .child(
            Button::new("Save As…")
                .variant(ButtonVariant::Ghost)
                .on_press_tx(|s: &mut App, tx: &mut Tx| {
                    s.recovery.failed = None;
                    crate::edit::save_as_dialog(s, tx);
                })
                .build(k)
                .key("failed-save-as"),
        )
        .child(Button::new("OK").shortcut("↩").on_press(close).build(k).key("failed-ok"));
    Dialog::new("save-failed", format!("Couldn\u{2019}t save \u{201c}{}\u{201d}", tab.title))
        .description("The file is as it was, and your changes are still here (and kept in case the app closes). Try again, or save a copy somewhere else.")
        .width(460.0)
        .fit()
        .open(true)
        .on_close(close)
        .child(text(why.clone()).font(k.ty.small).color(k.c.text_muted).wrap_anywhere().w_full().px(16.0).key("failed-why"))
        .child(actions)
        .build(k, layer);
}

/// Tab `i`'s changes were discarded (Don't Save): its journal goes.
pub fn discard(s: &mut App, i: usize) {
    let Some(tab) = s.tabs.get(i) else { return };
    let (id, path) = (tab.id, tab.path.clone());
    s.recovery.tabs.remove(&id);
    if let Some(dir) = dir(s) {
        send(s, Job::Remove { dir, path });
    }
}

/// Waits (up to two seconds) for the journals queued so far: before the app quits.
pub fn flush(s: &App) {
    if let Some(tx) = &s.recovery.jobs {
        let (done, wait) = sync_channel(1);
        if tx.send(Job::Flush(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(2));
        }
    }
}

/// "Saved 14:32" in the toolbar, while the tab has nothing unsaved since.
pub fn receipt(s: &App, k: &Kit) -> Option<El> {
    let tab = s.tab()?;
    let at = s.recovery.saved.get(&tab.id).filter(|_| !tab.edit.dirty())?;
    Some(text(format!("Saved {at}")).font(k.ty.small).color(k.c.text_faint).ml(6.0).key("saved-receipt"))
}

fn restore(s: &mut App, idx: usize) {
    if idx >= s.recovery.found.len() {
        return;
    }
    let found = s.recovery.found.remove(idx);
    s.open_path(found.journal.file.path.clone());
    if let Some(t) = s.tabs.iter().find(|t| t.path == found.journal.file.path || std::fs::canonicalize(&found.journal.file.path).is_ok_and(|p| p == t.path)) {
        s.recovery.pending.push((t.id, found));
    }
    s.recovery.offer = !s.recovery.found.is_empty();
}

fn discard_found(s: &mut App, idx: usize) {
    if idx >= s.recovery.found.len() {
        return;
    }
    let found = s.recovery.found.remove(idx);
    tracing::info!("unsaved changes to {} discarded", found.journal.file.path.display());
    send(s, Job::Delete(found.file));
    s.recovery.offer = !s.recovery.found.is_empty();
}

/// "Restore unsaved changes?": one row per document, with what changed since.
pub fn dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !s.recovery.offer || s.recovery.found.is_empty() {
        return;
    }
    let mut rows = col().key("recovery-rows").w_full().px(16.0).pb(16.0).gap(4.0);
    for (i, f) in s.recovery.found.iter().enumerate() {
        let j = &f.journal;
        let name = j.file.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| j.file.path.display().to_string());
        let n = j.ops.len();
        let what = format!("{n} change{} from {}", if n == 1 { "" } else { "s" }, local_hhmm_of(j.written));
        let mut words = col().gap(2.0).grow(1.0).shrink().min_w(0.0).child(text(name).font(k.ty.ui_medium).color(k.c.text_strong).truncate()).child(text(what).font(k.ty.small).color(k.c.text_faint));
        let restore_label = match &f.fit {
            Fit::Same => Some("Restore"),
            Fit::Changed(_) => Some("Restore Anyway"),
            Fit::Missing => None,
        };
        let warning = match &f.fit {
            Fit::Same => None,
            Fit::Changed(_) => Some("The file changed on disk since. Its changes may not fit it now."),
            Fit::Missing => Some("The file isn't there anymore."),
        };
        if let Some(w) = warning {
            words = words.child(text(w).font(k.ty.small).color(k.c.danger.fg).wrap().w_full());
        }
        let mut line = row().key(format!("found-{i}")).w_full().min_h(52.0).py(6.0).gap(8.0).center_y().child(words);
        line = line.child(Button::new("Discard").variant(ButtonVariant::Ghost).on_press(move |s: &mut App| discard_found(s, i)).build(k).key(format!("discard-{i}")));
        if let Some(label) = restore_label {
            line = line.child(Button::new(label).variant(if matches!(f.fit, Fit::Same) { ButtonVariant::Neutral } else { ButtonVariant::Outline }).on_press(move |s: &mut App| restore(s, i)).build(k).key(format!("restore-{i}")));
        }
        rows = rows.child(line);
    }
    Dialog::new("recovery", "Restore unsaved changes?")
        .description(format!("{} closed before these changes were saved. Restoring opens them unsaved, to review, undo or save; the files aren't touched until you save.", crate::brand::NAME))
        .width(500.0)
        .fit()
        .open(true)
        .on_close(|s: &mut App| s.recovery.offer = false)
        .child(rows)
        .build(k, layer);
}

fn local_hhmm() -> String {
    local_hhmm_of(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

/// `14:32`, local time, from seconds since 1970.
fn local_hhmm_of(secs: u64) -> String {
    #[cfg(unix)]
    {
        let t = secs as libc::time_t;
        // SAFETY: localtime_r writes only into `tm`.
        #[allow(unsafe_code)]
        let tm = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&t, &mut tm);
            tm
        };
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
        let ft = (secs + 11_644_473_600) * 10_000_000;
        let ft = FILETIME { dwLowDateTime: ft as u32, dwHighDateTime: (ft >> 32) as u32 };
        // SAFETY: the structures are plain data the calls fill in.
        #[allow(unsafe_code)]
        unsafe {
            let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
            if FileTimeToSystemTime(&ft, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0 {
                return format!("{:02}:{:02}", local.wHour, local.wMinute);
            }
        }
        format!("{:02}:{:02}", secs / 3600 % 24, secs / 60 % 60)
    }
    #[cfg(not(any(unix, windows)))]
    {
        format!("{:02}:{:02}", secs / 3600 % 24, secs / 60 % 60)
    }
}
