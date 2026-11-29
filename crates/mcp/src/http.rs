//! The few HTTP/1.1 requests a client of a local agent host makes: a GET for JSON, and a GET that
//! stays open for Server-Sent Events. Loopback only (no TLS, no proxies, no redirects), so it's a
//! socket and a parser, not an HTTP client.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// A loopback server: `http://127.0.0.1:4096` (or `localhost`, `[::1]`), and what to send it.
#[derive(Clone, Debug)]
pub struct Server {
    pub host: String,
    pub port: u16,
    /// Sent as `Authorization` with every request (`Basic ...`).
    pub authorization: Option<String>,
}

impl Server {
    /// The server at `url` if it's a loopback `http` address; anything else is refused.
    pub fn loopback(url: &str, authorization: Option<String>) -> Option<Server> {
        todo!("{url}{authorization:?}")
    }

    /// A GET's body (at most `max` bytes), or why not.
    pub fn get(&self, path: &str, max: usize, timeout: Duration) -> Result<Vec<u8>, String> {
        todo!("{path}{max}{timeout:?}")
    }

    /// A GET that streams Server-Sent Events: each event's `data`, until the server closes it
    /// or `on` returns false.
    pub fn events(&self, path: &str, on: impl FnMut(&str) -> bool) -> Result<(), String> {
        todo!("{path}")
    }
}
