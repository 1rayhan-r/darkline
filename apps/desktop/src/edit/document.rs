//! Document-wide edits: Compress, Encrypt (and Change Password, Remove Password), Properties,
//! and the password an encrypted file opens with. Each asks in a rune-kit `Dialog`. Compressing
//! and passwords write the file (always a rewrite, per the save policy); properties are an edit,
//! undone with the others and saved with ⌘S.

use crate::app::App;
use reader_core::Document;
use reader_ops::edit::{self, EditDoc, EncryptOptions, Method, Metadata, Op, SaveMode, SaveOptions};
use rune::{El, FileDialogOptions, TextEdit, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Field, Kit, SegmentedControl, TextInput};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Compress,
    /// Encrypt, or with a password already, Change Password.
    Encrypt,
    RemovePassword,
    Properties,
}

/// A compressed copy written beside the file, waiting for Compress or Save As.
pub struct Compressed {
    temp: PathBuf,
    pub size: u64,
    pub images: usize,
}

/// Removed when dropped: cancelled, replaced, or the app quitting with the dialog open.
impl Drop for Compressed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.temp);
    }
}

#[derive(Default)]
pub struct State {
    pub open: Option<Which>,
    /// Compress: 0 lossless, 1 images to 150 dpi, 2 images to 72 dpi.
    pub level: usize,
    job: u64,
    rx: Option<Receiver<(u64, Result<Compressed, String>)>>,
    pub result: Option<Result<Compressed, String>>,
    pub pw: TextEdit,
    pub pw2: TextEdit,
    /// Properties: title, author, subject, keywords as typed, and as they were.
    pub fields: [TextEdit; 4],
    before: [String; 4],
    meta: Option<Metadata>,
    pub error: Option<String>,
    /// Password asked for a tab: typed, and the tabs whose last try failed.
    pub ask: TextEdit,
    tried: HashSet<u64>,
    /// The tab whose password prompt has had its field focused.
    asked: Option<u64>,
}

// ---- Passwords ----

/// The passwords files were opened with this session, in memory only.
static PASSWORDS: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);

pub fn password(path: &Path) -> Option<String> {
    PASSWORDS.lock().unwrap().as_ref().and_then(|m| m.get(path).cloned())
}

fn set_password(path: &Path, pw: Option<String>) {
    let mut m = PASSWORDS.lock().unwrap();
    let m = m.get_or_insert_with(HashMap::new);
    match pw {
        Some(p) => m.insert(path.to_path_buf(), p),
        None => m.remove(path),
    };
}

/// AES-256 with `pw` for opening it and lifting restrictions, everything allowed.
pub fn encryption(pw: &str) -> EncryptOptions {
    EncryptOptions {
        user_password: pw.into(),
        owner_password: pw.into(),
        method: Method::Aes256,
        print: true,
        print_high_quality: true,
        modify: true,
        copy: true,
        annotate: true,
        fill_forms: true,
        accessibility: true,
        assemble: true,
        encrypt_metadata: true,
    }
}

/// How a save of `doc` (read from `path`) keeps it encrypted: with the password it was opened with.
pub fn keep_encrypted(doc: &EditDoc, path: &Path, o: &mut SaveOptions) {
    if doc.source(0).trailer.encrypted
        && let Some(pw) = password(path)
    {
        o.encrypt = Some(encryption(&pw));
    }
}

pub fn needs_password(error: &str) -> bool {
    error.contains("password-protected")
}

fn encrypted(s: &App) -> bool {
    s.tab().is_some_and(|t| {
        t.edit.editor.as_ref().map_or_else(|| password(&t.path).is_some(), |e| e.doc.source(0).trailer.encrypted)
    })
}

// ---- Menus ----

/// The page menu's document items (the menu bar's File items name the same).
pub fn menu_items(s: &App, menu: rune::PopupMenu) -> rune::PopupMenu {
    use rune::PopupItem;
    let menu = menu.separator().item(PopupItem::new("stamp", "Stamp…")).item(PopupItem::new("number", "Number Pages…")).separator().item(PopupItem::new("properties", "Properties…")).item(PopupItem::new("compress", "Compress…"));
    if encrypted(s) { menu.item(PopupItem::new("encrypt", "Change Password…")).item(PopupItem::new("decrypt", "Remove Password…")) } else { menu.item(PopupItem::new("encrypt", "Encrypt…")) }
}

