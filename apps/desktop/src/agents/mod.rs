//! Agents working in the window: OpenCode's agent, and other apps' (Claude, Cursor, Codex) through
//! a local MCP server. They get the same tools (`live`), whose effects run on the UI thread
//! between frames, and reach the app over a transport for `reader-mcp`'s core: `opencode`
//! connects out to a local OpenCode (its client MCP, one socket a project), `local` listens on a
//! private same-user socket that the app's own binary relays to as a stdio server (`--mcp`).
//!
//! Nothing here runs before the first frame, or at all unless the person connected OpenCode or
//! switched the local server on. Idle while connected: threads blocked on reads.

pub mod live;
pub mod local;
pub mod opencode;
mod peer;
pub mod view;

use crate::app::App;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
    /// Which session works in which tab (by tab id): one at a time, until it goes quiet.
    pub owners: HashMap<u64, Session>,
    /// What the strip says: the session, its tab, and the agent's own words.
    pub working: Option<Working>,
    /// Rectangles an agent points at (`show`): its tab, page and rectangles (page points). Not saved.
    pub pointers: Option<(u64, usize, Vec<[f32; 4]>)>,
    /// Each tab's edits made by agents, as history ranges: Undo names them, an agent undoes its own.
    pub steps: HashMap<u64, Vec<Step>>,
    /// Opens waiting for their document, answered once it's in (`poll`).
    pub(crate) opening: Vec<(u64, live::Reply)>,
    /// Undo's title in the menus, while the top of the history is an agent's.
    undo_title: Option<String>,
}

pub struct Working {
    pub session: Session,
    pub tab: u64,
    pub message: Option<String>,
    pub at: Instant,
}

pub struct Step {
    pub start: usize,
    pub end: usize,
    pub label: String,
    pub session: Session,
}

/// How long after an agent's last call the strip stays, and its document stays its own.
const QUIET: Duration = Duration::from_secs(12);

/// Calls' work for the UI thread, from the transports' workers.
static QUEUE: Mutex<Vec<live::Request>> = Mutex::new(Vec::new());

pub(crate) fn submit(r: live::Request) {
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(r);
    crate::ocr::wake();
}

/// Kept in Rune's prefs: OpenCode connected, the local server on.
pub(crate) const PREF_OPENCODE: &str = "agents-opencode";
pub(crate) const PREF_LOCAL: &str = "agents-local";

pub fn pref(key: &str) -> bool {
    rune::prefs::Prefs::open(crate::brand::BUNDLE_ID).get(key).unwrap_or(false)
}

pub fn set_pref(key: &str, on: bool) {
    if let Err(e) = rune::prefs::Prefs::open(crate::brand::BUNDLE_ID).set(key, &on) {
        tracing::warn!("couldn't keep {key}: {e:?}");
    }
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

/// Requests waiting for the UI thread, and the strip going quiet; true when the view changed.
pub fn poll(s: &mut App, tx: &mut rune::Tx) -> bool {
    let mut changed = opencode::news() | local::news();
    let requests = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
    for r in requests {
        live::run(s, r);
        changed = true;
    }
    changed |= live::opened(s);
    if let Some(w) = &s.agents.working {
        let quiet = w.at.elapsed();
        if quiet >= QUIET && !s.agents.stopped.contains(&w.session) {
            let session = w.session.clone();
            s.agents.working = None;
            s.agents.pointers = None;
            s.agents.owners.retain(|_, o| *o != session);
            changed = true;
        } else if quiet < QUIET {
            tx.wake_after(QUIET - quiet);
        }
    }
    changed | undo_title(s)
}

/// An agent is working now (Edit ▸ Stop the agent).
pub fn working(s: &App) -> bool {
    s.agents.working.as_ref().is_some_and(|w| !s.agents.stopped.contains(&w.session))
}

/// The strip's agent is stopped (Edit ▸ Resume the agent).
pub fn stopped_now(s: &App) -> bool {
    s.agents.working.as_ref().is_some_and(|w| s.agents.stopped.contains(&w.session))
}

/// Stop a session: its later calls are refused until [`resume`]; the strip says so.
pub fn stop(s: &mut App) {
    let Some(w) = &mut s.agents.working else { return };
    if !s.agents.stopped.contains(&w.session) {
        s.agents.stopped.push(w.session.clone());
    }
    w.at = Instant::now();
    s.agents.pointers = None;
    s.mark_dirty();
}

pub fn resume(s: &mut App) {
    let Some(w) = &s.agents.working else { return };
    let session = w.session.clone();
    s.agents.stopped.retain(|x| *x != session);
    s.agents.working = None;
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
