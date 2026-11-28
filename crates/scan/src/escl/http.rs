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
        Ok(Url { host, port, path: format!("/{}", path.trim_matches('/')).trim_end_matches('/').to_string() })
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

/// How long a connection may take, and an answer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timeouts {
    pub connect: Duration,
    /// For the whole answer (a page at 600 dpi on a slow scanner takes long).
    pub answer: Duration,
}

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
    let status_line = r.line()?;
    let status: u16 = status_line.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| Error::new(ErrorKind::Failed, format!("{}: not an HTTP answer: {status_line:?}", url.to_url())))?;
    let mut headers = Vec::new();
    loop {
        let l = r.line()?;
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    // An interim 100 Continue: the real answer follows.
    if status == 100 {
        return request(url, method, path, body, t, cancel, on_status);
    }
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
                while !r.line()?.is_empty() {}
                break;
            }
            out.extend_from_slice(&r.exact(size)?);
            r.line()?;
        }
        out
    } else if let Some(n) = get("Content-Length").and_then(|v| v.parse::<usize>().ok()) {
        r.exact(n)?
    } else {
        r.rest()?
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
        if self.pos > 0 && self.pos == self.buf.len() {
            self.buf.clear();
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

    fn rest(&mut self) -> Result<Vec<u8>> {
        while self.fill()? {}
        Ok(self.buf.split_off(self.pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        let u = Url::parse("http://192.168.1.5:8080/eSCL/").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("192.168.1.5", 8080, "/eSCL"));
        assert_eq!(u.to_url(), "http://192.168.1.5:8080/eSCL");
        let u = Url::parse("http://[fe80::1]/").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.path.as_str(), u.to_url()), ("fe80::1", 80, "", "http://[fe80::1]:80".to_string()));
        assert_eq!(Url::parse("https://x/eSCL").unwrap_err().kind, ErrorKind::Unsupported);
    }
}