/// A document item picked from a menu.
pub fn pick(s: &mut App, id: &str, tx: &mut Tx) {
    match id {
        "stamp" => super::stamps::open(s, super::stamps::Kind::Stamp),
        "number" => super::stamps::open(s, super::stamps::Kind::Number),
        "properties" => open(s, Which::Properties, tx),
        "compress" => open(s, Which::Compress, tx),
        "encrypt" => open(s, Which::Encrypt, tx),
        "decrypt" => open(s, Which::RemovePassword, tx),
        _ => {}
    }
}

pub fn open(s: &mut App, which: Which, tx: &mut Tx) {
    if s.tab().is_none_or(|t| t.doc.is_none()) || super::editor(s).is_none() {
        return;
    }
    if which == Which::RemovePassword && !encrypted(s) {
        return;
    }
    close(s);
    s.popup = None;
    let st = &mut s.edit.dc;
    st.open = Some(which);
    st.error = None;
    match which {
        Which::Compress => start_compress(s),
        Which::Encrypt => {
            st.pw = TextEdit::new("");
            st.pw2 = TextEdit::new("");
            tx.focus_when_shown("doc-pw", false);
        }
        Which::Properties => {
            let Some(ed) = super::editor(s) else { return };
            let m = edit::get_metadata(&ed.doc, false);
            let v = [m.title.clone(), m.author.clone(), m.subject.clone(), m.keywords.clone()].map(Option::unwrap_or_default);
            s.edit.dc.fields = v.clone().map(TextEdit::new);
            s.edit.dc.before = v;
            s.edit.dc.meta = Some(m);
            tx.focus_when_shown("doc-title", false);
        }
        Which::RemovePassword => {}
    }
}

fn close(s: &mut App) {
    let st = &mut s.edit.dc;
    st.open = None;
    st.job += 1;
    st.result = None;
    st.pw = TextEdit::new("");
    st.pw2 = TextEdit::new("");
}

// ---- Compress ----

const LEVELS: [&str; 3] = ["Lossless", "Balanced", "Smallest"];

fn start_compress(s: &mut App) {
    let level = s.edit.dc.level;
    let Some(tab) = s.tab() else { return };
    let path = tab.path.clone();
    let pw = password(&path);
    let Some(ed) = super::editor(s) else { return };
    let doc = ed.doc.clone();
    let st = &mut s.edit.dc;
    st.job += 1;
    st.result = None;
    let job = st.job;
    let (tx, rx) = channel();
    st.rx = Some(rx);
    std::thread::Builder::new()
        .name("compress".into())
        .spawn(move || {
            let r = compress(doc, &path, pw.as_deref(), level, job);
            let _ = tx.send((job, r));
            crate::boot::wake();
        })
        .expect("spawn compress");
}

/// Write `doc` compressed to a file beside `path`, checked to open with every page.
fn compress(mut doc: EditDoc, path: &Path, pw: Option<&str>, level: usize, job: u64) -> Result<Compressed, String> {
    let mut images = 0;
    if level > 0 {
        let (dpi, quality) = if level == 1 { (150.0, 75) } else { (72.0, 60) };
        let bytes = doc.source(0).bytes.clone();
        let insp = reader_ops::inspect::Inspector::open(bytes.clone(), pw).map_err(|e| e.to_string())?;
        images = edit::compress::recompress_images(&insp, &bytes, &mut doc, dpi, quality, 0).map_err(|e| e.to_string())?.0;
    }
    let mut o = edit::compress::options();
    keep_encrypted(&doc, path, &mut o);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = path.with_file_name(format!(".{name}.compress-{}-{job}.pdf", std::process::id()));
    let report = doc.save(&temp, false, &o).map_err(|e| e.to_string())?;
    match Document::open_with_password(&temp, pw) {
        Ok(d) if d.page_count() == doc.page_count() => Ok(Compressed { temp, size: report.bytes, images }),
        r => {
            let _ = std::fs::remove_file(&temp);
            Err(match r {
                Ok(d) => format!("the result has {} pages instead of {}", d.page_count(), doc.page_count()),
                Err(e) => format!("the result doesn't open ({e})"),
            })
        }
    }
}

