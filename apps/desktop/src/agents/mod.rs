//! Agents working in the window: OpenCode's agent, and other apps' (Claude, Cursor, Codex) through
//! a local MCP server. They get the same tools (`live`), whose effects run on the UI thread
//! between frames, and reach the app over a transport for `reader-mcp`'s core: `opencode`
//! connects out to a local OpenCode (its client MCP, one socket a project), `local` listens on a
//! private same-user socket that the app's own binary relays to as a stdio server (`--mcp`).
//!
//! Nothing here runs before the first frame, or at all unless the person connected OpenCode or
//! switched the local server on. Idle while connected: threads blocked on reads.

pub mod grid;
pub mod live;
pub mod local;
pub mod opencode;
mod peer;
pub mod view;

use crate::app::App;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Settings' Agents page.
pub const SETTINGS: crate::settings::Page = crate::settings::Page { id: "agents", title: reader_i18n::t::agents_section, icon: &rune_theme_opencode::icons::MCP, shown: |_| true, view: view::page };

/// Who's calling: one session of an agent host. Stop, and one session per document, go by it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Session {
    pub host: Host,
    /// OpenCode's session id, or the local connection's number.
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    OpenCode,
    /// A local client, by the name it gave (`clientInfo.name`).
    Local(String),
}

impl Session {
    /// The agent's name as the person knows it.
    pub fn name(&self) -> String {
        match &self.host {
            Host::OpenCode => "OpenCode".into(),
            Host::Local(n) => {
                let l = n.to_ascii_lowercase();
                // The names the well-known clients send, as their apps call themselves.
                let known = [("claude", "Claude"), ("cursor", "Cursor"), ("codex", "Codex"), ("opencode", "OpenCode"), ("windsurf", "Windsurf"), ("zed", "Zed")];
                known.iter().find(|(k, _)| l.contains(k)).map_or_else(|| if n.is_empty() { "An agent".into() } else { n.clone() }, |(_, v)| (*v).into())
            }
        }
    }
}

/// The app's agent state, on the UI thread.
#[derive(Default)]
pub struct Agents {
    /// Sessions the person stopped: their calls are refused until Resume.
    pub stopped: Vec<Session>,
    /// Which session works in which tab (by tab id): one at a time, until it goes quiet there.
    pub owners: HashMap<u64, Owner>,
    /// What the pill says: the session, its tab, and the agent's own words.
    pub working: Option<Working>,
    /// The working agent has made no call for `IDLE`: its pill shows just its name and Stop.
    pub idle: bool,
    /// The working agent's latest call was less than `ACT` ago: its grid plays the call's figure.
    pub acting: bool,
    /// The window can't be seen (hidden, minimised, covered whole or on another desktop, as
    /// `Tx::window_visible` says): the grid holds still and a new step lands at once. Seen but not
    /// in front, beside the agent's terminal say, it is as alive as in front.
    pub unseen: bool,
    /// Just stopped: the pose its grid was moving in, fading away over the stop square, and when.
    pub fading: Option<(grid::Pose, Instant)>,
    /// Rectangles an agent points at (`show`): its tab, page and rectangles (page points). Not saved.
    pub pointers: Option<(u64, usize, Vec<[f32; 4]>)>,
    /// The pill left before its agent had been quiet for `QUIET`: what it points at stays until then.
    unpoint: Option<Instant>,
    /// The pill's step as a screen reader last heard it.
    said: Option<String>,
    /// Each tab's edits made by agents, as history ranges: Undo names them, an agent undoes its own.
    pub steps: HashMap<u64, Vec<Step>>,
    /// Opens waiting for their document, answered once it's in (`poll`), at the page asked for.
    pub(crate) opening: Vec<(u64, Option<usize>, live::Reply)>,
    /// Undo's title in the menus, while the top of the history is an agent's.
    undo_title: Option<String>,
    /// An agent's request for a file's password, in the password dialog until it's answered.
    pub password: Option<PasswordAsk>,
    /// A session's scan: where its pages go (a tab, from this history index), and the scan row's
    /// page count before it.
    pub(crate) scanning: Option<Scanning>,
}

pub(crate) struct Scanning {
    pub session: Session,
    pub tab: Option<u64>,
    pub from: usize,
    pub count: usize,
    /// Blank pages the row had left out before.
    pub blanks: usize,
}

