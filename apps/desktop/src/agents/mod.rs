//! Agents working in the window: OpenCode's agent, and other apps' (Claude, Cursor, Codex) through
//! a local MCP server. They get the same tools (`live`), run on the UI thread between frames, and
//! reach the app over a transport for `reader-mcp`'s core: `opencode` connects out to a local
//! OpenCode (its client MCP, one socket a project), `local` listens on a private same-user socket
//! that the app's own binary relays to as a stdio server (`--mcp`).
//!
//! Nothing here runs before the first frame, or at all unless the person connected OpenCode or
//! switched the local server on. Idle while connected: threads blocked on reads.

pub mod live;
pub mod local;
pub mod opencode;
mod peer;
pub mod view;

use std::collections::HashMap;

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

/// The app's agent state, on the UI thread.
#[derive(Default)]
pub struct Agents {
    /// Sessions the person stopped: their calls are refused until Resume.
    pub stopped: Vec<Session>,
    /// Which session works in which tab (by tab id): one at a time.
    pub owners: HashMap<u64, Session>,
    /// What the strip says: the session, its tab, and the agent's own words.
    pub working: Option<Working>,
}

pub struct Working {
    pub session: Session,
    pub tab: u64,
    pub message: String,
}

/// After the first frame: what the person switched on last time.
pub fn start() {
    todo!()
}

/// Requests waiting for the UI thread; true when the view changed.
pub fn poll(s: &mut crate::app::App) -> bool {
    todo!("{}", s.tabs.len())
}

/// Stop a session: its running call ends and later ones are refused until [`resume`].
pub fn stop(s: &mut crate::app::App, session: &Session) {
    todo!("{session:?}{}", s.tabs.len())
}

pub fn resume(s: &mut crate::app::App, session: &Session) {
    todo!("{session:?}{}", s.tabs.len())
}
