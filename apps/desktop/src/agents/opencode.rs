//! OpenCode's client MCP: the app connects out to a local OpenCode server and serves its tools
//! over a WebSocket, one a project in use (OpenCode's MCP registrations are per project, by
//! design). The server is found where OpenCode's own clients look (`service.json`), checked to be
//! OpenCode's process running as this user before its password goes to it, and followed through
//! `/api/event` to learn which projects are in use.

/// Where OpenCode is, from its registration.
#[derive(Clone, Debug)]
pub struct Service {
    pub url: String,
    pub password: Option<String>,
    pub pid: Option<u32>,
}

/// What Settings shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    NotInstalled,
    /// Installed, its server not running.
    NotRunning,
    /// Below the release with client MCP.
    TooOld(String),
    Connecting,
    Connected { projects: usize },
    Failed(String),
}

/// The registration, where OpenCode's clients look (desktop's `local_service.rs` order).
pub fn discover() -> Option<Service> {
    todo!()
}

pub fn status() -> Status {
    todo!()
}

/// Connect (and remember it), or disconnect (and forget it).
pub fn set_connected(on: bool) {
    todo!("{on}")
}