pub struct PasswordAsk {
    pub(crate) id: u64,
    pub session: Session,
    pub path: std::path::PathBuf,
    pub(crate) reply: live::Reply,
    /// The dialog's field has had the keyboard (again after a wrong password).
    pub focused: bool,
    pub wrong: bool,
}

pub struct Owner {
    pub session: Session,
    /// Its latest call in the tab: past `QUIET` the tab is free, whichever session the pill shows.
    pub at: Instant,
}

pub struct Working {
    pub session: Session,
    pub tab: u64,
    pub message: Option<String>,
    pub at: Instant,
    /// What its latest call did, for the grid.
    pub figure: grid::Figure,
    /// Its turn ended (OpenCode says so of its sessions), how and when: the grid's check or its
    /// exclamation mark, and the pill leaves.
    pub ended: Option<(Ended, Instant)>,
    /// An edit of its just landed (which, counted) and when: the grid rings once (`grid::RING`).
    pub landed: Option<(u32, Instant)>,
}

/// How an agent's turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Done,
    Failed,
}

pub struct Step {
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub session: Session,
}

/// How long after an agent's last call the pill stays, and its document stays its own.
pub(crate) const QUIET: Duration = Duration::from_secs(12);
/// How long after its last call the pill keeps the agent's latest action.
const IDLE: Duration = Duration::from_secs(5);
/// How long a call's figure plays before the grid breathes: a loop or two of it. A call takes
/// milliseconds; this is the person's time to see what it did.
const ACT: Duration = Duration::from_millis(2500);
/// How long the pill says Done before it leaves: time to read one word.
const DONE: Duration = Duration::from_millis(1800);

/// Calls' work for the UI thread, from the transports' workers.
static QUEUE: Mutex<Vec<live::Request>> = Mutex::new(Vec::new());

pub(crate) fn submit(r: live::Request) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(r);
    crate::ocr::wake();
}

/// In the settings file: OpenCode connected, the local server on (both off unless set).
pub(crate) const PREF_OPENCODE: &str = "agents.opencode";
pub(crate) const PREF_LOCAL: &str = "agents.local";

pub fn pref(key: &str) -> bool {
    crate::config::switch(key).unwrap_or(false)
}

pub fn set_pref(key: &str, on: bool) {
    crate::config::set(key, on.then_some(true));
}

/// After the first frame: what the person switched on last time, on its own thread (reading
/// OpenCode's registration and the prefs touch the disk).
pub fn start() {
    let _ = std::thread::Builder::new().name("agents-start".into()).spawn(|| {
        if pref(PREF_OPENCODE) {
            opencode::start();
        }
        if pref(PREF_LOCAL) {
            local::start();
        }
    });
}

/// Connect OpenCode (remembered), or disconnect it.
pub fn set_opencode(on: bool) {
    set_pref(PREF_OPENCODE, on);
    if on { opencode::start() } else { opencode::stop() }
}

/// Switch the local server on (remembered) or off.
pub fn set_local(on: bool) {
    set_pref(PREF_LOCAL, on);
    if on { local::start() } else { local::stop() }
}