/// Results from the compress worker. True when the dialog changed.
pub fn poll(s: &mut App) -> bool {
    let st = &mut s.edit.dc;
    let Some(rx) = &st.rx else { return false };
    let mut changed = false;
    while let Ok((job, r)) = rx.try_recv() {
        // A stale copy is dropped, and so removed, here.
        if job == st.job && st.open == Some(Which::Compress) {
            st.result = Some(r);
            changed = true;
        }
    }
    changed
}

fn finish_compress(s: &mut App, to: Option<PathBuf>) {
    let i = s.active;
    let Some(path) = s.tab().map(|t| t.path.clone()) else { return };
    let Some(Ok(c)) = s.edit.dc.result.take() else { return };
    let dest = to.unwrap_or_else(|| path.clone());
    let moved = std::fs::rename(&c.temp, &dest).or_else(|_| std::fs::copy(&c.temp, &dest).map(|_| ()));
    let (size, images) = (c.size, c.images);
    drop(c);
    if let Err(e) = moved {
        s.edit.error = Some(format!("Can't write {}: {e}", dest.display()));
        return;
    }
    if s.trace {
        eprintln!("trace: {:>7.1} ms compressed {} to {} bytes ({} images)", crate::app::process_ms(), dest.display(), size, images);
    }
    if dest != path
        && let Some(pw) = password(&path)
    {
        set_password(&dest, Some(pw));
    }
    close(s);
    super::reopen(s, i, dest);
}

fn compress_as(s: &mut App, tx: &mut Tx) {
    let name = s.tab().map(|t| t.title.clone()).unwrap_or_default();
    let options = FileDialogOptions { title: "Save Compressed Copy".into(), file_name: Some(name), ..Default::default() }.filter("PDF", &["pdf"]);
    tx.save_file(options, |s: &mut App, result, _tx| {
        if let Ok(Some(path)) = result {
            finish_compress(s, Some(path));
        }
    });
}

pub fn size_text(n: u64) -> String {
    match n {
        n if n >= 1 << 20 => format!("{:.1} MB", n as f64 / (1 << 20) as f64),
        n if n >= 1 << 10 => format!("{} KB", (n as f64 / 1024.0).round()),
        n => format!("{n} bytes"),
    }
}

fn compress_dialog(s: &App, k: &Kit, d: Dialog) -> Dialog {
    let st = &s.edit.dc;
    let before = s.tab().and_then(|t| std::fs::metadata(&t.path).ok()).map_or(0, |m| m.len());
    let what = [
        "Streams are packed and recompressed; the pages look exactly the same.",
        "Also: images finer than 150 dpi are scaled down and saved as JPEG, good for reading and printing.",
        "Also: images finer than 72 dpi are scaled down and saved as JPEG at lower quality, for the screen.",
    ][st.level];
    let pick = SegmentedControl::new(&LEVELS, Some(st.level)).width(Some(392.0)).label("Compression").on_pick(|s: &mut App, i, _tx: &mut Tx| {
        if s.edit.dc.level != i {
            s.edit.dc.level = i;
            start_compress(s);
        }
    });
    let (outcome, ready) = match &st.result {
        None => ("Working out the size…".to_string(), false),
        Some(Err(e)) => (format!("Can't compress: {e}"), false),
        Some(Ok(c)) if c.size >= before => (format!("{} now; compressing wouldn't make it smaller.", size_text(before)), false),
        Some(Ok(c)) => {
            let pct = 100.0 - c.size as f64 * 100.0 / before.max(1) as f64;
            (format!("{} → {}, {pct:.0}% smaller", size_text(before), size_text(c.size)), true)
        }
    };
    let mut body = col().w_full().px(16.0).gap(10.0).child(pick.build(k).key("compress-level")).child(text(what).font(k.ty.small).color(k.c.text_muted).wrap().w_full());
    body = body.child(text(outcome).font(k.ty.ui_medium).color(if ready { k.c.text_base } else { k.c.text_muted }).wrap().w_full().key("compress-size"));
    if s.tab().is_some_and(|t| t.edit.dirty()) {
        body = body.child(text("Your unsaved changes are saved with it.").font(k.ty.small).color(k.c.text_muted).wrap().w_full());
    }
    let actions = actions(k)
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(close).build(k).key("doc-cancel"))
        .child(Button::new("Save As…").variant(ButtonVariant::Outline).disabled(!ready).on_press_tx(compress_as).build(k).key("compress-as"))
        .child(Button::new("Compress").disabled(!ready).on_press(|s: &mut App| finish_compress(s, None)).build(k).key("compress-ok"));
    d.child(body).child(actions)
}

