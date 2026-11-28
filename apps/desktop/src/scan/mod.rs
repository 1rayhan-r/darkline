//! Scanning into a document: the scan row. File ▸ New from Scanner… and Insert from Scanner…
//! (Edit, the thumbnails' menu, a tool) open it in the slot Crop and Markup use; pages land in the
//! document as they come off the scanner, each journaled before it shows (recovery.rs), and a
//! run is one undo step. The scanner side is `work`'s (reader-scan); nothing here runs until the
//! row first opens.
//!
//! A run inserts each page as it comes (`Op::InsertScans`, or a source of its own spliced in once
//! the page list was rearranged) and joins them into one step (`Editor::join`). Blank pages
//! wait to be restored; back sides scanned after a one-sided run slot in after their fronts (last
//! sheet first); Rescan Page replaces a page with the next one scanned. Text is recognised behind
//! the scanner and laid over the pages when the document is saved, which waits for it.

mod work;

use crate::app::App;
use reader_i18n::t;
use reader_ops::Bytes;
use reader_ops::edit::{self, LayerWord, Op, Pick, SaveOptions, ScanPage};
use reader_scan::process::{ColourChoice, Options};
use reader_scan::{Capabilities, ColourMode, DeviceId, DeviceInfo, ErrorKind, Feeder, Scanners, Settings, Side, Size, Source, State as Power};
use rune::{El, Icon, TextEdit, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, IconButton, IconButtonVariant, Kit, Placement, Popover, SegmentedControl, Select, Switch, TextInput};
use rune_theme_opencode::icons as ic;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use work::{Cmd, Msg, Reader, Worker};

/// A scanner, lid open (the theme has none).
pub static SCANNER: Icon = Icon {
    name: "scanner",
    view: 16.0,
    body: r#"<rect x="1.5" y="8.5" width="13" height="5" rx="1.2" fill="none" stroke="currentColor"/><path d="M2.5 8.5L12.5 3.5" fill="none" stroke="currentColor" stroke-linecap="round"/><path d="M4 11H8" fill="none" stroke="currentColor" stroke-linecap="round"/>"#,
};

/// How often the row asks an idle scanner how it is (paper in, paper out).
const STATUS_EVERY: Duration = Duration::from_millis(2500);