/// Requests waiting for the UI thread, and the pill's times (its figure, its words, its leaving);
/// true when the view changed.
pub fn poll(s: &mut App, tx: &mut rune::Tx) -> bool {
    let shown = view::line(s);
    let mut changed = opencode::news() | local::news();
    // Rune polls once as the window goes out of sight and once as it comes back.
    let unseen = !tx.window_visible();
    changed |= std::mem::replace(&mut s.agents.unseen, unseen) != unseen;
    let requests = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
    for r in requests {
        live::run(s, r);
        changed = true;
    }
    changed |= live::opened(s);
    for (id, how) in opencode::ended() {
        let ours = |x: &Session| x.host == Host::OpenCode && x.id == id;
        match how {
            Some(how) => {
                if let Some(w) = s.agents.working.as_mut().filter(|w| ours(&w.session) && w.ended.is_none()) {
                    w.ended = Some((how, Instant::now()));
                    changed = true;
                }
            }
            // Interrupted (stopped in OpenCode, or asked something else): nothing to say, so its
            // pill goes. One stopped here stays, with Undo its changes.
            None => {
                if s.agents.working.as_ref().is_some_and(|w| ours(&w.session) && !s.agents.stopped.contains(&w.session)) {
                    leave(s);
                    changed = true;
                }
            }
        }
        // Its turn is over, so its documents are free: the person's next request, often a new
        // session, works in them at once rather than being refused until the pill goes quiet.
        s.agents.owners.retain(|_, o| !ours(&o.session));
    }
    let now = Instant::now();
    // When the pill leaves, and when it next changes before that (its figure, its words). Done, it
    // leaves soon; failed or quiet, after `QUIET`; stopped or waiting for the person, it stays.
    let times = s.agents.working.as_ref().filter(|w| !s.agents.stopped.contains(&w.session)).map(|w| {
        let leaves = match w.ended {
            Some((Ended::Done, at)) => Some(at + DONE),
            Some((Ended::Failed, at)) => Some(at + QUIET),
            None if asking(s, w) => None,
            None => Some(w.at + QUIET),
        };
        (leaves, [ACT, IDLE].into_iter().map(|d| w.at + d).chain(leaves).filter(|at| *at > now).min())
    });
    match times {
        Some((Some(at), _)) if at <= now => {
            leave(s);
            changed = true;
        }
        Some((_, Some(next))) => tx.wake_after(next - now),
        _ => {}
    }
    let idle = s.agents.working.as_ref().is_some_and(|w| w.at.elapsed() >= IDLE);
    changed |= std::mem::replace(&mut s.agents.idle, idle) != idle;
    let acting = s.agents.working.as_ref().is_some_and(|w| w.at.elapsed() < ACT);
    changed |= std::mem::replace(&mut s.agents.acting, acting) != acting;
    if let Some((_, at)) = s.agents.fading {
        match grid::FADE.checked_sub(at.elapsed()).filter(|left| !left.is_zero()) {
            Some(left) => tx.wake_after(left),
            // Faded: its loops go too, so the stopped grid draws nothing more.
            None => {
                s.agents.fading = None;
                changed = true;
            }
        }
    }
    if let Some((_, at)) = s.agents.working.as_ref().and_then(|w| w.landed) {
        match grid::RING.checked_sub(at.elapsed()).filter(|left| !left.is_zero()) {
            Some(left) => tx.wake_after(left),
            // Rung: its dots go.
            None => {
                if let Some(w) = &mut s.agents.working {
                    w.landed = None;
                }
                changed = true;
            }
        }
    }
    if let Some(at) = s.agents.unpoint {
        match at.checked_duration_since(now).filter(|left| !left.is_zero()) {
            Some(left) => tx.wake_after(left),
            None => {
                s.agents.unpoint = None;
                s.agents.pointers = None;
                changed = true;
            }
        }
    }
    crate::sounds::agent(s, tx);
    changed |= undo_title(s);
    let line = view::line(s);
    // No input caused this, so it would all land at once: the pill's width glides to a new
    // step's words, and it leaves fading (`view::pill`). It still appears whole. Out of sight
    // nothing moves: a new step is there whole when the window shows again.
    if shown.is_some() && shown != line && !s.agents.unseen {
        tx.animated();
    }
    // A screen reader hears each new step, never the grid's frames.
    let step = line.as_ref().and_then(view::spoken);
    if step != s.agents.said {
        if let Some(words) = &step {
            tx.announce(words.clone(), rune::LiveRegion::Polite);
        }
        s.agents.said = step;
    }
    changed
}

/// The pill goes: its agent isn't shown working, its documents are free, and what it points at
/// stays as long as it would have (`QUIET` from its last call).
pub(crate) fn leave(s: &mut App) {
    let Some(w) = s.agents.working.take() else { return };
    s.agents.fading = None;
    s.agents.owners.retain(|_, o| o.session != w.session);
    s.agents.unpoint = s.agents.pointers.as_ref().map(|_| w.at + QUIET);
    s.mark_dirty();
}

/// An agent has control of a window: working, not stopped, its turn not over (Edit ▸ Stop the
/// agent, Esc, its sounds).
pub fn working(s: &App) -> bool {
    s.agents.working.as_ref().is_some_and(|w| w.ended.is_none() && !s.agents.stopped.contains(&w.session))
}

/// The working agent waits for the person: for a file's password.
pub(crate) fn asking(s: &App, w: &Working) -> bool {
    s.agents.password.as_ref().is_some_and(|p| p.session == w.session)
}