// ---- Passwords: encrypt, change, remove ----

fn write_protected(s: &mut App, pw: Option<String>) {
    let i = s.active;
    let Some(path) = s.tab().map(|t| t.path.clone()) else { return };
    super::forms::commit(s);
    let Some(ed) = super::editor(s) else { return };
    let o = SaveOptions { mode: SaveMode::Rewrite, encrypt: pw.as_deref().map(encryption), ..Default::default() };
    let t0 = std::time::Instant::now();
    let r = ed.doc.save(&path, true, &o).map_err(|e| e.to_string()).and_then(|_| Document::open_with_password(&path, pw.as_deref()).map_err(|e| format!("the result doesn't open ({e})")));
    match r {
        Ok(_) => {
            if s.trace {
                eprintln!("trace: {:>7.1} ms saved {} ({}) in {:.1} ms", crate::app::process_ms(), path.display(), if pw.is_some() { "encrypted" } else { "password removed" }, t0.elapsed().as_secs_f32() * 1000.0);
            }
            set_password(&path, pw);
            close(s);
            super::reopen(s, i, path);
        }
        Err(e) => s.edit.dc.error = Some(format!("Not saved: {e}")),
    }
}

fn encrypt(s: &mut App) {
    let (a, b) = (s.edit.dc.pw.text.clone(), s.edit.dc.pw2.text.clone());
    if a.is_empty() {
        s.edit.dc.error = Some("Type a password.".into());
    } else if a != b {
        s.edit.dc.error = Some("The passwords don't match.".into());
    } else {
        write_protected(s, Some(a));
    }
}

fn secure(edit: &TextEdit, key: &str, label: &str, pick: fn(&mut App) -> &mut TextEdit, k: &Kit) -> El {
    TextInput::new(edit).secure().label(label).width(None).on_edit(pick).on_change(|s: &mut App, _tx: &mut Tx| s.edit.dc.error = None).on_submit(|s: &mut App, _tx: &mut Tx| encrypt(s)).build(k).key(key.to_string())
}

fn encrypt_dialog(s: &App, k: &Kit, d: Dialog) -> Dialog {
    let st = &s.edit.dc;
    let mut body = col()
        .w_full()
        .px(16.0)
        .gap(12.0)
        .child(Field::new().label("Password").control(secure(&st.pw, "doc-pw", "Password", |s| &mut s.edit.dc.pw, k)).build(k))
        .child(Field::new().label("Verify").control(secure(&st.pw2, "doc-pw2", "Verify", |s| &mut s.edit.dc.pw2, k)).build(k));
    if let Some(e) = &st.error {
        body = body.child(text(e.clone()).font(k.ty.small).color(k.c.text_base).wrap().w_full().key("doc-error"));
    }
    let label = if encrypted(s) { "Change Password" } else { "Encrypt" };
    let actions = actions(k)
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(close).build(k).key("doc-cancel"))
        .child(Button::new(label).on_press(encrypt).build(k).key("encrypt-ok"));
    d.child(body).child(actions)
}

fn remove_dialog(s: &App, k: &Kit, mut d: Dialog) -> Dialog {
    if let Some(e) = &s.edit.dc.error {
        d = d.child(text(e.clone()).font(k.ty.small).color(k.c.text_base).wrap().w_full().px(16.0).key("doc-error"));
    }
    let actions = actions(k)
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(close).build(k).key("doc-cancel"))
        .child(Button::new("Remove Password").on_press(|s: &mut App| write_protected(s, None)).build(k).key("decrypt-ok"));
    d.child(actions)
}