/// What stops a run or keeps one from starting, in the row's words.
#[derive(Clone, Debug, PartialEq)]
enum Problem {
    Jam,
    DoubleFeed,
    CoverOpen,
    NoPaper,
    /// Another session holds the scanner (the CLI's, an agent's), named.
    InUse(String),
    /// The scanner is busy (another computer).
    Busy,
    Offline,
    Failed(String),
    /// Back sides that don't pair with the fronts.
    Count(usize, usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Paper {
    #[default]
    Auto,
    A4,
    Letter,
    Legal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Tone {
    #[default]
    Auto,
    Colour,
    Grey,
    BlackAndWhite,
}

/// A scanner's settings, remembered for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Remembered {
    duplex: bool,
    colour: Tone,
    dpi: u32,
    paper: Paper,
    straighten: bool,
    upright: bool,
    blank: bool,
    text: bool,
    keep: bool,
}

impl Default for Remembered {
    fn default() -> Self {
        Self { duplex: true, colour: Tone::Auto, dpi: 300, paper: Paper::Auto, straighten: true, upright: true, blank: true, text: true, keep: false }
    }
}

/// What the scan row keeps between launches (prefs, under `scan`): the last scanner, scanners
/// added by address, and each scanner's settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    last: Option<(String, String)>,
    addresses: Vec<String>,
    scanners: HashMap<String, Remembered>,
}

const PREFS: &str = "scan";

fn load() -> Memory {
    if cfg!(test) {
        return Memory::default();
    }
    rune::prefs::Prefs::open(crate::brand::BUNDLE_ID).get(PREFS).unwrap_or_default()
}

fn remember(m: &Memory) {
    if !cfg!(test) {
        let _ = rune::prefs::Prefs::open(crate::brand::BUNDLE_ID).set(PREFS, m);
    }
}

/// A scanned page waiting for its document to open (a new scan's first pages).
struct Waiting {
    page: ScanPage,
    side: Side,
    /// The sheet it came off, counted through the row's session.
    sheet: u32,
}

/// A blank page left out, until it's put back or the notice closes.
struct Blank {
    page: ScanPage,
    tab: u64,
    /// The page it came after, by key.
    after: Option<u64>,
}

/// A run under way.
struct Run {
    /// A one-sided feeder run, whose fronts can have their backs scanned next.
    simplex_feeder: bool,
    /// Back sides: the fronts' keys, in order, and the backs that came so far (front index, key).
    backs: Option<Vec<u64>>,
    got: Vec<(usize, u64)>,
    /// The fronts this run put in, by key.
    fronts: Vec<u64>,
    /// Sides handed over so far (scanned, kept or left out blank).
    sides: u32,
}

/// After a back-sides run: the fronts, each back with its front's index, and whether the backs
/// came last sheet first.
type Backs = (Vec<u64>, Vec<(usize, u64)>, bool);

#[derive(Default)]
pub struct Scan {
    pub open: bool,
    /// Where pages go: a tab (its id), or a new document until the first page makes one.
    tab: Option<u64>,
    /// The page index the next page goes before.
    at: usize,
    /// Tests: these scanners instead of the platform's, and this folder for claims.
    pub scanners: Option<Scanners>,
    pub locks: Option<PathBuf>,
    /// The page the view was last taken to: it follows the scan while the reader stays there.
    follow: Option<(u64, usize)>,
    worker: Option<Worker>,
    reader: Option<Reader>,
    memory: Memory,
    devices: Vec<DeviceInfo>,
    device: Option<DeviceInfo>,
    caps: Option<Capabilities>,
    connected: bool,
    power: Option<Power>,
    feeder: Option<Feeder>,
    /// Another session's hold on the scanner, named.
    holder: Option<String>,
    next_status: Option<Instant>,
    looking_since: Option<Instant>,
    source: Source,
    /// The source was picked by hand: it stays, whatever the paper.
    by_hand: bool,
    set: Remembered,
    run: Option<Run>,
    /// The history index a jammed run's pages start at: Continue joins them.
    joined: Option<(u64, usize)>,
    problem: Option<Problem>,
    /// On the glass, after a page: the button scans the next.
    next_page: bool,
    /// After a one-sided feeder run: its fronts, for Scan Back Sides.
    offer_backs: Option<Vec<u64>>,
    /// After a backs run: the fronts and backs paired (front index, back key), and the order.
    backs: Option<Backs>,
    /// The next page scanned replaces this one (by key).
    rescan: Option<(u64, u64)>,
    blanks: Vec<Blank>,
    /// Pages put in this session, and their encoded size.
    count: usize,
    bytes: u64,
    /// Pages waiting for a new document to open.
    waiting: Vec<Waiting>,
    /// Pages put in, shown once their journal is on disk: (tab, the journal's word).
    acks: Vec<(u64, Receiver<()>, u64)>,
    /// The newest page shown, for following the scan.
    newest: Option<(u64, u64)>,
    /// Sheets fed so far, and the last one's sides that went in (Rescan Last Page replaces them).
    sheets: u32,
    sheet: (u32, Vec<u64>),
    /// With `rescan`: the rest of its sheet, taken out when the new sheet comes in, and the
    /// pages Rescan Last Page took off the count (back on it if the rescan is called off).
    rescan_also: Vec<u64>,
    uncounted: usize,
    /// Text being recognised (tab, page key), and the pages each tab has from scanning.
    reading: HashSet<(u64, u64)>,
    scanned: HashMap<u64, Vec<u64>>,
    /// A save waiting for the text (tab, where to).
    save_after: Option<(u64, Option<PathBuf>)>,
    options_open: bool,
    help_open: bool,
    address_open: bool,
    menu_open: bool,
    pub address: TextEdit,
    address_failed: bool,
    adding: Option<DeviceId>,
}

// ---- Opening and closing ----

/// File ▸ New from Scanner…: the row, its pages into a new untitled document.
pub fn new_document(s: &mut App, _tx: &mut Tx) {
    open(s, None);
}

/// Insert from Scanner…: the row, its pages after the selected page (or the page in view).
pub fn insert(s: &mut App, _tx: &mut Tx) {
    let Some(tab) = s.tab() else { return };
    if tab.doc.is_none() {
        return;
    }
    let at = tab.edit.selected.last().map(|p| p + 1).unwrap_or_else(|| tab.view.current_page(s.viewport) + 1);
    let id = tab.id;
    open(s, Some((id, at)));
}

fn open(s: &mut App, into: Option<(u64, usize)>) {
    if s.scan.run.is_none() {
        s.scan.tab = into.map(|(id, _)| id);
        s.scan.at = into.map_or(0, |(_, at)| at);
        s.scan.joined = None;
    }
    if s.edit.mk.on {
        crate::edit::markup::toggle(s);
    }
    s.edit.cr.on = false;
    let first = !s.scan.open;
    s.scan.open = true;
    if !first {
        return;
    }
    s.scan.problem = None;
    s.scan.next_page = false;
    if s.scan.worker.is_none() {
        let scanners = s.scan.scanners.clone().unwrap_or_else(Scanners::platform);
        let locks = match (&s.scan.locks, &s.scan.scanners) {
            (Some(l), _) => Some(l.clone()),
            (None, Some(_)) if cfg!(test) => None,
            _ => reader_scan::lock::state_dir(crate::brand::BUNDLE_ID).map(|d| d.join("locks")),
        }
        .filter(|d| reader_scan::lock::private_dir(d).is_ok());
        s.scan.worker = Some(Worker::start(scanners, locks, s.waker.clone()));
        s.scan.memory = load();
        s.scan.reader = Some(Reader::start(s.ocr.recognizer(), s.waker.clone()));
    }
    // The last scanner at once, named, while it connects; the others as they're found.
    let m = s.scan.memory.clone();
    if s.scan.device.is_none()
        && let Some((id, name)) = &m.last
        && let Some(id) = DeviceId::parse(id)
    {
        let info = DeviceInfo { id: id.clone(), name: name.clone(), connection: reader_scan::Connection::Unknown, uuid: None, address: None };
        pick(s, info);
    }
    for a in m.addresses {
        if let Some(id) = DeviceId::parse(&format!("escl:{a}"))
            && !s.scan.devices.iter().any(|d| d.id == id)
        {
            s.scan.devices.push(DeviceInfo { id, name: a.clone(), connection: reader_scan::Connection::Network, uuid: None, address: Some(a) });
        }
    }
    s.scan.looking_since = Some(Instant::now());
    if let Some(w) = &mut s.scan.worker {
        w.look();
    }
}

/// Done (Esc, the button): the row closes; a run under way stops, its pages kept.
pub fn close(s: &mut App) {
    if let Some(w) = &mut s.scan.worker {
        w.stop();
        w.stop_looking();
    }
    let sc = &mut s.scan;
    sc.open = false;
    (sc.options_open, sc.help_open, sc.address_open, sc.menu_open) = (false, false, false, false);
    (sc.problem, sc.next_page, sc.offer_backs, sc.backs, sc.rescan) = (None, false, None, None, None);
}

/// The row is up (it gives way to Markup and Crop, which take the same place).
pub fn shown(s: &App) -> bool {
    s.scan.open && !s.edit.mk.on && !s.edit.cr.on
}

fn pick(s: &mut App, d: DeviceInfo) {
    let id = d.id.clone();
    s.scan.set = s.scan.memory.scanners.get(id.as_str()).cloned().unwrap_or_default();
    s.scan.memory.last = Some((id.to_string(), d.name.clone()));
    remember(&s.scan.memory);
    if !s.scan.devices.iter().any(|x| x.id == id) {
        s.scan.devices.push(d.clone());
    }
    let sc = &mut s.scan;
    (sc.device, sc.caps, sc.connected, sc.power, sc.feeder, sc.holder, sc.by_hand, sc.problem) = (Some(d), None, false, None, None, None, false, None);
    if let Some(w) = &s.scan.worker {
        w.send(Cmd::Open(id));
    }
}

fn save_settings(s: &mut App) {
    if let Some(d) = &s.scan.device {
        s.scan.memory.scanners.insert(d.id.to_string(), s.scan.set.clone());
        remember(&s.scan.memory);
    }
}

// ---- Runs ----

fn can_scan(s: &App) -> bool {
    s.scan.run.is_none() && s.scan.device.is_some() && s.scan.connected
}

fn has(s: &App, src: Source) -> bool {
    s.scan.caps.as_ref().is_some_and(|c| c.source(src).is_some())
}

fn duplex_ok(s: &App) -> bool {
    s.scan.caps.as_ref().and_then(|c| c.source(Source::Feeder)).is_some_and(|f| f.duplex)
}

/// Start a run with the row's settings: `backs` scans the back sides of these fronts.
fn start(s: &mut App, backs: Option<Vec<u64>>) {
    if !can_scan(s) {
        return;
    }
    let Some(dev) = s.scan.device.clone() else { return };
    let set = s.scan.set.clone();
    let src = if backs.is_some() { Source::Feeder } else { s.scan.source };
    let caps = s.scan.caps.as_ref().and_then(|c| c.source(src).cloned());
    let dpi = caps.as_ref().and_then(|c| c.resolutions.iter().copied().min_by_key(|r| r.abs_diff(set.dpi))).unwrap_or(set.dpi);
    let duplex = src == Source::Feeder && backs.is_none() && set.duplex && duplex_ok(s);
    let size = match set.paper {
        Paper::Auto => None,
        Paper::A4 => Some(Size::A4),
        Paper::Letter => Some(Size::LETTER),
        Paper::Legal => Some(Size { w: 612.0, h: 1008.0 }),
    };
    let colour = match set.colour {
        Tone::Grey | Tone::BlackAndWhite => ColourMode::Grey,
        _ => ColourMode::Colour,
    };
    let settings = Settings { source: src, duplex, colour, dpi, size };
    let options = Options {
        straighten: set.straighten,
        crop: set.straighten,
        upright: set.upright,
        detect_blank: set.blank,
        colour: match set.colour {
            Tone::Auto => ColourChoice::Auto,
            Tone::Colour => ColourChoice::Colour,
            Tone::Grey => ColourChoice::Grey,
            Tone::BlackAndWhite => ColourChoice::BlackAndWhite,
        },
        keep_device_images: set.keep,
    };
    let (id, cur) = s.tab().map_or((0, 0), |t| (t.id, t.view.current_page(s.viewport)));
    s.scan.follow = Some((s.scan.tab.unwrap_or(id), cur));
    let sc = &mut s.scan;
    (sc.problem, sc.next_page, sc.offer_backs) = (None, false, None);
    if backs.is_none() {
        sc.backs = None;
    }
    sc.run = Some(Run { simplex_feeder: src == Source::Feeder && !duplex, backs, got: Vec::new(), fronts: Vec::new(), sides: 0 });
    sc.newest = None;
    if let Some(w) = &sc.worker {
        w.send(Cmd::Scan(Box::new(work::Job { device: dev.id, settings, options })));
    }
}

/// The Scan button: scan, stop, continue after a jam, or the next page on the glass.
fn press(s: &mut App) {
    if s.scan.run.is_some() {
        if let Some(w) = &s.scan.worker {
            w.stop();
        }
        return;
    }
    if matches!(s.scan.problem, Some(Problem::InUse(_) | Problem::Busy | Problem::Offline | Problem::Failed(_))) {
        s.scan.problem = None;
        if let Some(d) = s.scan.device.clone() {
            pick(s, d);
        }
        return;
    }
    start(s, None);
}

/// Where tab `id` is now.
fn tab_index(s: &App, id: u64) -> Option<usize> {
    s.tabs.iter().position(|t| t.id == id)
}

fn keys(s: &App, i: usize) -> Vec<u64> {
    s.tabs.get(i).and_then(|t| t.edit.editor.as_ref()).map(|e| e.doc.page_keys()).unwrap_or_default()
}

fn index_of(s: &App, i: usize, key: u64) -> Option<usize> {
    keys(s, i).iter().position(|k| *k == key)
}

/// Put `page` before page `at` of tab `i`: into its own page tree when it can take it (an
/// update when saved), else as a source of its own spliced in. Its page key.
fn put(s: &mut App, i: usize, page: ScanPage, at: usize) -> Result<u64, String> {
    let ed = s.tabs[i].edit.editor.as_mut().ok_or("no editor")?;
    let at = at.min(ed.doc.page_count());
    if ed.doc.can_insert_pages_in_place() {
        crate::edit::apply_to(s, i, Op::InsertScans { at, pages: vec![page] })?;
    } else {
        let index = ed.doc.source_count();
        let src = edit::scans_to_pdf(std::slice::from_ref(&page))
            .and_then(|d| d.to_bytes(&SaveOptions::default()))
            .and_then(|b| edit::source(Arc::new(Bytes::Owned(b)), None, None, index as u16))
            .map_err(|e| e.to_string())?;
        let k = ed.doc.add_source(Arc::new(src));
        let mut all = ed.doc.picks();
        all.insert(at, Pick { source: k, page: 0, rotate: 0 });
        crate::edit::apply_to(s, i, Op::SetPages { picks: all, options: Default::default() })?;
    }
    keys(s, i).get(at).copied().ok_or_else(|| "the page didn't land".into())
}

/// Take page `idx` out of tab `i` (a page rescanned).
fn take_out(s: &mut App, i: usize, idx: usize) -> Result<(), String> {
    let ed = s.tabs[i].edit.editor.as_mut().ok_or("no editor")?;
    let mut all = ed.doc.picks();
    if idx < all.len() && all.len() > 1 {
        all.remove(idx);
        crate::edit::apply_to(s, i, Op::SetPages { picks: all, options: Default::default() })?;
    }
    Ok(())
}

/// Join tab `i`'s operations since `from` into one undo step.
fn join(s: &mut App, i: usize, from: usize) {
    if let Some(ed) = s.tabs[i].edit.editor.as_mut() {
        ed.join(from);
    }
}

fn history_len(s: &App, i: usize) -> usize {
    s.tabs.get(i).and_then(|t| t.edit.editor.as_ref()).map_or(0, |e| e.doc.history().len())
}

/// A page off the scanner: left out if blank, else into the document where it belongs.
fn arrived(s: &mut App, a: work::Arrived) {
    let side = a.side;
    let page = a.page.scan_page();
    if let Some(r) = &mut s.scan.run {
        r.sides += 1;
    }
    if side == Side::Front {
        s.scan.sheets += 1;
    }
    if a.page.blank && s.scan.set.blank {
        let tab = s.scan.tab.unwrap_or(0);
        let after = s.scan.newest.and_then(|(t, k)| (t == tab).then_some(k));
        s.scan.blanks.push(Blank { page, tab, after });
        return;
    }
    s.scan.count += 1;
    s.scan.bytes += a.page.image.data.len() as u64;
    let sheet = s.scan.sheets;
    s.scan.waiting.push(Waiting { page, side, sheet });
    flush(s);
}

/// Pages waiting go in once their document is open: a new scan's first page makes it.
fn flush(s: &mut App) {
    if s.scan.waiting.is_empty() {
        return;
    }
    let i = match s.scan.tab {
        Some(id) => match tab_index(s, id) {
            Some(i) => i,
            // Its tab was closed: the scan has nowhere to go.
            None => {
                s.scan.waiting.clear();
                if let Some(w) = &s.scan.worker {
                    w.stop();
                }
                return;
            }
        },
        None => {
            let first = s.scan.waiting.remove(0);
            if let Err(e) = new_file(s, &first.page) {
                s.edit.error = Some(e);
                return;
            }
            // Its key once the document is open.
            s.scan.waiting.insert(0, Waiting { page: first.page, side: first.side, sheet: first.sheet });
            return;
        }
    };
    if s.tabs[i].doc.is_none() {
        return;
    }
    if s.tabs[i].edit.editor.is_none() && crate::edit::editor_at(s, i).is_none() {
        return;
    }
    let id = s.tabs[i].id;
    for w in std::mem::take(&mut s.scan.waiting) {
        let from = match s.scan.joined {
            Some((t, from)) if t == id => from,
            _ => {
                let from = history_len(s, i);
                s.scan.joined = Some((id, from));
                from
            }
        };
        if let Err(e) = place(s, i, w) {
            s.edit.error = Some(e);
            continue;
        }
        join(s, i, from);
    }
    let rx = crate::recovery::write_now(s, i);
    match rx {
        Some(rx) => {
            let rev = s.tabs[i].edit.editor.as_ref().map_or(0, |e| e.doc.revision());
            s.scan.acks.push((id, rx, rev));
        }
        None => shown_now(s, i),
    }
}

/// One page into tab `i`: after the last, after its front (a back side), or in place of a page
/// being rescanned.
fn place(s: &mut App, i: usize, w: Waiting) -> Result<(), String> {
    let id = s.tabs[i].id;
    // A new scan's first page is its file's: it has a key already.
    if s.scan.tab == Some(id) && s.scan.at == 0 && keys(s, i).len() == 1 && s.scan.count == 1 && s.scan.newest.is_none() && s.scan.blanks.iter().all(|b| b.tab != id) && s.tabs[i].edit.untitled && history_len(s, i) == 0 {
        let key = keys(s, i)[0];
        s.scan.at = 1;
        landed(s, id, key, (w.side, w.sheet));
        return Ok(());
    }
    if let Some((t, old)) = s.scan.rescan
        && t == id
        && let Some(idx) = index_of(s, i, old)
    {
        let key = put(s, i, w.page, idx)?;
        take_out(s, i, idx + 1)?;
        // A doubtful sheet's other side goes too: the sheet is fed again, both sides.
        for k in std::mem::take(&mut s.scan.rescan_also) {
            if let Some(p) = index_of(s, i, k) {
                take_out(s, i, p)?;
            }
        }
        s.scan.rescan = None;
        s.scan.uncounted = 0;
        s.scan.at = index_of(s, i, key).map_or(idx + 1, |p| p + 1);
        landed(s, id, key, (w.side, w.sheet));
        return Ok(());
    }
    if let Some(fronts) = s.scan.run.as_ref().and_then(|r| r.backs.clone()) {
        let k = s.scan.run.as_ref().map_or(0, |r| r.got.len());
        let reversed = s.scan.backs.as_ref().is_none_or(|b| b.2);
        let f = if reversed { fronts.len().checked_sub(k + 1) } else { (k < fronts.len()).then_some(k) };
        let at = f.and_then(|f| index_of(s, i, fronts[f])).map_or(keys(s, i).len(), |p| p + 1);
        let key = put(s, i, w.page, at)?;
        if let Some(r) = &mut s.scan.run {
            r.got.push((f.unwrap_or(usize::MAX), key));
        }
        landed(s, id, key, (w.side, w.sheet));
        return Ok(());
    }
    let at = s.scan.at;
    let key = put(s, i, w.page, at)?;
    s.scan.at = index_of(s, i, key).map_or(at + 1, |p| p + 1);
    landed(s, id, key, (w.side, w.sheet));
    Ok(())
}

fn landed(s: &mut App, tab: u64, key: u64, (side, sheet): (Side, u32)) {
    if s.scan.sheet.0 != sheet {
        s.scan.sheet = (sheet, Vec::new());
    }
    s.scan.sheet.1.push(key);
    s.scan.newest = Some((tab, key));
    s.scan.scanned.entry(tab).or_default().push(key);
    if let Some(r) = &mut s.scan.run
        && r.backs.is_none()
        && side == Side::Front
    {
        r.fronts.push(key);
    }
}

/// The pages put in are on disk: show them, follow the newest, and read their text.
fn shown_now(s: &mut App, i: usize) {
    let id = s.tabs[i].id;
    // Following while the reader stays where the scan last took the view (a new document's
    // first page counts as there).
    let following = s.active == i && {
        let cur = s.tabs[i].view.current_page(s.viewport);
        s.scan.follow.is_none_or(|(t, p)| t != id || cur.abs_diff(p) <= 1)
    };
    crate::edit::show(s, i);
    if let Some((t, key)) = s.scan.newest
        && t == id
        && let Some(p) = index_of(s, i, key)
        && following
    {
        s.go_to_page(p, None);
        s.scan.follow = Some((id, p));
    }
    if !s.scan.set.text {
        return;
    }
    let Some(doc) = s.tabs[i].doc.clone() else { return };
    let ks = keys(s, i);
    let unread: Vec<u64> = s.scan.scanned.get(&id).into_iter().flatten().copied().filter(|k| !s.scan.reading.contains(&(id, *k))).collect();
    for key in unread {
        if let Some(p) = ks.iter().position(|k| *k == key)
            && doc.ocr_page(p).is_none()
            && let Some(r) = &s.scan.reader
        {
            r.read(id, doc.clone(), p, key);
            s.scan.reading.insert((id, key));
        }
    }
}

/// A new untitled document holding the first page, in the cache until it's saved, in a tab of
/// its own: the pages after it go in as edits.
fn new_file(s: &mut App, page: &ScanPage) -> Result<(), String> {
    let dir = s.dirs.as_ref().map(|d| d.cache().to_path_buf()).unwrap_or_else(std::env::temp_dir).join("untitled");
    let doc = edit::scans_to_pdf(std::slice::from_ref(page)).map_err(|e| e.to_string())?;
    reader_core::private::dir(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}-scan-{}.pdf", std::process::id(), s.next_id));
    doc.save(&path, false, &SaveOptions::default()).map_err(|e| e.to_string())?;
    s.open_path(path);
    let title = untitled_title();
    if let Some(tab) = s.tab_mut() {
        tab.edit.untitled = true;
        tab.title = title;
        let id = tab.id;
        s.scan.tab = Some(id);
        s.scan.at = 0;
    }
    Ok(())
}

/// "Scan 2026-11-28 14.32": the date and time it was scanned, as the system's clock says.
fn untitled_title() -> String {
    untitled_title_at(std::time::SystemTime::now())
}

/// A New from Scanner document's name, for recovery: its file is written once, when its first page
/// comes, so the file's time is the scan's.
pub fn untitled_name(path: &Path) -> Option<String> {
    let scan = path.file_stem().is_some_and(|n| n.to_string_lossy().contains("-scan-"));
    scan.then(|| std::fs::metadata(path).and_then(|m| m.modified()).ok()).flatten().map(untitled_title_at)
}

fn untitled_title_at(at: std::time::SystemTime) -> String {
    let secs = at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (y, mo, d, h, mi) = local(secs);
    t::scan_untitled(format!("{y:04}-{mo:02}-{d:02}"), reader_i18n::time(h, mi))
}

fn local(secs: u64) -> (i32, u32, u32, u32, u32) {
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
        (tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32, tm.tm_hour as u32, tm.tm_min as u32)
    }
    #[cfg(not(unix))]
    {
        // Days since 1970 to a civil date (UTC).
        let (days, rem) = ((secs / 86400) as i64, secs % 86400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let y = (yoe + era * 400 + if m <= 2 { 1 } else { 0 }) as i32;
        (y, m, d, (rem / 3600) as u32, (rem / 60 % 60) as u32)
    }
}

/// A run ended: what the row says and offers next.
fn ended(s: &mut App, r: Result<u32, reader_scan::Error>) {
    let run = s.scan.run.take();
    let sides = run.as_ref().map_or(0, |r| r.sides);
    let kind = work::kind(&r);
    s.scan.problem = match kind {
        None | Some(ErrorKind::Cancelled) => None,
        Some(ErrorKind::PaperJam) => Some(Problem::Jam),
        Some(ErrorKind::DoubleFeed) => Some(Problem::DoubleFeed),
        Some(ErrorKind::CoverOpen) => Some(Problem::CoverOpen),
        Some(ErrorKind::NoPaper) => (sides == 0).then_some(Problem::NoPaper),
        Some(ErrorKind::Busy) => Some(match &s.scan.holder {
            Some(h) => Problem::InUse(h.clone()),
            None => Problem::Busy,
        }),
        Some(ErrorKind::Offline | ErrorKind::NotFound) => Some(Problem::Offline),
        Some(_) => Some(Problem::Failed(r.as_ref().err().map(|e| e.message.clone()).unwrap_or_default())),
    };
    // A run that stopped for the paper goes on as the same step when continued.
    if !matches!(s.scan.problem, Some(Problem::Jam | Problem::DoubleFeed | Problem::CoverOpen)) {
        s.scan.joined = None;
    }
    let Some(run) = run else { return };
    if s.scan.problem.is_none() && s.scan.source == Source::Flatbed && run.backs.is_none() && sides > 0 {
        s.scan.next_page = true;
    }
    if let Some(fronts) = run.backs {
        let got = run.got.len();
        if got != fronts.len() && got > 0 {
            s.scan.problem = Some(Problem::Count(fronts.len(), got));
        }
        let reversed = s.scan.backs.as_ref().is_none_or(|b| b.2);
        s.scan.backs = Some((fronts, run.got, reversed));
    } else if run.simplex_feeder && !run.fronts.is_empty() && matches!(kind, None | Some(ErrorKind::NoPaper)) {
        s.scan.offer_backs = Some(run.fronts);
    }
    s.scan.next_status = Some(Instant::now());
}

/// Backs Reversed changed after a backs run: the backs pair with the other fronts, one step.
fn flip_backs(s: &mut App) {
    let Some((fronts, got, reversed)) = s.scan.backs.clone() else { return };
    let Some(id) = s.scan.tab else { return };
    let Some(i) = tab_index(s, id) else { return };
    let n = fronts.len();
    let ks = keys(s, i);
    let Some(ed) = s.tabs[i].edit.editor.as_ref() else { return };
    let picks = ed.doc.picks();
    let back_keys: HashSet<u64> = got.iter().map(|(_, k)| *k).collect();
    // Each front's back now: the one that was paired with its mirror.
    let new_back: HashMap<u64, u64> = got.iter().filter(|(f, _)| *f < n).map(|(f, k)| (fronts[n - 1 - f], *k)).collect();
    let mut out = Vec::with_capacity(picks.len());
    let mut moved = Vec::new();
    for (j, key) in ks.iter().enumerate() {
        if back_keys.contains(key) {
            continue;
        }
        out.push(picks[j]);
        if let Some(b) = new_back.get(key)
            && let Some(bj) = ks.iter().position(|k| k == b)
        {
            out.push(picks[bj]);
            moved.push(*b);
        }
    }
    // Backs whose front is gone stay at the end.
    for (j, key) in ks.iter().enumerate() {
        if back_keys.contains(key) && !moved.contains(key) {
            out.push(picks[j]);
        }
    }
    if crate::edit::apply_to(s, i, Op::SetPages { picks: out, options: Default::default() }).is_ok() {
        let pairs: Vec<(usize, u64)> = got.iter().map(|(f, k)| (if *f < n { n - 1 - f } else { *f }, *k)).collect();
        s.scan.backs = Some((fronts, pairs, !reversed));
        let rx = crate::recovery::write_now(s, i);
        match rx {
            Some(rx) => s.scan.acks.push((id, rx, 0)),
            None => shown_now(s, i),
        }
    }
}

/// The blank pages left out, back where they were, as one step.
fn restore_blanks(s: &mut App) {
    let blanks = std::mem::take(&mut s.scan.blanks);
    let mut touched: Vec<usize> = Vec::new();
    let mut froms: HashMap<usize, usize> = HashMap::new();
    for b in blanks {
        let Some(i) = tab_index(s, b.tab) else { continue };
        if s.tabs[i].edit.editor.is_none() {
            continue;
        }
        let from = *froms.entry(i).or_insert_with(|| history_len(s, i));
        let at = b.after.and_then(|k| index_of(s, i, k)).map_or(0, |p| p + 1);
        if put(s, i, b.page, at).is_ok() {
            join(s, i, from);
            if !touched.contains(&i) {
                touched.push(i);
            }
        }
    }
    for i in touched {
        let id = s.tabs[i].id;
        match crate::recovery::write_now(s, i) {
            Some(rx) => s.scan.acks.push((id, rx, 0)),
            None => shown_now(s, i),
        }
    }
}

// ---- The thumbnails' menu ----

/// Rescan Page: the next page scanned takes page `p`'s place.
pub fn rescan(s: &mut App, p: usize, tx: &mut Tx) {
    let Some(tab) = s.tab() else { return };
    let id = tab.id;
    if crate::edit::editor(s).is_none() {
        return;
    }
    let Some(i) = tab_index(s, id) else { return };
    let Some(key) = keys(s, i).get(p).copied() else { return };
    insert(s, tx);
    s.scan.tab = Some(id);
    s.scan.rescan = Some((id, key));
    s.scan.rescan_also.clear();
}

/// Interleave (fronts, then backs: the first half then the second), or Deinterleave, the
/// selected pages in their places; one step.
pub fn interleave(s: &mut App, how: Order) {
    let Some(tab) = s.tab() else { return };
    let sel: Vec<usize> = tab.edit.selected.iter().copied().collect();
    if sel.len() < 2 || crate::edit::editor(s).is_none() {
        return;
    }
    let Some(ed) = s.tab().and_then(|t| t.edit.editor.as_ref()) else { return };
    let mut picks = ed.doc.picks();
    let chosen: Vec<Pick> = sel.iter().filter_map(|&p| picks.get(p).cloned()).collect();
    let order: Vec<usize> = arrange(chosen.len(), how);
    for (slot, &from) in sel.iter().zip(&order) {
        picks[*slot] = chosen[from];
    }
    let select: BTreeSet<usize> = sel.iter().copied().collect();
    crate::edit::set_pages(s, picks, select);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Interleave,
    BacksReversed,
    Deinterleave,
}

/// Where each of `n` pages comes from, in the new order.
fn arrange(n: usize, how: Order) -> Vec<usize> {
    let h = n.div_ceil(2);
    match how {
        Order::Interleave | Order::BacksReversed => {
            let mut out = Vec::with_capacity(n);
            for k in 0..h {
                out.push(k);
                let b = if how == Order::BacksReversed { n.checked_sub(k + 1).filter(|b| *b >= h) } else { Some(h + k).filter(|b| *b < n) };
                if let Some(b) = b {
                    out.push(b);
                }
            }
            out
        }
        Order::Deinterleave => (0..n).step_by(2).chain((1..n).step_by(2)).collect(),
    }
}

// ---- Saving ----

/// A save of tab `i` waits while its scan runs or its pages' text is being read: true when it
/// was put off (it happens by itself once they're done).
pub fn wait_to_save(s: &mut App, i: usize, to: &Option<PathBuf>) -> bool {
    let Some(id) = s.tabs.get(i).map(|t| t.id) else { return false };
    let busy = (s.scan.run.is_some() && s.scan.tab == Some(id)) || s.scan.reading.iter().any(|(t, _)| *t == id) || s.scan.acks.iter().any(|(t, ..)| *t == id);
    if busy {
        s.scan.save_after = Some((id, to.clone()));
    }
    busy
}

/// Just before tab `i` is written: the scanned pages' recognised text laid over them, invisible.
pub fn text_layers(s: &mut App, i: usize) {
    let Some(id) = s.tabs.get(i).map(|t| t.id) else { return };
    let Some(scanned) = s.scan.scanned.remove(&id) else { return };
    let ks = keys(s, i);
    let Some(doc) = s.tabs[i].doc.clone() else { return };
    for key in scanned {
        let Some(p) = ks.iter().position(|k| *k == key) else { continue };
        let Some(ocr) = doc.ocr_page(p) else { continue };
        let words: Vec<LayerWord> = ocr.lines.iter().flat_map(|l| &l.words).map(|w| LayerWord { text: w.text.clone(), quad: w.quad.points.map(|pt| [pt.x as f64, pt.y as f64]) }).collect();
        if !words.is_empty()
            && let Some(ed) = s.tabs[i].edit.editor.as_mut()
            && let Err(e) = ed.doc.apply(Op::AddTextLayer { page: p, words })
        {
            tracing::warn!("page {}'s recognised text wasn't added: {e}", p + 1);
        }
    }
}

/// "Recognizing text before saving · 3 pages left", while a save waits.
pub fn pill(s: &App) -> Option<String> {
    let (id, _) = s.scan.save_after.as_ref()?;
    let n = s.scan.reading.iter().filter(|(t, _)| t == id).count();
    Some(t::scan_saving_waits(n.max(1) as u64))
}

// ---- Keys ----

/// Esc stops a scan, else closes what's open in the row, else the row; ⌘. stops (macOS);
/// Return scans the next page on the glass.
pub fn on_key(s: &mut App, e: &rune::KeyEvent) -> bool {
    use rune::Key;
    if !shown(s) {
        return false;
    }
    match &e.key {
        Key::Escape => {
            if s.scan.run.is_some() {
                press(s);
            } else if s.scan.options_open || s.scan.help_open || s.scan.address_open || s.scan.menu_open {
                let sc = &mut s.scan;
                (sc.options_open, sc.help_open, sc.address_open, sc.menu_open) = (false, false, false, false);
            } else {
                close(s);
            }
            true
        }
        Key::Command('.') if cfg!(target_os = "macos") && s.scan.run.is_some() => {
            press(s);
            true
        }
        Key::Enter if s.scan.next_page && can_scan(s) && !s.scan.address_open => {
            start(s, None);
            true
        }
        _ => false,
    }
}

// ---- Polling ----

/// What the worker, the journal and the text reader have finished. True when the view changed.
pub fn poll(s: &mut App, _tx: &mut Tx) -> bool {
    if s.scan.worker.is_none() {
        return false;
    }
    let mut changed = false;
    let mut msgs: Vec<Msg> = Vec::new();
    // A snapshot or a scripted check runs on its own clock: it waits for the scanner as a window
    // would have (one message at a time while a run is on or a scanner is being found).
    if s.headless {
        let finding = s.scan.open && (s.scan.device.is_none() || !s.scan.connected) && s.scan.looking_since.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        if (s.scan.run.is_some() || finding)
            && let Some(w) = &s.scan.worker
            && let Ok(m) = w.rx.recv_timeout(Duration::from_secs(if finding { 1 } else { 10 }))
        {
            msgs.push(m);
        }
    }
    msgs.extend(s.scan.worker.as_ref().map(|w| w.rx.try_iter().collect::<Vec<_>>()).unwrap_or_default());
    for m in msgs {
        changed = true;
        message(s, m);
    }
    // A new scan's first pages wait for its document to open.
    if !s.scan.waiting.is_empty() && s.scan.tab.is_some() {
        flush(s);
    }
    // Pages on disk: shown.
    let mut i = 0;
    while i < s.scan.acks.len() {
        if s.scan.acks[i].1.try_recv().is_ok() {
            let (id, ..) = s.scan.acks.remove(i);
            if let Some(t) = tab_index(s, id) {
                shown_now(s, t);
            }
            changed = true;
        } else {
            i += 1;
        }
    }
    let mut read: Vec<(u64, reader_core::Document, usize, u64)> = Vec::new();
    if s.headless
        && !s.scan.reading.is_empty()
        && s.scan.run.is_none()
        && let Some(r) = &s.scan.reader
        && let Ok(x) = r.rx.recv_timeout(Duration::from_secs(30))
    {
        read.push(x);
    }
    read.extend(s.scan.reader.as_ref().map(|r| r.rx.try_iter().collect::<Vec<_>>()).unwrap_or_default());
    for (id, old, p, key) in read {
        s.scan.reading.remove(&(id, key));
        if let Some(i) = tab_index(s, id)
            && let Some(cur) = s.tabs[i].doc.clone()
            && cur.id() != old.id()
            && let Some(j) = index_of(s, i, key)
            && let Some(o) = old.ocr_page(p)
        {
            let _ = cur.set_ocr(j, (*o).clone());
        }
        changed = true;
    }
    // A save waiting for the text, now it's read.
    if let Some((id, to)) = s.scan.save_after.clone()
        && !(s.scan.run.is_some() && s.scan.tab == Some(id))
        && !s.scan.reading.iter().any(|(t, _)| *t == id)
        && !s.scan.acks.iter().any(|(t, ..)| *t == id)
    {
        s.scan.save_after = None;
        if let Some(i) = tab_index(s, id) {
            crate::edit::save(s, i, to);
        }
        changed = true;
    }
    // An idle scanner, asked how it is now and then: paper in, paper out.
    if shown(s)
        && s.scan.run.is_none()
        && let Some(d) = &s.scan.device
        && s.scan.next_status.is_none_or(|t| Instant::now() >= t)
    {
        if let Some(w) = &s.scan.worker {
            w.send(Cmd::Status(d.id.clone()));
        }
        s.scan.next_status = Some(Instant::now() + STATUS_EVERY);
    }
    if s.scan.open && s.scan.run.is_none() {
        _tx.wake_after(STATUS_EVERY);
    }
    changed
}

fn message(s: &mut App, m: Msg) {
    match m {
        Msg::Found(d) => {
            if !s.scan.devices.iter().any(|x| x.id == d.id) {
                s.scan.devices.push(d.clone());
            }
            if let Some(cur) = s.scan.devices.iter_mut().find(|x| x.id == d.id) {
                cur.name = d.name.clone();
            }
            if s.scan.device.is_none() {
                pick(s, d);
            } else if let Some(x) = s.scan.device.as_mut().filter(|x| x.id == d.id) {
                x.name = d.name;
            }
        }
        Msg::Opened(id, r) => {
            let adding = s.scan.adding.as_ref() == Some(&id);
            match r {
                Ok((info, caps)) => {
                    if adding {
                        s.scan.adding = None;
                        s.scan.address_open = false;
                        let a = id.key().to_string();
                        if !s.scan.memory.addresses.contains(&a) {
                            s.scan.memory.addresses.push(a);
                        }
                        pick(s, info.clone());
                    }
                    if s.scan.device.as_ref().is_some_and(|d| d.id == id) {
                        if let Some(d) = &mut s.scan.device {
                            d.name = info.name.clone();
                        }
                        if let Some(d) = s.scan.devices.iter_mut().find(|d| d.id == id) {
                            d.name = info.name.clone();
                        }
                        s.scan.memory.last = Some((id.to_string(), info.name));
                        remember(&s.scan.memory);
                        s.scan.connected = true;
                        // The glass unless the feeder is all it has (the paper decides later).
                        if !s.scan.by_hand {
                            s.scan.source = if caps.source(Source::Flatbed).is_none() { Source::Feeder } else { Source::Flatbed };
                        }
                        s.scan.caps = Some(caps);
                    }
                }
                Err(e) => {
                    if adding {
                        s.scan.adding = None;
                        s.scan.address_failed = true;
                    } else if s.scan.device.as_ref().is_some_and(|d| d.id == id) {
                        s.scan.connected = false;
                        if !matches!(e.kind, ErrorKind::NotFound) {
                            s.scan.problem = Some(Problem::Offline);
                        }
                    }
                }
            }
        }
        Msg::Status(id, r, holder) => {
            if s.scan.device.as_ref().is_none_or(|d| d.id != id) {
                return;
            }
            s.scan.holder = holder.filter(|h| h != crate::brand::NAME);
            match r {
                Ok(st) => {
                    s.scan.power = Some(st.state);
                    s.scan.feeder = st.feeder;
                    if s.scan.problem == Some(Problem::Offline) {
                        s.scan.problem = None;
                    }
                    // The feeder when paper is put in, unless the glass was picked by hand.
                    if !s.scan.by_hand && st.feeder == Some(Feeder::Loaded) && has(s, Source::Feeder) {
                        s.scan.source = Source::Feeder;
                    }
                }
                Err(e) if e.kind == ErrorKind::Busy => {}
                Err(_) => s.scan.power = None,
            }
            match (&s.scan.holder, &s.scan.problem) {
                (Some(h), None | Some(Problem::InUse(_))) => s.scan.problem = Some(Problem::InUse(h.clone())),
                (None, Some(Problem::InUse(_))) => s.scan.problem = None,
                _ => {}
            }
        }
        Msg::PageStarted => {}
        Msg::Page(a) => arrived(s, *a),
        Msg::Warning(w) => tracing::info!("scan: {w}"),
        Msg::Ended(r) => ended(s, r),
    }
}

// ---- The row ----

fn divider(k: &Kit) -> El {
    el().w(1.0).h(16.0).mx(6.0).fill(k.c.border_muted)
}

fn status_el(k: &Kit, words: String) -> El {
    text(words).font(k.ty.small).color(k.c.text_muted).truncate().px(6.0).shrink().min_w(0.0).key("scan-status")
}

fn device_names(s: &App) -> Vec<String> {
    let mut names: Vec<String> = s.scan.devices.iter().map(|d| d.name.clone()).collect();
    if let Some(d) = &s.scan.device
        && !names.contains(&d.name)
    {
        names.insert(0, d.name.clone());
    }
    names.push(t::scan_add_address().to_string());
    names
}

fn scanner_select(s: &App) -> Select {
    let names = device_names(s);
    let cur = s.scan.device.as_ref().map(|d| d.name.clone());
    Select::new("scan-scanner", &names)
        .current(cur.as_deref())
        .label(t::scan_scanner())
        .open(s.scan.menu_open)
        .on_toggle(|s: &mut App| s.scan.menu_open = !s.scan.menu_open)
        .on_close(|s: &mut App| s.scan.menu_open = false)
        .on_choose(|s: &mut App, v: &str, _tx: &mut Tx| {
            s.scan.menu_open = false;
            if v == t::scan_add_address() {
                s.scan.address_open = true;
                return;
            }
            if let Some(d) = s.scan.devices.iter().find(|d| d.name == v).cloned() {
                pick(s, d);
            }
        })
}

fn options_popover(s: &App, k: &Kit) -> Popover {
    let trigger = IconButton::new(&ic::SLIDERS)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(t::scan_options())
        .expanded(s.scan.options_open)
        .on_press(|s: &mut App| s.scan.options_open = !s.scan.options_open)
        .build(k)
        .key("scan-options")
        .preserve_focus_on_press(true);
    Popover::new("scan-options-pop").label(t::scan_options()).trigger(trigger).open(s.scan.options_open).placement(Placement::BottomEnd).on_close(|s: &mut App| s.scan.options_open = false)
}

fn help_popover(s: &App, k: &Kit) -> Popover {
    let trigger = IconButton::new(&ic::HELP)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Large)
        .help(t::scan_help())
        .expanded(s.scan.help_open)
        .on_press(|s: &mut App| s.scan.help_open = !s.scan.help_open)
        .build(k)
        .key("scan-help")
        .preserve_focus_on_press(true);
    Popover::new("scan-help-pop").label(t::scan_help()).trigger(trigger).open(s.scan.help_open).placement(Placement::BottomStart).on_close(|s: &mut App| s.scan.help_open = false)
}

