//! The HTTP/1.1 eSCL needs: one request a connection (`Connection: close`), bodies by length,
//! chunked or to the close, over `std::net` with no runtime. Reads wait in short slices so a
//! cancel cuts a long one (a page being scanned) short, without a thread or a hook per request.

use crate::{Cancel, Error, ErrorKind, Result};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// `http://host:port/path`, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Url {
    pub host: String,
    pub port: u16,
    /// Without a trailing slash; `""` for the root.
    pub path: String,
}

/// A host as a URL may name it: letters, digits, dots, hyphens (and an IPv6 address's colons,
/// and its zone after `%`); nothing a request's header could be broken by.
fn host_ok(h: &str) -> bool {
    !h.is_empty() && h.len() <= 253 && h.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'%' | b'_'))
}

/// A path as eSCL's are: `/`-separated segments of RFC 3986's path characters, no `..` segment,
/// no query or fragment, and nothing a request line could be broken by (spaces, control bytes:
/// CR LF would smuggle headers or a second request in).
pub(crate) fn path_ok(p: &str) -> bool {
    p.len() <= 2048
        && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._~!$&'()*+,;=:@%".contains(&b))
        && !p.split('/').any(|seg| seg == "..")
}

impl Url {
    pub fn parse(s: &str) -> Result<Url> {
        let s = s.trim();
        if s.starts_with("https://") {
            return Err(Error::new(ErrorKind::Unsupported, "scanners over HTTPS (eSCL's _uscans) aren't supported yet"));
        }
        let rest = s.strip_prefix("http://").ok_or_else(|| Error::new(ErrorKind::Failed, format!("not an http:// URL: {s}")))?;
        let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (h, after) = v6.split_once(']').ok_or_else(|| Error::new(ErrorKind::Failed, format!("bad address in {s}")))?;
            (h.to_string(), after.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(80))
        } else {
            match authority.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), p.parse().map_err(|_| Error::new(ErrorKind::Failed, format!("bad port in {s}")))?),
                None => (authority.to_string(), 80),
            }
        };
        if host.is_empty() {
            return Err(Error::new(ErrorKind::Failed, format!("no host in {s}")));
        }
        let path = format!("/{}", path.trim_matches('/')).trim_end_matches('/').to_string();
        if !host_ok(&host) || !path_ok(&path) {
            return Err(Error::new(ErrorKind::Failed, format!("not a scanner's address: {}", s.escape_debug())));
        }
        Ok(Url { host, port, path })
    }

    /// The host as a URL writes it (IPv6 in brackets).
    fn authority(&self) -> String {
        if self.host.contains(':') { format!("[{}]:{}", self.host, self.port) } else { format!("{}:{}", self.host, self.port) }
    }

    pub fn to_url(&self) -> String {
        format!("http://{}{}", self.authority(), self.path)
    }
}

pub(crate) struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// How long a connection may take, and an answer; and how big an answer may be.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timeouts {
    pub connect: Duration,
    /// For the whole answer (a page at 600 dpi on a slow scanner takes long).
    pub answer: Duration,
    /// Bytes of body at most: a control endpoint's XML is kilobytes, a page's JPEG megabytes; a
    /// scanner sending more is refused rather than read into memory without end.
    pub max_body: usize,
}

/// Headers an answer may have.
const MAX_HEADERS: usize = 128;
/// Interim (1xx) answers read before the real one, on the same connection.
const MAX_INTERIM: usize = 2;