// ---- Properties ----

const FIELDS: [(&str, &str); 4] = [("Title", "title"), ("Author", "author"), ("Subject", "subject"), ("Keywords", "keywords")];

fn apply_properties(s: &mut App) {
    let st = &s.edit.dc;
    let mut changes: Vec<(String, Option<String>)> = Vec::new();
    for (i, (_, key)) in FIELDS.iter().enumerate() {
        let v = st.fields[i].text.trim().to_string();
        if v != st.before[i] {
            changes.push((key.to_string(), (!v.is_empty()).then_some(v)));
        }
    }
    if !changes.is_empty() {
        changes.push(("modification_date".into(), Some("now".into())));
        super::apply(s, Op::SetMetadata { changes, clear: false, strip_xmp: false });
    }
    close(s);
}

/// An ISO 8601 date as people read it: "1 May 2024, 12:00 UTC".
fn date_text(iso: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (date, time) = iso.split_once('T').unwrap_or((iso, ""));
    let parts: Vec<&str> = date.split('-').collect();
    let (Some(y), Some(m), Some(d)) = (parts.first(), parts.get(1).and_then(|m| m.parse::<usize>().ok()), parts.get(2).and_then(|d| d.parse::<u32>().ok())) else { return iso.into() };
    let mut out = format!("{d} {} {y}", MONTHS.get(m.wrapping_sub(1)).unwrap_or(&"?"));
    if time.len() >= 5 {
        let zone = &time[time.find(['Z', '+', '-']).unwrap_or(time.len())..];
        out.push_str(&format!(", {}{}", &time[..5], if zone == "Z" { " UTC".to_string() } else if zone.is_empty() { String::new() } else { format!(" {zone}") }));
    }
    out
}

fn properties_dialog(s: &App, k: &Kit, d: Dialog) -> Dialog {
    let st = &s.edit.dc;
    let mut body = col().w_full().px(16.0).gap(12.0);
    for (i, (label, key)) in FIELDS.iter().enumerate() {
        let pick: fn(&mut App) -> &mut TextEdit = match i {
            0 => |s| &mut s.edit.dc.fields[0],
            1 => |s| &mut s.edit.dc.fields[1],
            2 => |s| &mut s.edit.dc.fields[2],
            _ => |s| &mut s.edit.dc.fields[3],
        };
        let input = TextInput::new(&st.fields[i]).label(*label).width(None).on_edit(pick).on_submit(|s: &mut App, _tx: &mut Tx| apply_properties(s)).build(k).key(format!("doc-{key}"));
        body = body.child(Field::new().label(*label).control(input).build(k));
    }
    // What the file says about itself, not edited here.
    let m = st.meta.clone().unwrap_or_default();
    let tab = s.tab();
    let mut facts: Vec<(&str, String)> = Vec::new();
    if let Some(v) = m.creator.filter(|v| !v.is_empty()) {
        facts.push(("Application", v));
    }
    if let Some(v) = m.producer.filter(|v| !v.is_empty()) {
        facts.push(("Producer", v));
    }
    if let Some(v) = m.creation_date {
        facts.push(("Created", date_text(&v)));
    }
    if let Some(v) = m.modification_date {
        facts.push(("Modified", date_text(&v)));
    }
    if let Some(doc) = tab.and_then(|t| t.doc.as_ref()) {
        facts.push(("Pages", doc.page_count().to_string()));
        facts.push(("PDF version", doc.info().pdf_version));
    }
    if let Some(m) = tab.and_then(|t| std::fs::metadata(&t.path).ok()) {
        facts.push(("Size", size_text(m.len())));
    }
    facts.push(("Password", if encrypted(s) { "Yes (AES)".into() } else { "None".into() }));
    let mut grid = col().w_full().gap(4.0).pt(4.0).key("doc-facts");
    for (label, value) in facts {
        grid = grid.child(row().w_full().gap(12.0).child(text(label).font(k.ty.small).color(k.c.text_muted).w(96.0)).child(text(value).font(k.ty.small).color(k.c.text_base).wrap().grow(1.0).min_w(0.0)));
    }
    body = body.child(grid);
    let changed = (0..4).any(|i| st.fields[i].text.trim() != st.before[i]);
    let actions = actions(k)
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(close).build(k).key("doc-cancel"))
        .child(Button::new("Apply").disabled(!changed).on_press(apply_properties).build(k).key("properties-ok"));
    d.child(body).child(actions)
}