fn address_popover(s: &App, k: &Kit) -> Popover {
    let trigger = Button::new(t::scan_add_address())
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Large)
        .on_press(|s: &mut App| s.scan.address_open = !s.scan.address_open)
        .build(k)
        .key("scan-address")
        .preserve_focus_on_press(true);
    Popover::new("scan-address-pop").label(t::scan_address_title()).trigger(trigger).open(s.scan.address_open).placement(Placement::BottomStart).on_close(|s: &mut App| s.scan.address_open = false)
}

/// The address typed: a URL as given, else an eSCL scanner at that host.
fn add_address(s: &mut App) {
    let a = s.scan.address.text.trim().to_string();
    if a.is_empty() {
        return;
    }
    let url = if a.starts_with("http://") || a.starts_with("https://") { a } else { format!("http://{a}/eSCL") };
    let id = DeviceId::new("escl", &url);
    s.scan.address_failed = false;
    s.scan.adding = Some(id.clone());
    if let Some(w) = &s.scan.worker {
        w.send(Cmd::Open(id));
    }
}

/// What the scanner is doing, in a few words.
fn status_words(s: &App) -> String {
    let sc = &s.scan;
    if sc.run.is_some() {
        return t::scan_scanning_page(sc.count as u64 + sc.blanks.len() as u64 + 1);
    }
    if let Some((_, key)) = sc.rescan
        && let Some(id) = sc.tab
        && let Some(i) = tab_index(s, id)
        && let Some(p) = index_of(s, i, key)
    {
        let last = sc.rescan_also.iter().filter_map(|k| index_of(s, i, *k)).max().filter(|l| *l > p);
        return match last {
            Some(l) => t::scan_replaces_pages(p as u64 + 1, l as u64 + 1),
            None => t::scan_replaces(p as u64 + 1),
        };
    }
    if sc.offer_backs.is_some() {
        return t::scan_back_sides_hint().into();
    }
    if !sc.connected {
        return t::scan_connecting().into();
    }
    if sc.power == Some(Power::WarmingUp) {
        return t::scan_warming_up().into();
    }
    match sc.source {
        Source::Flatbed if sc.next_page => t::scan_next_on_glass().into(),
        Source::Flatbed => t::scan_on_glass().into(),
        Source::Feeder => match sc.feeder {
            Some(Feeder::Loaded) => t::scan_paper_loaded().into(),
            Some(Feeder::Empty) => t::scan_feeder_empty().into(),
            _ => String::new(),
        },
    }
}