/// The strip's agent is stopped (Edit ▸ Resume the agent).
pub fn stopped_now(s: &App) -> bool {
    s.agents.working.as_ref().is_some_and(|w| s.agents.stopped.contains(&w.session))
}

/// Stop a session: its later calls are refused until [`resume`]; the strip says so.
pub fn stop(s: &mut App) {
    // Its turn over, there's nothing to stop.
    let Some(w) = s.agents.working.as_ref().filter(|w| w.ended.is_none()) else { return };
    // What its grid was moving in fades away over the stop square (`grid::grid`).
    let from = view::pose(s, w);
    if matches!(from, grid::Pose::Acting(_) | grid::Pose::Breathing) {
        s.agents.fading = Some((from, Instant::now()));
    }
    let Some(w) = &mut s.agents.working else { return };
    if !s.agents.stopped.contains(&w.session) {
        s.agents.stopped.push(w.session.clone());
    }
    w.at = Instant::now();
    let session = w.session.clone();
    s.agents.pointers = None;
    // Its scan stops (the pages so far kept).
    if s.agents.scanning.as_ref().is_some_and(|sc| sc.session == session) {
        crate::scan::agent_stop(s);
    }
    // A password it waits for isn't asked any more.
    if s.agents.password.as_ref().is_some_and(|p| p.session == session) {
        live::decline_password(s);
    }
    s.mark_dirty();
}

pub fn resume(s: &mut App) {
    let Some(w) = &s.agents.working else { return };
    let session = w.session.clone();
    s.agents.stopped.retain(|x| *x != session);
    s.agents.working = None;
    s.agents.fading = None;
    s.mark_dirty();
}

/// A host disconnected: its agent can't call any more, so it isn't shown working, a password it
/// waits for isn't asked, and the documents it held are free (else the pill stays until `QUIET`).
pub fn let_go(s: &mut App, host: &Host) {
    if s.agents.password.as_ref().is_some_and(|p| p.session.host == *host) {
        live::decline_password(s);
    }
    if s.agents.working.as_ref().is_some_and(|w| w.session.host == *host) {
        s.agents.working = None;
        s.agents.pointers = None;
        s.agents.fading = None;
    }
    s.agents.owners.retain(|_, o| o.session.host != *host);
    s.agents.stopped.retain(|x| x.host != *host);
    s.mark_dirty();
}

/// Undo the stopped session's edits in its document, all of them that are still on top.
pub fn undo_stopped(s: &mut App) {
    let Some(w) = &s.agents.working else { return };
    let (session, tab) = (w.session.clone(), w.tab);
    while live::undo_own(s, tab, &session).is_ok() {}
    s.mark_dirty();
}

/// The menus' Undo names an agent's edit while one is on top of the shown document's history.
fn undo_title(s: &mut App) -> bool {
    let title = s.tab().and_then(|t| {
        let len = t.edit.editor.as_ref()?.doc.history().len();
        let step = s.agents.steps.get(&t.id)?.last().filter(|st| st.end == len)?;
        Some(reader_i18n::t::agents_undo_title(step.session.name(), &step.label))
    });
    if title == s.agents.undo_title {
        return false;
    }
    s.agents.undo_title = title.clone();
    *UNDO_TITLE.lock().unwrap_or_else(|e| e.into_inner()) = title;
    crate::menu::refresh();
    true
}

static UNDO_TITLE: Mutex<Option<String>> = Mutex::new(None);

