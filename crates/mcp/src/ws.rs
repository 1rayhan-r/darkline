//! A WebSocket client (RFC 6455) as an MCP transport: one JSON-RPC message a text frame. Enough for
//! a loopback agent host (OpenCode's client MCP): no extensions, no TLS. The reading half blocks
//! on the socket and answers pings; the writing half shares the socket behind a lock, so workers
//! answer while the reader waits.

use crate::http::{Server, read_head};
use crate::{Incoming, Outgoing, Received, Transport};
use base64::Engine;
use std::io::{BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

/// An open WebSocket.
pub struct Socket {
    reader: BufReader<TcpStream>,
    writer: Arc<Mutex<TcpStream>>,
}

impl Socket {
    /// Upgrade a GET of `path` on `server` to a WebSocket.
    pub fn connect(server: &Server, path: &str) -> Result<Socket, String> {
        let stream = server.connect(Some(std::time::Duration::from_secs(10)))?;
        let key = base64::engine::general_purpose::STANDARD.encode(random16());
        let req = server.request(path, &[("Upgrade", "websocket"), ("Connection", "Upgrade"), ("Sec-WebSocket-Key", &key), ("Sec-WebSocket-Version", "13")]);
        (&stream).write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        let head = read_head(&mut reader)?;
        if head.status != 101 {
            return Err(format!("HTTP {}", head.status));
        }
        let expect = base64::engine::general_purpose::STANDARD.encode(sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
        if head.header("sec-websocket-accept") != Some(expect.as_str()) {
            return Err("not a WebSocket upgrade".into());
        }
        // Open now: reads block until a message comes.
        stream.set_read_timeout(None).map_err(|e| e.to_string())?;
        Ok(Socket { reader, writer: Arc::new(Mutex::new(stream)) })
    }

    /// Close it from another thread: the reader's next read ends.
    pub fn closer(&self) -> Closer {
        Closer(self.writer.clone())
    }
}

/// Ends a socket's reads from elsewhere (Disconnect, Stop for good).
#[derive(Clone)]
pub struct Closer(Arc<Mutex<TcpStream>>);

impl Closer {
    pub fn close(&self) {
        let s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = frame(&s, 0x8, &[]);
        let _ = s.shutdown(std::net::Shutdown::Both);
    }
}

pub struct Reader {
    reader: BufReader<TcpStream>,
    writer: Arc<Mutex<TcpStream>>,
    max: usize,
}

pub struct Writer(Arc<Mutex<TcpStream>>);

impl Transport for Socket {
    type Rx = Reader;
    type Tx = Writer;
    fn split(self, max_message: usize) -> (Reader, Writer) {
        (Reader { reader: self.reader, writer: self.writer.clone(), max: max_message }, Writer(self.writer))
    }
}

impl Incoming for Reader {
    /// The next text or binary message (fragments joined); pings answered, a close ends it.
    fn recv(&mut self) -> Option<Received> {
        let mut message = Vec::new();
        let mut over = false;
        loop {
            let mut h = [0u8; 2];
            self.reader.read_exact(&mut h).ok()?;
            let (fin, op, masked) = (h[0] & 0x80 != 0, h[0] & 0x0F, h[1] & 0x80 != 0);
            let len = match h[1] & 0x7F {
                126 => {
                    let mut b = [0u8; 2];
                    self.reader.read_exact(&mut b).ok()?;
                    u16::from_be_bytes(b) as u64
                }
                127 => {
                    let mut b = [0u8; 8];
                    self.reader.read_exact(&mut b).ok()?;
                    u64::from_be_bytes(b)
                }
                n => n as u64,
            };
            let mut mask = [0u8; 4];
            if masked {
                self.reader.read_exact(&mut mask).ok()?;
            }
            // Control frames are small (125 bytes at most); data past the limit is read and dropped.
            if op >= 0x8 && len > 125 {
                return None;
            }
            let keep = op >= 0x8 || (!over && message.len() as u64 + len <= self.max as u64);
            let mut payload = Vec::new();
            if keep {
                payload.resize(len as usize, 0);
                self.reader.read_exact(&mut payload).ok()?;
                if masked {
                    payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
                }
            } else {
                over = true;
                std::io::copy(&mut (&mut self.reader).take(len), &mut std::io::sink()).ok()?;
            }
            match op {
                0x8 => {
                    let s = self.writer.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = frame(&s, 0x8, &[]);
                    return None;
                }
                0x9 => {
                    let s = self.writer.lock().unwrap_or_else(|e| e.into_inner());
                    frame(&s, 0xA, &payload).ok()?;
                }
                0xA => {}
                // Text, binary (read as UTF-8, as OpenCode's own server does) and continuations.
                0x0..=0x2 => {
                    if !over {
                        message.extend_from_slice(&payload);
                    }
                    if fin {
                        return Some(if over { Received::TooLong } else { Received::Message(String::from_utf8_lossy(&message).into_owned()) });
                    }
                }
                _ => return None,
            }
        }
    }
}

impl Outgoing for Writer {
    fn send(&self, msg: &str) -> bool {
        let s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        frame(&s, 0x1, msg.as_bytes()).is_ok()
    }
}

/// One frame from the client: final, masked (as a client's must be).
fn frame(mut s: &TcpStream, op: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | op);
    match payload.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n if n <= 0xFFFF => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    let mask: [u8; 4] = random16()[..4].try_into().unwrap_or([0x5a; 4]);
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    s.write_all(&out)
}

/// Sixteen bytes no one else predicts: the handshake's key, and the frames' masks (which only
/// keep proxies from reading frames as requests). The standard library's per-process random
/// hash keys, salted with the time and a counter, without another dependency for it.
fn random16() -> [u8; 16] {
    use std::hash::{BuildHasher, Hasher};
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut out = [0u8; 16];
    for half in out.chunks_mut(8) {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        half.copy_from_slice(&h.finish().to_le_bytes());
    }
    out
}

/// SHA-1, for the handshake's accept key only (RFC 6455 names it; nothing here relies on it for
/// security).
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, c) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