fn problem_words(s: &App, p: &Problem) -> String {
    let after = s.scan.count as u64;
    match p {
        Problem::Jam if after > 0 => t::scan_jam_after(after),
        Problem::Jam => t::scan_jam().into(),
        Problem::DoubleFeed => t::scan_double_feed(after),
        Problem::CoverOpen => t::scan_cover_open().into(),
        Problem::NoPaper => t::scan_no_paper().into(),
        Problem::InUse(who) => t::scan_in_use(who),
        Problem::Busy => t::scan_busy().into(),
        Problem::Offline => t::scan_offline(s.scan.device.as_ref().map_or("", |d| d.name.as_str())),
        Problem::Failed(why) => t::scan_failed(why),
        Problem::Count(f, b) => t::scan_count(*f as u64, *b as u64),
    }
}

/// The scan row, in the slot Crop and Markup use.
pub fn row_el(s: &App, k: &Kit) -> Option<El> {
    if !shown(s) {
        return None;
    }
    let c = &k.c;
    let sc = &s.scan;
    let mut lead = row().gap(4.0).center_y().grow(1.0).min_w(0.0);
    let mut trail = row().gap(4.0).center_y();
    let big = |label: &str, key: &'static str, f: fn(&mut App)| Button::new(label).control_size(ControlSize::Large).on_press(f).build(k).key(key).preserve_focus_on_press(true);
    let ghost = |label: &str, key: &'static str, f: fn(&mut App)| Button::new(label).variant(ButtonVariant::Ghost).control_size(ControlSize::Large).on_press(f).build(k).key(key).preserve_focus_on_press(true);
    let muted = |label: &str, key: &'static str, f: fn(&mut App)| Button::new(label).variant(ButtonVariant::GhostMuted).control_size(ControlSize::Large).on_press(f).build(k).key(key).preserve_focus_on_press(true);
    let size = (sc.count > 0).then(|| text(t::scan_size(sc.count as u64, crate::edit::document::size_text(sc.bytes))).font(k.ty.small).color(c.text_muted).px(6.0).key("scan-size"));
    let problem = sc.problem.clone().filter(|p| !matches!(p, Problem::NoPaper));
    if sc.device.is_none() {
        // Nothing found yet: say so after a moment, with what to try.
        let looking = sc.looking_since.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        lead = lead
            .child(icon(&SCANNER, 16.0).color(c.icon_muted).ml(6.0).mr(4.0))
            .child(text(if looking { t::scan_looking() } else { t::scan_none_found() }).font(k.ty.ui).color(c.text_muted).px(2.0).key("scan-none"))
            .child(divider(k))
            .child(address_popover(s, k).build(k, &mut Vec::new()))
            .child(help_popover(s, k).build(k, &mut Vec::new()));
        trail = trail.child(Button::new(t::scan_button()).control_size(ControlSize::Large).disabled(true).build(k).key("scan-go")).child(ghost(t::scan_done(), "scan-done", close));
    } else if let Some(p) = &problem {
        lead = lead.child(
            row()
                .gap(8.0)
                .px(8.0)
                .center_y()
                .shrink()
                .min_w(0.0)
                .role("status")
                .child(icon(&ic::WARNING, 16.0).color(c.warning.icon))
                .child(text(problem_words(s, p)).font(k.ty.ui).color(c.text_base).truncate().shrink().min_w(0.0).key("scan-problem")),
        );
        trail = trail.children(size);
        match p {
            Problem::Jam | Problem::CoverOpen => trail = trail.child(big(t::scan_continue(), "scan-go", |s| start(s, None))),
            Problem::DoubleFeed => {
                trail = trail.child(muted(t::scan_rescan_last(), "scan-rescan", rescan_last)).child(big(t::scan_continue(), "scan-go", |s| start(s, None)));
            }
            Problem::Count(..) => {}
            _ => trail = trail.child(big(t::scan_try_again(), "scan-go", press)),
        }
        trail = trail.child(ghost(t::scan_done(), "scan-done", close));
    } else {
        let name = sc.device.as_ref().map(|d| d.name.clone()).unwrap_or_default();
        let _ = name;
        lead = lead.child(row().gap(2.0).center_y().child(icon(&SCANNER, 16.0).color(c.icon_base).ml(6.0).mr(2.0)).child(scanner_select(s).build(k, &mut Vec::new()))).child(divider(k));
        let both = has(s, Source::Feeder) && has(s, Source::Flatbed);
        if both && sc.offer_backs.is_none() && sc.backs.is_none() {
            let at = if sc.source == Source::Feeder { 0 } else { 1 };
            lead = lead.child(
                SegmentedControl::new(&[t::scan_feeder(), t::scan_glass()], Some(at))
                    .fit()
                    .label(t::scan_source())
                    .on_pick(|s: &mut App, i, _tx: &mut Tx| {
                        s.scan.source = if i == 0 { Source::Feeder } else { Source::Flatbed };
                        s.scan.by_hand = true;
                        s.scan.next_page = false;
                    })
                    .build(k)
                    .key("scan-source"),
            );
        }
        if duplex_ok(s) && sc.source == Source::Feeder && sc.offer_backs.is_none() && sc.backs.is_none() {
            lead = lead.child(el().px(6.0).child(Switch::new(sc.set.duplex).label(t::scan_two_sided()).on_toggle(|s: &mut App| {
                s.scan.set.duplex = !s.scan.set.duplex;
                save_settings(s);
            }).build(k).key("scan-two-sided")));
        }
        if let Some((_, _, reversed)) = &sc.backs {
            lead = lead.child(el().px(6.0).child(Checkbox::new(*reversed).label(t::scan_backs_reversed()).on_toggle(flip_backs).build(k).key("scan-backs-reversed")));
        }
        lead = lead.child(status_el(k, if sc.problem == Some(Problem::NoPaper) { t::scan_no_paper().into() } else { status_words(s) }));
        if sc.rescan.is_some() && sc.run.is_none() {
            lead = lead.child(IconButton::new(&ic::CLOSE_SMALL).variant(IconButtonVariant::GhostMuted).label(t::close()).on_press(cancel_rescan).build(k).key("scan-rescan-cancel"));
        }
        trail = trail.children(size);
        if sc.run.is_some() {
            trail = trail.child(big(t::scan_stop(), "scan-go", press));
        } else {
            trail = trail.child(options_popover(s, k).build(k, &mut Vec::new()));
            if sc.offer_backs.is_some() {
                trail = trail.child(big(t::scan_back_sides(), "scan-backs", |s| {
                    let fronts = s.scan.offer_backs.take();
                    s.scan.backs = None;
                    start(s, fronts);
                }));
                trail = trail.child(muted(t::scan_button(), "scan-go", press));
            } else {
                let label = if sc.next_page { t::scan_next_page() } else { t::scan_button() };
                let go = Button::new(label).control_size(ControlSize::Large).disabled(!can_scan(s)).on_press(press).build(k).key("scan-go").preserve_focus_on_press(true);
                trail = trail.child(go);
            }
            trail = trail.child(ghost(t::scan_done(), "scan-done", close));
        }
    }
    Some(
        col()
            .key("scan-row")
            .role("toolbar")
            .label(t::scan_row())
            .w_full()
            .h(crate::chrome::ROW_H)
            .child(row().w_full().grow(1.0).px(6.0).gap(8.0).center_y().justify_between().clip_soft(0.0).child(lead).child(trail))
            .child(el().w_full().h(1.0).fill(c.border_muted)),
    )
}

