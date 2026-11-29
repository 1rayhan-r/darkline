//! Messages one a line: standard input and output (`mcp` in the CLI, the app's bridge for agents
//! that start their servers as commands), or a local socket.

use crate::{Incoming, Outgoing, Received, Transport};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::Mutex;

/// A line-per-message transport over any reader and writer.
pub struct Lines<R, W> {
    reader: R,
    writer: W,
}

impl<R: Read, W: Write + Send> Lines<R, W> {
    pub fn new(reader: R, writer: W) -> Self {
        Lines { reader, writer }
    }
}

/// Standard input and output.
pub fn stdio() -> Lines<std::io::Stdin, std::io::Stdout> {
    Lines::new(std::io::stdin(), std::io::stdout())
}

pub struct LineReader<R> {
    reader: BufReader<R>,
    max: usize,
}

pub struct LineWriter<W>(Mutex<W>);

impl<R: Read, W: Write + Send> Transport for Lines<R, W> {
    type Rx = LineReader<R>;
    type Tx = LineWriter<W>;
    fn split(self, max_message: usize) -> (LineReader<R>, LineWriter<W>) {
        (LineReader { reader: BufReader::new(self.reader), max: max_message }, LineWriter(Mutex::new(self.writer)))
    }
}

impl<R: Read> Incoming for LineReader<R> {
    /// A line of at most `max` bytes; a longer one is read to its end without being kept.
    fn recv(&mut self) -> Option<Received> {
        let mut line = Vec::new();
        let mut over = false;
        loop {
            let buf = match self.reader.fill_buf() {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            };
            if buf.is_empty() {
                // The other side has gone; a last line without its newline still counts.
                return (!line.is_empty() || over).then(|| if over { Received::TooLong } else { Received::Message(String::from_utf8_lossy(&line).into_owned()) });
            }
            let (part, end) = match buf.iter().position(|b| *b == b'\n') {
                Some(i) => (&buf[..i], Some(i + 1)),
                None => (buf, None),
            };
            if !over && line.len() + part.len() > self.max {
                over = true;
                line = Vec::new();
            }
            if !over {
                line.extend_from_slice(part);
            }
            let used = end.unwrap_or(buf.len());
            self.reader.consume(used);
            if end.is_some() {
                return Some(if over { Received::TooLong } else { Received::Message(String::from_utf8_lossy(&line).into_owned()) });
            }
        }
    }
}

impl<W: Write + Send> Outgoing for LineWriter<W> {
    fn send(&self, msg: &str) -> bool {
        let mut w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        w.write_all(msg.as_bytes()).and_then(|()| w.write_all(b"\n")).and_then(|()| w.flush()).is_ok()
    }
}
