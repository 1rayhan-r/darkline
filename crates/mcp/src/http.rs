//! The few HTTP/1.1 requests a client of a local agent host makes: a GET for JSON, a GET that stays
//! open for Server-Sent Events, and the WebSocket upgrade (`ws`). Loopback only (no TLS, no
//! proxies, no redirects), so it's a socket and a parser rather than an HTTP client.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

/// A loopback server, and the `Authorization` it's sent with every request.
#[derive(Clone)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub authorization: Option<String>,
}

impl std::fmt::Debug for Server {
    /// Without the credentials.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "http://{}:{}", self.host, self.port)
    }
}

/// A response's head: its status and headers (names lower-cased).
pub struct Head {
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// A head's most bytes: a server that sends more isn't one we want to talk to.
const MAX_HEAD: usize = 64 << 10;

impl Server {
    /// The server at `url` when it's `http` on a loopback address; anything else is refused, so
    /// a credential never leaves the machine.
    pub fn loopback(url: &str, authorization: Option<String>) -> Option<Server> {
        let rest = url.trim_end_matches('/').strip_prefix("http://")?;
        let hostport = rest.split('/').next()?;
        let (host, port) = hostport.rsplit_once(':')?;
        let host = match host {
            "127.0.0.1" | "localhost" | "" | "0.0.0.0" => "127.0.0.1",
            "[::1]" | "::1" => "::1",
            _ => return None,
        };
        Some(Server { host: host.to_string(), port: port.parse().ok()?, authorization })
    }

    /// A connection, with `timeout` on connecting and on each read (none once it's a stream).
    pub fn connect(&self, timeout: Option<Duration>) -> Result<TcpStream, String> {
        let addr: std::net::SocketAddr = match self.host.as_str() {
            "::1" => (std::net::Ipv6Addr::LOCALHOST, self.port).into(),
            _ => (std::net::Ipv4Addr::LOCALHOST, self.port).into(),
        };
        let s = TcpStream::connect_timeout(&addr, timeout.unwrap_or(Duration::from_secs(5))).map_err(|e| e.to_string())?;
        s.set_read_timeout(timeout).map_err(|e| e.to_string())?;
        let _ = s.set_nodelay(true);
        Ok(s)
    }

    /// The request's head: `GET path`, our headers and `extra`.
    pub fn request(&self, path: &str, extra: &[(&str, &str)]) -> String {
        let host = if self.host == "::1" { format!("[::1]:{}", self.port) } else { format!("{}:{}", self.host, self.port) };
        let mut r = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: reader-mcp\r\n");
        if let Some(a) = &self.authorization {
            r.push_str(&format!("Authorization: {a}\r\n"));
        }
        for (k, v) in extra {
            r.push_str(&format!("{k}: {v}\r\n"));
        }
        r.push_str("\r\n");
        r
    }

    /// A GET's body (at most `max` bytes) when it's 200, else why not.
    pub fn get(&self, path: &str, max: usize, timeout: Duration) -> Result<Vec<u8>, String> {
        let mut s = self.connect(Some(timeout))?;
        s.write_all(self.request(path, &[("Accept", "application/json"), ("Connection", "close")]).as_bytes()).map_err(|e| e.to_string())?;
        let mut r = BufReader::new(s);
        let head = read_head(&mut r)?;
        if head.status != 200 {
            return Err(format!("HTTP {}", head.status));
        }
        let mut body = Vec::new();
        Body::of(&head, max).read_to(&mut r, &mut |part| {
            body.extend_from_slice(part);
            true
        })?;
        Ok(body)
    }

    /// A GET that streams Server-Sent Events: each event's `data` (lines joined), until the
    /// server closes it or `on` returns false. Blocks on reads in between.
    pub fn events(&self, path: &str, on: impl FnMut(&str) -> bool) -> Result<(), String> {
        self.events_on(self.connect(None)?, path, on)
    }