/// Rescan Last Page: the last sheet scanned (both its sides, two-sided) is replaced by the next,
/// and the feeder goes on.
fn rescan_last(s: &mut App) {
    if let Some((tab, _)) = s.scan.newest
        && let Some(i) = tab_index(s, tab)
    {
        let mut sides: Vec<u64> = s.scan.sheet.1.iter().copied().filter(|k| index_of(s, i, *k).is_some()).collect();
        if !sides.is_empty() {
            let first = sides.remove(0);
            s.scan.count = s.scan.count.saturating_sub(1 + sides.len());
            s.scan.uncounted = 1 + sides.len();
            s.scan.rescan = Some((tab, first));
            s.scan.rescan_also = sides;
        }
    }
    start(s, None);
}

/// The page (or sheet) stays: the row's count has it again.
fn cancel_rescan(s: &mut App) {
    s.scan.rescan = None;
    s.scan.rescan_also.clear();
    s.scan.count += std::mem::take(&mut s.scan.uncounted);
}

/// The row's popovers and menus, in the window's layer.
pub fn layers(s: &App, k: &Kit, layer: &mut Vec<El>) {
    if !shown(s) {
        return;
    }
    let c = &k.c;
    let small = |w: String| text(w).font(k.ty.small).color(c.text_muted).wrap().w_full();
    if s.scan.device.is_some() && s.scan.problem.is_none() {
        let _ = scanner_select(s).build(k, layer);
    }
    if s.scan.options_open {
        let set = &s.scan.set;
        let line = |label: &str, control: El| row().w_full().center_y().justify_between().gap(12.0).child(text(label.to_string()).font(k.ty.ui).color(c.text_base)).child(control);
        let colours = [t::scan_colour_auto(), t::scan_colour_colour(), t::scan_colour_grey(), t::scan_colour_bw()];
        let colour_at = match set.colour {
            Tone::Auto => 0,
            Tone::Colour => 1,
            Tone::Grey => 2,
            Tone::BlackAndWhite => 3,
        };
        let papers = [t::scan_paper_auto(), t::scan_paper_a4(), t::scan_paper_letter(), t::scan_paper_legal()];
        let paper_at = match set.paper {
            Paper::Auto => 0,
            Paper::A4 => 1,
            Paper::Letter => 2,
            Paper::Legal => 3,
        };
        let dpis = [200u32, 300, 600];
        let dpi_labels: Vec<String> = dpis.iter().map(|d| t::scan_dpi(*d as u64)).collect();
        let dpi_at = dpis.iter().position(|d| *d == set.dpi).unwrap_or(1);
        let check = |on: bool, label: &str, key: &'static str, f: fn(&mut Remembered)| {
            Checkbox::new(on)
                .label(label.to_string())
                .on_toggle(move |s: &mut App| {
                    f(&mut s.scan.set);
                    save_settings(s);
                })
                .build(k)
                .key(key)
        };
        let body = col()
            .w(280.0)
            .gap(10.0)
            .child(line(t::scan_colour(), SegmentedControl::new(&colours, Some(colour_at)).fit().label(t::scan_colour()).on_pick(|s: &mut App, i, _tx: &mut Tx| {
                s.scan.set.colour = [Tone::Auto, Tone::Colour, Tone::Grey, Tone::BlackAndWhite][i.min(3)];
                save_settings(s);
            }).build(k).key("scan-colour")))
            .child(text(t::scan_resolution()).font(k.ty.small).color(c.text_muted))
            .child(SegmentedControl::new(&dpi_labels, Some(dpi_at)).width(Some(280.0)).label(t::scan_resolution()).on_pick(move |s: &mut App, i, _tx: &mut Tx| {
                s.scan.set.dpi = [200, 300, 600][i.min(2)];
                save_settings(s);
            }).build(k).key("scan-dpi"))
            .child(text(t::scan_paper()).font(k.ty.small).color(c.text_muted))
            .child(SegmentedControl::new(&papers, Some(paper_at)).width(Some(280.0)).label(t::scan_paper()).on_pick(|s: &mut App, i, _tx: &mut Tx| {
                s.scan.set.paper = [Paper::Auto, Paper::A4, Paper::Letter, Paper::Legal][i.min(3)];
                save_settings(s);
            }).build(k).key("scan-paper"))
            .child(el().w_full().h(1.0).my(2.0).fill(c.border_muted))
            .child(check(set.straighten, t::scan_straighten(), "scan-straighten", |r| r.straighten = !r.straighten))
            .child(check(set.upright, t::scan_upright(), "scan-upright", |r| r.upright = !r.upright))
            .child(check(set.blank, t::scan_remove_blank(), "scan-blank", |r| r.blank = !r.blank))
            .child(check(set.text, t::scan_recognize(), "scan-text", |r| r.text = !r.text))
            .child(check(set.keep, t::scan_keep_images(), "scan-keep", |r| r.keep = !r.keep))
            .children(s.scan.device.as_ref().map(|d| small(t::scan_remembered(&d.name))))
            .on_press(|_: &mut App| {})
            .role("group");
        let _ = options_popover(s, k).padding(14.0).child(body).build(k, layer);
    }
    if s.scan.help_open {
        let point = |w: &str| row().w_full().gap(8.0).items_start().child(text("•").font(k.ty.small).color(c.text_muted)).child(text(w.to_string()).font(k.ty.small).color(c.text_muted).wrap().grow(1.0).min_w(0.0));
        let body = col()
            .w(300.0)
            .gap(8.0)
            .child(text(t::scan_help_title()).font(k.ty.ui_medium).color(c.text_base))
            .child(point(t::scan_help_on()))
            .child(point(t::scan_help_driver()))
            .child(point(t::scan_help_address()))
            .child(small(t::scan_help_looking().into()))
            .on_press(|_: &mut App| {})
            .role("group");
        let _ = help_popover(s, k).padding(14.0).child(body).build(k, layer);
    }
    if s.scan.address_open {
        let field = TextInput::new(&s.scan.address)
            .label(t::scan_address_title())
            .width(None)
            .invalid(s.scan.address_failed)
            .on_edit(|s: &mut App| &mut s.scan.address)
            .on_submit(|s: &mut App, _tx: &mut Tx| add_address(s))
            .build(k)
            .key("scan-address-field");
        let body = col()
            .w(280.0)
            .gap(8.0)
            .child(text(t::scan_address_title()).font(k.ty.ui_medium).color(c.text_base))
            .child(field)
            .child(small(if s.scan.address_failed { t::scan_address_failed() } else { t::scan_address_hint() }.into()))
            .child(row().w_full().gap(8.0).justify_end().child(Button::new(t::cancel()).variant(ButtonVariant::Ghost).on_press(|s: &mut App| s.scan.address_open = false).build(k)).child(Button::new(t::scan_address_add()).disabled(s.scan.adding.is_some()).on_press(add_address).build(k).key("scan-address-add")))
            .on_press(|_: &mut App| {})
            .role("group");
        let target = if s.scan.device.is_none() { address_popover(s, k) } else { Popover::new("scan-address-pop").label(t::scan_address_title()).trigger(el().key("scan-scanner")).open(true).placement(Placement::BottomStart).on_close(|s: &mut App| s.scan.address_open = false) };
        let _ = target.padding(14.0).child(body).build(k, layer);
    }
}

