//! Files held in memory (without the `fs` feature: the browser). A file the person picks or drops
//! is read whole and kept under `/NAME`, a path that stands for it everywhere a path does; a save
//! replaces what's kept and goes out through the handle the browser's save picker gave, or as a
//! download.

use crate::app::App;
use reader_core::{Document, Error, ErrorKind, Result};
use reader_ops::Bytes;
use reader_ops::edit::{EditDoc, SaveOptions, SaveReport};
use rune::{El, FileDialogOptions, FileHandle, Tx};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Where a save goes: a handle from the browser's save picker.
pub type Target = FileHandle;

#[derive(Default)]
struct Held {
    files: HashMap<PathBuf, Arc<Vec<u8>>>,
    /// Where each file's saves go (Save As); a download otherwise.
    targets: HashMap<PathBuf, FileHandle>,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Held) -> R) -> R {
    f(HELD.lock().unwrap().get_or_insert_with(Held::default))
}

type Then = Box<dyn FnOnce(&mut App, Vec<PathBuf>, &mut Tx)>;

thread_local! {
    /// Files read, waiting for `poll` to hand them to whoever asked (the UI thread's own).
    static ARRIVED: RefCell<Vec<(Vec<(String, Vec<u8>)>, Then)>> = const { RefCell::new(Vec::new()) };
}

fn not_held(path: &Path) -> Error {
    Error::new(ErrorKind::Io, format!("{}: not open in this page", path.display()))
}

fn get(path: &Path) -> Result<Arc<Vec<u8>>> {
    with(|h| h.files.get(path).cloned()).ok_or_else(|| not_held(path))
}

/// Keep `bytes` as a file named `name`; the path that stands for it.
pub fn hold(name: &str, bytes: Vec<u8>) -> PathBuf {
    let path = PathBuf::from(format!("/{name}"));
    with(|h| h.files.insert(path.clone(), Arc::new(bytes)));
    path
}

pub fn bytes(path: &Path) -> Result<Bytes> {
    Ok(Bytes::Owned(get(path)?.as_ref().clone()))
}

pub fn open_document(path: &Path, password: Option<&str>) -> Result<Document> {
    Document::from_bytes(get(path)?.as_ref().clone(), password)
}

/// The document written whole into memory, read back (it parses, with the password it's saved
/// under) and kept under `path`, then handed out: to the handle saves of it go to, else as a
/// download.
pub fn save_doc(doc: &EditDoc, path: &Path, _in_place: bool, o: &SaveOptions) -> Result<SaveReport> {
    let mut out = Vec::new();
    let report = doc.save_to(&mut out, o)?;
    Document::from_bytes(out.clone(), o.encrypt.as_ref().map(|e| e.user_password.as_str()))?;
    deliver(path, &out);
    with(|h| h.files.insert(path.to_path_buf(), Arc::new(out)));
    Ok(report)
}

/// A name beside `path` for a save that's checked before it replaces it.
pub fn temp_beside(path: &Path, tag: &str) -> PathBuf {
    PathBuf::from(format!("{}.{tag}", path.display()))
}

pub fn replace(from: &Path, to: &Path) -> std::io::Result<()> {
    with(|h| match h.files.remove(from) {
        Some(b) => {
            h.files.insert(to.to_path_buf(), b);
            Ok(())
        }
        None => Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{}", from.display()))),
    })
}

pub fn remove(path: &Path) {
    with(|h| h.files.remove(path));
}

/// Hands `bytes` out through the place saves of `path` go (`has_place`; Save asks for one
/// first when there's none).
fn deliver(path: &Path, bytes: &[u8]) {
    match with(|h| h.targets.get(path).cloned()) {
        Some(t) => write_async(t, bytes.to_vec()),
        None => tracing::warn!("{}: saved in the page, with nowhere to write it", path.display()),
    }
}