    /// [`Server::events`] on a connection the caller made (and can shut down from elsewhere).
    pub fn events_on(&self, mut s: TcpStream, path: &str, mut on: impl FnMut(&str) -> bool) -> Result<(), String> {
        s.write_all(self.request(path, &[("Accept", "text/event-stream")]).as_bytes()).map_err(|e| e.to_string())?;
        let mut r = BufReader::new(s);
        let head = read_head(&mut r)?;
        if head.status != 200 {
            return Err(format!("HTTP {}", head.status));
        }
        let (mut line, mut data) = (Vec::<u8>::new(), String::new());
        let mut go = true;
        // An event's most bytes: one bigger is skipped.
        const MAX_EVENT: usize = 4 << 20;
        Body::of(&head, usize::MAX).read_to(&mut r, &mut |part| {
            for &b in part {
                if b != b'\n' {
                    if line.len() < MAX_EVENT {
                        line.push(b);
                    }
                    continue;
                }
                let l = String::from_utf8_lossy(line.strip_suffix(b"\r").unwrap_or(&line)).into_owned();
                line.clear();
                if l.is_empty() {
                    if !data.is_empty() {
                        go = on(&data);
                        data.clear();
                        if !go {
                            return false;
                        }
                    }
                } else if let Some(d) = l.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    if data.len() < MAX_EVENT {
                        data.push_str(d.strip_prefix(' ').unwrap_or(d));
                    }
                }
            }
            true
        })?;
        Ok(())
    }
}

/// The status line and headers, up to the blank line.
pub fn read_head(r: &mut impl BufRead) -> Result<Head, String> {
    let mut lines = Vec::new();
    let mut size = 0;
    loop {
        let mut l = String::new();
        let n = r.read_line(&mut l).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("the connection closed".into());
        }
        size += n;
        if size > MAX_HEAD {
            return Err("a response head over 64 KiB".into());
        }
        let l = l.trim_end_matches(['\r', '\n']).to_string();
        if l.is_empty() {
            break;
        }
        lines.push(l);
    }
    let status = lines.first().and_then(|l| l.split(' ').nth(1)).and_then(|c| c.parse().ok()).ok_or("not an HTTP response")?;
    let headers = lines.iter().skip(1).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    Ok(Head { status, headers })
}

/// How a body is delimited.
enum Body {
    Length(usize),
    Chunked { max: usize },
    /// To the end of the connection.
    Close { max: usize },
}

impl Body {
    fn of(head: &Head, max: usize) -> Body {
        if head.header("transfer-encoding").is_some_and(|t| t.eq_ignore_ascii_case("chunked")) {
            Body::Chunked { max }
        } else if let Some(n) = head.header("content-length").and_then(|n| n.parse().ok()) {
            Body::Length(n)
        } else {
            Body::Close { max }
        }
    }

    /// Feed the body to `on` as it comes; `on` returns false to stop.
    fn read_to(self, r: &mut impl BufRead, on: &mut impl FnMut(&[u8]) -> bool) -> Result<(), String> {
        let mut buf = vec![0u8; 16 << 10];
        match self {
            Body::Length(n) => {
                let mut left = n;
                while left > 0 {
                    let got = r.read(&mut buf[..left.min(16 << 10)]).map_err(|e| e.to_string())?;
                    if got == 0 {
                        return Err("the body ended early".into());
                    }
                    left -= got;
                    if !on(&buf[..got]) {
                        return Ok(());
                    }
                }
                Ok(())
            }
            Body::Close { max } => {
                let mut total = 0;
                loop {
                    let got = r.read(&mut buf).map_err(|e| e.to_string())?;
                    total += got;
                    if got == 0 || total > max || !on(&buf[..got]) {
                        return if total > max { Err("a body over the limit".into()) } else { Ok(()) };
                    }
                }
            }
            Body::Chunked { max } => {
                let mut total = 0usize;
                loop {
                    let mut size = String::new();
                    if r.read_line(&mut size).map_err(|e| e.to_string())? == 0 {
                        return Ok(());
                    }
                    let n = usize::from_str_radix(size.trim().split(';').next().unwrap_or("").trim(), 16).map_err(|_| "a bad chunk")?;
                    if n == 0 {
                        return Ok(());
                    }
                    total = total.saturating_add(n);
                    if total > max {
                        return Err("a body over the limit".into());
                    }
                    let mut left = n;
                    while left > 0 {
                        let got = r.read(&mut buf[..left.min(16 << 10)]).map_err(|e| e.to_string())?;
                        if got == 0 {
                            return Err("a chunk ended early".into());
                        }
                        left -= got;
                        if !on(&buf[..got]) {
                            return Ok(());
                        }
                    }
                    let mut crlf = String::new();
                    r.read_line(&mut crlf).map_err(|e| e.to_string())?;
                }
            }
        }
    }
}