/// Blank pages left out of the active tab, over the bottom of the pages: Restore puts them back.
pub fn notice(s: &App, k: &Kit) -> Option<El> {
    let id = s.tab()?.id;
    let n = s.scan.blanks.iter().filter(|b| b.tab == id).count();
    if n == 0 || s.scan.run.is_some() {
        return None;
    }
    let p = row()
        .key("scan-blanks")
        .h(28.0)
        .pl(12.0)
        .pr(4.0)
        .gap(6.0)
        .radius(14.0)
        .center()
        .fill(k.c.bg_base)
        .child(text(t::scan_blanks(n as u64)).font(k.ty.small_medium).color(k.c.text_muted))
        .child(Button::new(t::scan_restore()).variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(restore_blanks).build(k).key("scan-restore"))
        .child(IconButton::new(&ic::XMARK_SMALL).variant(IconButtonVariant::GhostMuted).help(t::close()).on_press(|s: &mut App| s.scan.blanks.clear()).build(k).key("scan-blanks-close"));
    Some(row().justify_center().child(k.elevate(p, &k.elevation.floating)))
}
#[cfg(test)]
mod tests {
    use super::*;
    use reader_scan::fake;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static N: AtomicUsize = AtomicUsize::new(0);

    struct Bench {
        rt: rune::Runtime<App>,
        scanner: fake::Scanner,
        t: f64,
    }