/// Send `method path` to `url`'s host (`path` absolute, from the root), calling `on_status` as
/// soon as the status line is in (before a page's body has come).
pub(crate) fn request(url: &Url, method: &str, path: &str, body: Option<(&str, &[u8])>, t: Timeouts, cancel: &Cancel, on_status: &mut dyn FnMut(u16)) -> Result<Response> {
    let addrs: Vec<SocketAddr> = (url.host.as_str(), url.port).to_socket_addrs().map_err(|e| offline(url, &e.to_string()))?.collect();
    let mut stream = None;
    let mut last = String::from("no address");
    for a in &addrs {
        match TcpStream::connect_timeout(a, t.connect) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = e.to_string(),
        }
    }
    // Nothing here may break the request apart: a method, path or host with a space or a control
    // byte (an mDNS record's `rs`, a `Location` header) is refused, never written.
    if !method.bytes().all(|b| b.is_ascii_uppercase()) || !path.starts_with('/') || !path_ok(path) || !host_ok(&url.host) || body.is_some_and(|(ty, _)| !ty.bytes().all(|b| b.is_ascii_graphic())) {
        return Err(Error::new(ErrorKind::Failed, format!("{}: a request that isn't one ({method} {})", url.to_url(), path.escape_debug())));
    }
    let mut s = stream.ok_or_else(|| offline(url, &last))?;
    let _ = s.set_nodelay(true);
    // Some scanners behind ipp-usb answer only to a Host of localhost.
    let host = if matches!(url.host.as_str(), "127.0.0.1" | "::1") { format!("localhost:{}", url.port) } else { url.authority() };
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: reader-scan\r\nAccept: */*\r\nConnection: close\r\n");
    if let Some((ty, b)) = body {
        head.push_str(&format!("Content-Type: {ty}\r\nContent-Length: {}\r\n", b.len()));
    } else if method == "POST" {
        head.push_str("Content-Length: 0\r\n");
    }
    head.push_str("\r\n");
    s.set_write_timeout(Some(t.connect)).ok();
    s.write_all(head.as_bytes()).and_then(|_| body.map_or(Ok(()), |(_, b)| s.write_all(b))).map_err(|e| offline(url, &e.to_string()))?;
    let mut r = Reader { s, buf: Vec::new(), pos: 0, end: Instant::now() + t.answer, cancel, url };
    let too_big = || Error::new(ErrorKind::Failed, format!("{}: an answer larger than {} bytes", url.to_url(), t.max_body));
    // Interim answers (100 Continue) come before the real one on the same connection: a few are
    // read past, more are an error.
    let mut interim = 0;
    let (status, headers) = loop {
        let status_line = r.line()?;
        let status: u16 = status_line.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| Error::new(ErrorKind::Failed, format!("{}: not an HTTP answer: {status_line:?}", url.to_url())))?;
        let mut headers = Vec::new();
        loop {
            let l = r.line()?;
            if l.is_empty() {
                break;
            }
            if headers.len() == MAX_HEADERS {
                return Err(Error::new(ErrorKind::Failed, format!("{}: more than {MAX_HEADERS} headers", url.to_url())));
            }
            if let Some((k, v)) = l.split_once(':') {
                headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        if !(100..200).contains(&status) {
            break (status, headers);
        }
        interim += 1;
        if interim > MAX_INTERIM {
            return Err(Error::new(ErrorKind::Failed, format!("{}: interim answers and no real one", url.to_url())));
        }
    };
    on_status(status);
    let get = |n: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.clone());
    let body = if method == "HEAD" || status == 204 || status == 304 {
        Vec::new()
    } else if get("Transfer-Encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        let mut out = Vec::new();
        loop {
            let size_line = r.line()?;
            let size = usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| Error::new(ErrorKind::Failed, format!("{}: bad chunk size {size_line:?}", url.to_url())))?;
            if size == 0 {
                let mut trailers = 0;
                while !r.line()?.is_empty() {
                    trailers += 1;
                    if trailers > MAX_HEADERS {
                        return Err(Error::new(ErrorKind::Failed, format!("{}: more than {MAX_HEADERS} trailers", url.to_url())));
                    }
                }
                break;
            }
            if out.len().saturating_add(size) > t.max_body {
                return Err(too_big());
            }
            out.extend_from_slice(&r.exact(size)?);
            r.line()?;
        }
        out
    } else if let Some(n) = get("Content-Length").and_then(|v| v.parse::<usize>().ok()) {
        if n > t.max_body {
            return Err(too_big());
        }
        r.exact(n)?
    } else {
        r.rest(t.max_body).ok_or_else(too_big)??
    };
    Ok(Response { status, headers, body })
}

fn offline(url: &Url, why: &str) -> Error {
    Error::new(ErrorKind::Offline, format!("the scanner at {} isn't answering ({why})", url.to_url()))
}

struct Reader<'a> {
    s: TcpStream,
    buf: Vec<u8>,
    pos: usize,
    end: Instant,
    cancel: &'a Cancel,
    url: &'a Url,
}

impl Reader<'_> {
    /// More bytes into the buffer; false at the end of the stream.
    fn fill(&mut self) -> Result<bool> {
        // What's been read goes, so the buffer holds what's still to read, not the whole answer.
        if self.pos > 0 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        let mut chunk = [0u8; 64 * 1024];
        loop {
            if self.cancel.is_cancelled() {
                return Err(Error::cancelled());
            }
            let left = self.end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(offline(self.url, "no answer in time"));
            }
            self.s.set_read_timeout(Some(left.min(Duration::from_millis(200)))).ok();
            match self.s.read(&mut chunk) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Ok(true);
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
                Err(e) => return Err(offline(self.url, &e.to_string())),
            }
        }
    }

    fn line(&mut self) -> Result<String> {
        loop {
            if let Some(i) = self.buf[self.pos..].iter().position(|&b| b == b'\n') {
                let l = String::from_utf8_lossy(&self.buf[self.pos..self.pos + i]).trim_end_matches('\r').to_string();
                self.pos += i + 1;
                return Ok(l);
            }
            if self.buf.len() - self.pos > 64 * 1024 {
                return Err(Error::new(ErrorKind::Failed, format!("{}: a header line too long", self.url.to_url())));
            }
            if !self.fill()? {
                return Err(offline(self.url, "the connection closed mid-answer"));
            }
        }
    }

    fn exact(&mut self, n: usize) -> Result<Vec<u8>> {
        while self.buf.len() - self.pos < n {
            if !self.fill()? {
                return Err(offline(self.url, "the connection closed mid-answer"));
            }
        }
        let out = self.buf[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(out)
    }

    /// The rest of the stream, at most `max` bytes (None past it).
    fn rest(&mut self, max: usize) -> Option<Result<Vec<u8>>> {
        loop {
            if self.buf.len() - self.pos > max {
                return None;
            }
            match self.fill() {
                Ok(true) => {}
                Ok(false) => return Some(Ok(self.buf.split_off(self.pos))),
                Err(e) => return Some(Err(e)),
            }
        }
    }
}
