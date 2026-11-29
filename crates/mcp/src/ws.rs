//! A WebSocket client (RFC 6455) as an MCP transport: text frames in and out, one JSON-RPC message
//! a frame. Enough for a loopback agent host (OpenCode's client MCP): no extensions, no TLS.

use crate::http::Server;
use crate::{Incoming, Outgoing, Received, Transport};

/// An open WebSocket.
pub struct Socket {}

impl Socket {
    /// Upgrade a GET of `path` on `server` to a WebSocket.
    pub fn connect(server: &Server, path: &str) -> Result<Socket, String> {
        todo!("{server:?}{path}")
    }
}

pub struct Reader {}

pub struct Writer {}

impl Transport for Socket {
    type Rx = Reader;
    type Tx = Writer;
    fn split(self, max_message: usize) -> (Reader, Writer) {
        todo!("{max_message}")
    }
}

impl Incoming for Reader {
    fn recv(&mut self) -> Option<Received> {
        todo!()
    }
}

impl Outgoing for Writer {
    fn send(&self, msg: &str) -> bool {
        todo!("{msg}")
    }
}