    /// The app with a copy of a 15-page paper open, and one scripted scanner.
    fn bench(script: fake::Script) -> Bench {
        let dir = std::env::temp_dir().join(format!("reader-scan-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("doc.pdf");
        std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/attention.pdf"), &doc).unwrap();
        let scanner = fake::Scanner::new("Test Scanner", script);
        let mut app = crate::app::init();
        // No session, no journals, nothing of the user's touched.
        app.headless = true;
        app.dirs = None;
        app.tabs.clear();
        app.scan.scanners = Some(Scanners::with(vec![Arc::new(fake::Backend::new(vec![scanner.clone()]))]));
        let mut rt = rune::Runtime::new(app, crate::view, crate::WINDOW, rune::Env::new(true, 2.0));
        rt.frame(0.0);
        rt.update(move |s, _| s.open_path(doc.clone()));
        let mut b = Bench { rt, scanner, t: 0.0 };
        b.until("the document", |s| s.tab().is_some_and(|t| t.doc.is_some()));
        b
    }

    impl Bench {
        fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
            let t0 = Instant::now();
            while !done(&self.rt.state) {
                assert!(t0.elapsed() < Duration::from_secs(20), "waiting for {what}");
                self.t += 1.0 / 60.0;
                // A bare runtime has no app poll: the scan's is called here.
                self.rt.update(|s, tx| {
                    poll(s, tx);
                });
                self.rt.frame(self.t);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        fn pages(&self) -> usize {
            self.rt.state.tab().map_or(0, |t| t.view.layout.len())
        }
        /// The row opened to insert, its scanner connected.
        fn open(&mut self) {
            self.rt.update(insert);
            self.until("the scanner", |s| s.scan.connected && s.scan.caps.is_some());
        }
        fn scan(&mut self) {
            self.rt.update(|s, _| press(s));
            self.until("the run", |s| s.scan.run.is_none() && s.scan.acks.is_empty() && s.scan.waiting.is_empty());
        }
        fn keys(&self) -> Vec<u64> {
            let s = &self.rt.state;
            keys(s, s.active)
        }
    }

    fn feeder(sheets: u32, duplex: bool) -> fake::Script {
        fake::Script { sheets, duplex, ..fake::Script::default() }
    }

    #[test]
    fn a_feeder_run_lands_after_the_page_in_view_and_undoes_as_one_step() {
        let mut b = bench(feeder(3, true));
        b.open();
        b.rt.update(|s, _| {
            s.scan.source = Source::Feeder;
            s.scan.set.duplex = true;
        });
        b.scan();
        assert_eq!(b.pages(), 21, "15 pages and 3 sheets' 6 sides");
        assert_eq!(b.rt.state.scan.count, 6);
        assert!(b.rt.state.scan.problem.is_none(), "{:?}", b.rt.state.scan.problem);
        // After page 1, the page in view.
        let scanned = b.rt.state.scan.scanned.values().next().cloned().unwrap();
        let ks = b.keys();
        assert_eq!(scanned, ks[1..7].to_vec(), "in order, after page 1");
        b.rt.update(|s, _| crate::edit::undo(s));
        assert_eq!(b.pages(), 15, "one undo takes the whole run back");
        b.rt.update(|s, _| crate::edit::redo(s));
        assert_eq!(b.pages(), 21, "and one redo puts it back ({:?})", b.rt.state.edit.error);
    }

    #[test]
    fn an_empty_feeder_says_so_and_adds_nothing() {
        let mut b = bench(feeder(0, true));
        b.open();
        b.rt.update(|s, _| s.scan.source = Source::Feeder);
        b.scan();
        assert_eq!(b.pages(), 15);
        assert_eq!(b.rt.state.scan.problem, Some(Problem::NoPaper));
    }

    #[test]
    fn a_jam_keeps_the_pages_and_continue_adds_the_rest_as_the_same_step() {
        let mut b = bench(fake::Script { jam_after: Some(3), ..feeder(4, false) });
        b.open();
        b.rt.update(|s, _| s.scan.source = Source::Feeder);
        b.scan();
        assert_eq!(b.rt.state.scan.problem, Some(Problem::Jam));
        assert_eq!(b.pages(), 18, "the 3 pages before the jam stand");
        b.scanner.clear();
        b.rt.update(|s, _| start(s, None));
        b.until("the rest", |s| s.scan.run.is_none() && s.scan.acks.is_empty());
        assert_eq!(b.pages(), 19);
        assert!(b.rt.state.scan.problem.is_none());
        b.rt.update(|s, _| crate::edit::undo(s));
        assert_eq!(b.pages(), 15, "the run and its continuation, one step");
    }

    #[test]
    fn rescan_last_page_replaces_it_after_a_double_feed() {
        let mut b = bench(fake::Script { double_feed_after: Some(2), ..feeder(4, false) });
        b.open();
        b.rt.update(|s, _| s.scan.source = Source::Feeder);
        b.scan();
        assert_eq!(b.rt.state.scan.problem, Some(Problem::DoubleFeed));
        assert_eq!(b.pages(), 17);
        let last = b.keys()[2];
        b.scanner.clear();
        b.rt.update(|s, _| rescan_last(s));
        b.until("the rescan", |s| s.scan.run.is_none() && s.scan.acks.is_empty());
        let ks = b.keys();
        assert!(!ks.contains(&last), "the doubtful page is gone");
        assert_eq!(b.pages(), 18, "replaced by the next sheet, the last one after it");
    }

    #[test]
    fn rescan_last_page_two_sided_replaces_the_whole_sheet() {
        let mut b = bench(fake::Script { double_feed_after: Some(4), ..feeder(4, true) });
        b.open();
        b.rt.update(|s, _| {
            s.scan.source = Source::Feeder;
            s.scan.set.duplex = true;
        });
        b.scan();
        assert_eq!(b.rt.state.scan.problem, Some(Problem::DoubleFeed));
        let ks = b.keys();
        assert_eq!(ks.len(), 19, "two sheets, four sides");
        let (front, back) = (ks[3], ks[4]);
        b.scanner.clear();
        b.rt.update(|s, _| rescan_last(s));
        b.until("the rescan", |s| s.scan.run.is_none() && s.scan.acks.is_empty());
        let ks2 = b.keys();
        assert!(!ks2.contains(&front) && !ks2.contains(&back), "both sides of the doubtful sheet are gone");
        assert_eq!(ks2[..3], ks[..3], "the first sheet stays");
        assert_eq!(b.pages(), 15 + 2 + 4, "the first sheet, then the two sheets left");
        b.rt.update(|s, _| crate::edit::undo(s));
        assert_eq!(b.pages(), 15, "the run and its rescan, one step");
    }

    #[test]
    fn back_sides_slot_in_after_their_fronts_last_sheet_first() {
        let mut b = bench(fake::Script { duplex: false, ..feeder(3, false) });
        b.open();
        b.rt.update(|s, _| s.scan.source = Source::Feeder);
        b.scan();
        let fronts = b.rt.state.scan.offer_backs.clone().expect("Scan Back Sides offered");
        assert_eq!(fronts.len(), 3);
        b.scanner.load(3);
        b.rt.update(|s, _| {
            let f = s.scan.offer_backs.take();
            start(s, f);
        });
        b.until("the backs", |s| s.scan.run.is_none() && s.scan.acks.is_empty());
        assert_eq!(b.pages(), 21);
        let (_, got, reversed) = b.rt.state.scan.backs.clone().unwrap();
        assert!(reversed);
        let ks = b.keys();
        // The first back came off the last sheet: it follows the last front.
        for (f, back) in &got {
            let fp = ks.iter().position(|k| *k == fronts[*f]).unwrap();
            assert_eq!(ks[fp + 1], *back, "front {f}'s back follows it");
        }
        assert_eq!(got[0].0, 2, "last sheet first");
        // Backs Reversed off: each back pairs with the other end's front, one step.
        b.rt.update(|s, _| flip_backs(s));
        b.until("the flip", |s| s.scan.acks.is_empty());
        let ks2 = b.keys();
        let fp = ks2.iter().position(|k| *k == fronts[0]).unwrap();
        assert_eq!(ks2[fp + 1], got[0].1, "the first back now follows the first front");
        b.rt.update(|s, _| crate::edit::undo(s));
        assert_eq!(b.keys(), ks, "undo puts the reversed order back ({:?})", b.rt.state.edit.error);
    }

    #[test]
    fn a_scanner_another_session_holds_is_shown_in_use() {
        let mut b = bench(feeder(2, true));
        let dir = std::env::temp_dir().join(format!("reader-scan-locks-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        reader_scan::lock::private_dir(&dir).unwrap();
        b.rt.update({
            let d = dir.clone();
            move |s, _| s.scan.locks = Some(d.clone())
        });
        b.open();
        let id = b.rt.state.scan.device.clone().unwrap().id;
        let held = reader_scan::lock::claim(&dir, &id, &reader_scan::lock::Holder { owner: "derringer scan".into(), session: Some("agent".into()) }).unwrap();
        b.rt.update(|s, _| s.scan.source = Source::Feeder);
        b.scan();
        assert_eq!(b.rt.state.scan.problem, Some(Problem::InUse("derringer scan".into())));
        assert_eq!(b.pages(), 15);
        held.release();
        b.rt.update(|s, _| press(s));
        b.until("the scanner again", |s| s.scan.connected && s.scan.problem.is_none());
        b.scan();
        assert_eq!(b.pages(), 19, "free again: it scans");
    }

    #[test]
    fn stop_keeps_the_pages_so_far() {
        let mut b = bench(fake::Script { page_time: Duration::from_millis(80), ..feeder(20, false) });
        b.open();
        b.rt.update(|s, _| {
            s.scan.source = Source::Feeder;
            start(s, None);
        });
        b.until("a page", |s| s.scan.count >= 2);
        b.rt.update(|s, _| press(s));
        b.until("the stop", |s| s.scan.run.is_none() && s.scan.acks.is_empty());
        let n = b.pages();
        assert!((17..35).contains(&n), "{n}");
        assert!(b.rt.state.scan.problem.is_none(), "stopping isn't a problem");
    }

    #[test]
    fn new_from_scanner_makes_an_untitled_document() {
        let mut b = bench(feeder(2, true));
        b.rt.update(new_document);
        b.until("the scanner", |s| s.scan.connected);
        b.rt.update(|s, _| s.scan.source = Source::Feeder);
        let before = b.rt.state.tabs.len();
        b.rt.update(|s, _| press(s));
        b.until("the new document", |s| s.scan.run.is_none() && s.scan.waiting.is_empty() && s.scan.acks.is_empty() && s.tabs.len() > before && s.tab().is_some_and(|t| t.doc.is_some()));
        b.until("its pages", |s| s.tab().is_some_and(|t| t.view.layout.len() == 4));
        let tab = b.rt.state.tab().unwrap();
        assert!(tab.edit.untitled);
        assert!(tab.title.starts_with("Scan "), "{}", tab.title);
    }

    /// A scanned page, as the fake scanner makes and the pipeline processes it.
    fn a_page() -> ScanPage {
        let be = fake::Backend::new(vec![fake::Scanner::new("x", feeder(1, false))]);
        let mut found = Vec::new();
        let _ = reader_scan::Backend::discover(&be, Duration::from_millis(1), &reader_scan::Cancel::new(), &mut |i| found.push(i));
        let mut dev = reader_scan::Backend::open(&be, &found[0].id).unwrap();
        let mut pages = Vec::new();
        let _ = dev.scan(&Settings { source: Source::Feeder, ..Settings::default() }, &reader_scan::Cancel::new(), &mut |e| {
            if let reader_scan::Event::Page(p) = e {
                pages.push(p);
            }
        });
        reader_scan::process::process(&pages[0], &Options::default()).unwrap().scan_page()
    }

    #[test]
    fn the_glass_scans_a_page_at_a_time_and_return_scans_the_next() {
        let mut b = bench(feeder(0, true));
        b.open();
        b.rt.update(|s, _| s.scan.source = Source::Flatbed);
        b.scan();
        assert_eq!(b.pages(), 16);
        assert!(b.rt.state.scan.next_page, "Scan Next Page");
        b.rt.update(|s, _| {
            assert!(on_key(s, &rune::KeyEvent::from(rune::Key::Enter)), "Return scans the next page");
        });
        b.until("the next page", |s| s.scan.run.is_none() && s.scan.acks.is_empty());
        assert_eq!(b.pages(), 17);
        let ks = b.keys();
        let scanned = b.rt.state.scan.scanned.values().next().cloned().unwrap();
        assert_eq!(scanned, ks[1..3].to_vec(), "one after the other");
    }

    #[test]
    fn restore_puts_a_blank_page_back_where_it_was() {
        // Blanks are left out of a run, so there is one: a page scanned, and a blank after page 5.
        let mut b = bench(feeder(1, false));
        b.open();
        b.rt.update(|s, _| s.scan.source = Source::Feeder);
        b.scan();
        let ks = b.keys();
        assert_eq!(ks.len(), 16);
        let id = b.rt.state.tab().unwrap().id;
        let page = a_page();
        let anchor = ks[4];
        b.rt.update(move |s, _| s.scan.blanks.push(Blank { page: page.clone(), tab: id, after: Some(anchor) }));
        b.rt.update(|s, _| restore_blanks(s));
        b.until("the blank page", |s| s.scan.acks.is_empty());
        let after = b.keys();
        assert_eq!(after.len(), 17);
        assert_eq!(after[..5], ks[..5], "the pages before it as they were");
        assert_eq!(after[6..], ks[5..], "and the pages after it");
        assert!(b.rt.state.scan.blanks.is_empty());
        b.rt.update(|s, _| crate::edit::undo(s));
        assert_eq!(b.pages(), 16, "one step");
    }

    #[test]
    fn a_save_waits_for_the_text_then_happens_by_itself() {
        let mut b = bench(feeder(1, false));
        b.open();
        b.rt.update(|s, _| {
            s.scan.source = Source::Feeder;
            s.scan.set.text = false;
        });
        b.scan();
        assert_eq!(b.pages(), 16);
        let (id, key) = b.rt.state.scan.newest.unwrap();
        b.rt.update(move |s, _| {
            s.scan.reading.insert((id, key));
            let i = s.active;
            assert!(!crate::edit::save(s, i, None), "put off");
            assert!(s.scan.save_after.is_some());
            assert!(pill(s).is_some(), "the pill says why");
        });
        assert!(b.rt.state.tab().unwrap().edit.dirty(), "not saved yet");
        b.rt.update(move |s, _| {
            s.scan.reading.remove(&(id, key));
        });
        b.until("the save", |s| s.scan.save_after.is_none() && s.tab().is_some_and(|t| !t.edit.dirty()));
        let path = b.rt.state.tab().unwrap().path.clone();
        assert_eq!(reader_core::Document::open(&path).unwrap().page_count(), 16, "saved with the scanned page");
    }

    #[test]
    fn interleaving_orders() {
        assert_eq!(arrange(6, Order::Interleave), vec![0, 3, 1, 4, 2, 5]);
        assert_eq!(arrange(6, Order::BacksReversed), vec![0, 5, 1, 4, 2, 3]);
        assert_eq!(arrange(5, Order::Interleave), vec![0, 3, 1, 4, 2]);
        assert_eq!(arrange(6, Order::Deinterleave), vec![0, 2, 4, 1, 3, 5]);
    }
}