/// Whether saves of `path` have somewhere to go: a file the browser's save picker gave. A file
/// that was opened has none (the browser lends it to read only), so its first Save asks where.
pub fn has_place(path: &Path) -> bool {
    with(|h| h.targets.contains_key(path))
}

/// `bytes` written to `target` (in the background: the browser's writes are asynchronous).
pub fn write(target: &Target, bytes: &[u8]) -> std::result::Result<(), String> {
    write_async(target.clone(), bytes.to_vec());
    Ok(())
}

/// The browser's writes are asynchronous: this one finishes on the page's microtask queue (a
/// download, where the browser has no save picker). Natively, where a build without `fs` is
/// only made to check it, at once.
fn write_async(target: FileHandle, bytes: Vec<u8>) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(e) = target.write(&bytes).await {
            tracing::warn!("can't write {}: {e}", target.name());
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    if let Err(e) = target.write_bytes(&bytes) {
        tracing::warn!("can't write {}: {e}", target.name());
    }
}

/// How the target is named in messages.
pub fn name(target: &Target) -> String {
    target.name().to_string()
}

/// The path that stands for the file `target` names; its saves go to `target` from now on.
pub fn path_of(target: &Target) -> PathBuf {
    let path = PathBuf::from(format!("/{}", target.name()));
    with(|h| h.targets.insert(path.clone(), target.clone()));
    path
}

/// The browser's save picker (a download where it has none); `then` with the handle.
pub fn ask_save(tx: &mut Tx, options: FileDialogOptions, then: impl FnOnce(&mut App, Target, &mut Tx) + 'static) {
    tx.pick_save_file(options, move |s: &mut App, result, tx| {
        if let Ok(Some(h)) = result {
            then(s, h, tx);
        }
    });
}

/// The browser's file picker; `then` with the files once they're read.
pub fn ask_open(tx: &mut Tx, options: FileDialogOptions, then: impl FnOnce(&mut App, Vec<PathBuf>, &mut Tx) + 'static) {
    tx.pick_files(options, move |_s: &mut App, result, _tx| {
        if let Ok(Some(handles)) = result {
            read_all(handles, Box::new(then));
        }
    });
}

/// PDFs dropped on the window: opened, as from the file picker.
pub fn drop_target(root: El) -> El {
    root.on_drop_file_handles(|_s: &mut App, files: &[FileHandle], _tx: &mut Tx| {
        let pdfs: Vec<FileHandle> = files.iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))).cloned().collect();
        read_all(pdfs, Box::new(|s: &mut App, paths: Vec<PathBuf>, _tx: &mut Tx| paths.into_iter().for_each(|p| s.open_path(p))));
    })
}

/// The files read, then handed over at the next `poll`. In a browser the reads are
/// asynchronous (the page's microtask queue); natively, at once.
fn read_all(handles: Vec<FileHandle>, then: Then) {
    if handles.is_empty() {
        return;
    }
    let arrived = |files: Vec<(String, Vec<u8>)>| {
        ARRIVED.with(|a| a.borrow_mut().push((files, then)));
        crate::ocr::wake();
    };
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(async move {
        let mut files = Vec::new();
        for h in handles {
            match h.read().await {
                Ok(b) => files.push((h.name().to_string(), b)),
                Err(e) => tracing::warn!("can't read {}: {e}", h.name()),
            }
        }
        arrived(files);
    });
    #[cfg(not(target_arch = "wasm32"))]
    arrived(handles.iter().filter_map(|h| h.read_bytes().ok().map(|b| (h.name().to_string(), b))).collect());
}

/// Files read since the last frame, kept and handed to whoever asked. True when any came.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let arrived = ARRIVED.with(|a| std::mem::take(&mut *a.borrow_mut()));
    let any = !arrived.is_empty();
    for (files, then) in arrived {
        let paths = files.into_iter().map(|(name, b)| hold(&name, b)).collect();
        then(s, paths, tx);
    }
    any
}
