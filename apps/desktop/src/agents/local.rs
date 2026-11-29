//! The local MCP server for other agents (Claude Desktop, Cursor, Codex): a private same-user socket
//! the app listens on while the person has it switched on, and the app's own binary in MCP mode
//! (`--mcp`), which a client starts as a stdio server and which relays to that socket, opening
//! the app if it isn't running.
//!
//! The socket: macOS and Linux, a Unix socket in a folder only this user can enter (0700), each
//! peer's user checked; Windows, a named pipe only this user can open, remote clients refused.

/// Listen while switched on; stop listening (and remove the socket) when switched off.
pub fn set_enabled(on: bool) {
    todo!("{on}")
}

/// `--mcp`: serve stdio, relaying to the running app. Returns the process's exit code.
pub fn bridge() -> i32 {
    todo!()
}