/// Undo's title when an agent's edit is next (`menu.rs`).
pub fn undo_title_now() -> Option<String> {
    UNDO_TITLE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::live::{Action, Request, run};
    use super::view::State;
    use super::{Ended, Host, Session, let_go, resume, stop, undo_stopped};
    use crate::app::App;
    use reader_ops::edit::annots::Shape;

    /// One page with a line of text.
    fn pdf(text: &str) -> Vec<u8> {
        let content = format!("BT /F1 24 Tf 72 700 Td ({text}) Tj ET");
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut at = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in at {
            out.extend(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    fn ask(s: &mut App, who: &Session, action: Action) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        run(s, Request { session: who.clone(), action, reply: tx });
        rx.try_recv().expect("answered on the spot").map(|_| ())
    }

    fn highlight(doc: u64, rev: u64) -> Action {
        let (id, date) = reader_ops::edit::annots::stamp();
        let markup = crate::edit::markup::mark(Shape::Highlight(vec![[72.0, 80.0, 220.0, 100.0]]), 0);
        Action::Apply { doc, rev, label: "Mark".into(), ops: vec![reader_ops::edit::Op::AddMarkup { page: 0, markup, id, date }], sources: Vec::new(), first_source: 1 }
    }

    /// The person stays in control of an agent: its edits are refused once the document moved on
    /// under it, another session can't take a document it works in, Stop refuses its next calls,
    /// Undo its changes takes back only what it did, and Resume lets it go on; disconnected, it's
    /// shown working no more and lets go of the document.
    #[test]
    fn stop_refuses_the_session_and_undo_takes_back_its_edits() {
        // The app's folders under a scratch root: set for this test run again in a process of its
        // own, never in the suite's, where the other tests find theirs (the print spool, say) from
        // the environment as they run, and this one's root would go from under them.
        let Some(root) = std::env::var_os("RUNE_DIRS_ROOT").map(std::path::PathBuf::from) else {
            let dir = std::env::temp_dir().join(format!("reader-agents-{}", std::process::id()));
            let name = "agents::tests::stop_refuses_the_session_and_undo_takes_back_its_edits";
            let o = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name, "--test-threads", "1"]).env("RUNE_DIRS_ROOT", dir.join("root")).output().unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            let out = String::from_utf8_lossy(&o.stdout);
            assert!(o.status.success() && out.contains("1 passed"), "{out}{}", String::from_utf8_lossy(&o.stderr));
            return;
        };
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("a.pdf");
        std::fs::write(&file, pdf("Hello agents")).unwrap();
        let mut s = crate::app::init();
        s.headless = true;
        s.open_path(file);
        // The test runner's own arguments may have opened tabs of their own.
        let i = s.tabs.iter().position(|t| t.path.ends_with("a.pdf")).unwrap();
        assert!(s.tabs[i].doc.is_some(), "not opened: {:?}", s.tabs[i].error);
        let doc = s.tabs[i].id;
        let a = Session { host: Host::OpenCode, id: "a".into() };
        let b = Session { host: Host::OpenCode, id: "b".into() };
        ask(&mut s, &a, highlight(doc, 0)).unwrap();
        // Its pill says the step, and the edit that landed rings its grid.
        let said = |s: &App| super::view::line(s).map(|l| (l.state, l.words));
        assert_eq!(said(&s), Some((State::Working, reader_i18n::t::agents_step_reading().to_string())));
        assert!(s.agents.working.as_ref().is_some_and(|w| w.landed.is_some()), "an edit landed without its ring");
        assert!(ask(&mut s, &a, highlight(doc, 0)).unwrap_err().contains("changed"), "an edit made against an older rev");
        assert!(ask(&mut s, &b, highlight(doc, 1)).is_err(), "a second session in the same document");
        stop(&mut s);
        assert_eq!(said(&s).map(|l| l.0), Some(State::Stopped));
        assert!(ask(&mut s, &a, Action::Status).unwrap_err().contains("stopped"));
        undo_stopped(&mut s);
        assert_eq!(s.tabs[i].edit.editor.as_ref().map_or(0, |e| e.doc.history().len()), 0, "its edit taken back");
        resume(&mut s);
        ask(&mut s, &a, Action::Status).unwrap();
        password_requests(&mut s, &root, &a);
        let rev = |s: &App| s.tabs[i].edit.rev();
        let at = rev(&s);
        ask(&mut s, &a, highlight(doc, at)).unwrap();
        // Its turn ended in an error: the pill says so, and there's nothing left to stop.
        s.agents.working.as_mut().unwrap().ended = Some((Ended::Failed, std::time::Instant::now()));
        assert_eq!(said(&s).map(|l| l.0), Some(State::Failed));
        stop(&mut s);
        assert!(s.agents.stopped.is_empty(), "stopped an agent whose turn was over");
        let_go(&mut s, &Host::OpenCode);
        assert!(s.agents.working.is_none(), "still shown working after Disconnect");
        let other = Session { host: Host::Local("other".into()), id: "local-1".into() };
        let at = rev(&s);
        ask(&mut s, &other, highlight(doc, at)).unwrap();
        // A session quiet in a document frees it though another session's read took the pill
        // meanwhile: its claim was kept for good, refusing every later session's edits.
        let c = Session { host: Host::OpenCode, id: "c".into() };
        ask(&mut s, &c, Action::Snapshot { doc }).unwrap();
        s.agents.owners.get_mut(&doc).unwrap().at -= super::QUIET;
        let at = rev(&s);
        ask(&mut s, &c, highlight(doc, at)).unwrap();
        // A save starts the history again: the rev still moves on, so an agent's older rev never
        // matches again, and its steps go with that history (its undo took back the person's
        // edit made after the save).
        assert!(crate::edit::save(&mut s, i, None));
        assert!(rev(&s) > at + 1, "the rev came round again after a save");
        crate::edit::editor_at(&mut s, i).unwrap();
        let (id, date) = reader_ops::edit::annots::stamp();
        let markup = crate::edit::markup::mark(Shape::Highlight(vec![[72.0, 120.0, 220.0, 140.0]]), 0);
        crate::edit::apply_to(&mut s, i, reader_ops::edit::Op::AddMarkup { page: 0, markup, id, date }).unwrap();
        assert!(ask(&mut s, &c, Action::Undo { doc }).is_err(), "the agent's undo took back the person's edit");
        // The pill leaving (its turn done, or quiet) frees its document.
        ask(&mut s, &c, Action::Snapshot { doc }).unwrap();
        super::leave(&mut s);
        assert!(s.agents.working.is_none() && !s.agents.owners.values().any(|o| o.session == c), "the pill left and its document stayed taken");
    }

    /// Calls' work waiting for the UI thread, done.
    fn drain(s: &mut App) {
        for r in std::mem::take(&mut *super::QUEUE.lock().unwrap()) {
            run(s, r);
        }
    }

    /// An agent's password request: the password the person gives opens the file (a wrong one is
    /// refused in the dialog) and is remembered for it, Cancel declines, and one nobody answers
    /// times out (at once here) and its dialog goes. Each waits on the dialog, never the clock.
    fn password_requests(s: &mut App, dir: &std::path::Path, who: &Session) {
        use reader_mcp::pdf::Asked;
        let file = dir.join("locked.pdf");
        let doc = reader_ops::edit::open(std::sync::Arc::new(reader_ops::Bytes::Owned(pdf("Locked"))), None, None).unwrap();
        let o = reader_ops::edit::SaveOptions { mode: reader_ops::edit::SaveMode::Rewrite, encrypt: Some(crate::edit::document::encryption("pw")), new_file: true, ..Default::default() };
        doc.save(&file, false, &o).unwrap();
        let ask = |s: &mut App, answer: fn(&mut App)| {
            let (w, f) = (who.clone(), file.clone());
            let t = std::thread::spawn(move || super::live::ask_password_for(&w, None, &f, std::time::Duration::MAX));
            while s.agents.password.is_none() {
                drain(s);
                std::thread::yield_now();
            }
            answer(s);
            let r = t.join().unwrap();
            drain(s);
            r.map(|p| p.to_string())
        };
        let r = ask(s, |s| {
            s.edit.dc.ask = rune::TextEdit::new("wrong");
            super::live::give_password(s);
            assert!(s.agents.password.as_ref().is_some_and(|p| p.wrong), "a wrong password was taken");
            s.edit.dc.ask = rune::TextEdit::new("pw");
            super::live::give_password(s);
        });
        assert_eq!(r, Ok("pw".to_string()));
        assert_eq!(crate::edit::document::password(&file).as_deref(), Some("pw"), "not remembered for the file");
        assert_eq!(ask(s, super::live::decline_password), Err(Asked::Declined));
        // The request and its forgetting are both queued once it has timed out: run one at a time,
        // the dialog shows, then goes.
        let (w, f) = (who.clone(), file.clone());
        let r = std::thread::spawn(move || super::live::ask_password_for(&w, None, &f, std::time::Duration::ZERO)).join().unwrap();
        assert_eq!(r.map(|p| p.to_string()), Err(Asked::TimedOut));
        let mut queued = std::mem::take(&mut *super::QUEUE.lock().unwrap()).into_iter();
        run(s, queued.next().expect("the request queued"));
        assert!(s.agents.password.is_some(), "no dialog for the request");
        queued.for_each(|r| run(s, r));
        assert!(s.agents.password.is_none(), "the dialog stayed after it timed out");
    }
}