// ---- Asking for a password ----

fn try_password(s: &mut App) {
    let Some(tab) = s.tab_mut() else { return };
    let (id, path) = (tab.id, tab.path.clone());
    let pw = s.edit.dc.ask.text.clone();
    s.edit.dc.ask = TextEdit::new("");
    s.edit.dc.asked = None;
    set_password(&path, Some(pw));
    s.edit.dc.tried.insert(id);
    if let Some(tab) = s.tab_mut() {
        tab.error = None;
    }
    s.start_open(id, path);
}

/// Put the typing in the password field as the prompt comes up (and again after a wrong
/// password), so the password can be typed without clicking the field first.
pub fn focus_password(s: &mut App, tx: &mut Tx) {
    let Some(tab) = s.tab() else { return };
    if tab.error.as_deref().is_some_and(needs_password) && s.edit.dc.asked != Some(tab.id) {
        s.edit.dc.asked = Some(tab.id);
        tx.focus_when_shown("open-pw", false);
    }
}

fn password_dialog(s: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(tab) = s.tab() else { return };
    if !tab.error.as_deref().is_some_and(needs_password) {
        return;
    }
    let input = TextInput::new(&s.edit.dc.ask).secure().label("Password").width(None).on_edit(|s: &mut App| &mut s.edit.dc.ask).on_submit(|s: &mut App, _tx: &mut Tx| try_password(s)).build(k).key("open-pw");
    let mut body = col().w_full().px(16.0).gap(8.0).child(Field::new().label("Password").control(input).build(k));
    if s.edit.dc.tried.contains(&tab.id) {
        body = body.child(text("That password isn't right.").font(k.ty.small).color(k.c.text_base).key("open-pw-wrong"));
    }
    let actions = actions(k)
        .child(Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|s: &mut App| s.close_tab(s.active)).build(k).key("open-pw-cancel"))
        .child(Button::new("Open").on_press(try_password).build(k).key("open-pw-ok"));
    Dialog::new("open-password", format!("“{}” is password-protected", tab.title))
        .description("Type its password to open it.")
        .width(400.0)
        .fit()
        .open(true)
        .on_close(|s: &mut App| s.close_tab(s.active))
        .child(body)
        .child(actions)
        .build(k, layer);
}

// ---- The dialogs ----

fn actions(_k: &Kit) -> El {
    row().w_full().padding(16.0).gap(8.0).justify_end()
}

pub fn layers(s: &App, k: &Kit, layer: &mut Vec<El>) {
    password_dialog(s, k, layer);
    let Some(which) = s.edit.dc.open else { return };
    let name = s.tab().map(|t| t.title.clone()).unwrap_or_default();
    let d = |title: String, desc: &str| Dialog::new("document", title).description(desc.to_string()).width(440.0).fit().open(true).on_close(close);
    let d = match which {
        Which::Compress => compress_dialog(s, k, d(format!("Compress “{name}”"), "A smaller copy, checked to open with every page.")),
        Which::Encrypt if encrypted(s) => encrypt_dialog(s, k, d("Change Password".into(), &format!("“{name}” will need the new password to open."))),
        Which::Encrypt => encrypt_dialog(s, k, d(format!("Encrypt “{name}”"), "Anyone who opens it will need the password (AES-256). A forgotten password can't be recovered.")),
        Which::RemovePassword => remove_dialog(s, k, d(format!("Remove the password from “{name}”?"), "Anyone will be able to open it.")),
        Which::Properties => properties_dialog(s, k, d("Properties".into(), &name)),
    };
    d.build(k, layer);
}
