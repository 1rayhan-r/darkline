//! Output helpers: schema-tagged JSON, rounding for deterministic numbers, and errors with
//! stable codes and exit statuses.

use reader_core::{Error, ErrorKind, Rect};
use serde::Serialize;
use std::io::Write;
use std::process::ExitCode;

/// Bumped when a schema changes incompatibly; see docs/cli.md.
pub const SCHEMA_VERSION: u32 = 1;

pub fn schema(name: &str) -> String {
    format!("reader.{name}/{SCHEMA_VERSION}")
}

/// Round to 1/100 point so output doesn't churn on float noise.
pub fn r2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

pub fn rect(r: &Rect) -> [f32; 4] {
    [r2(r.x0), r2(r.y0), r2(r.x1), r2(r.y1)]
}

pub fn print_json<T: Serialize>(v: &T) -> Result<(), Fail> {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, v).map_err(|e| Fail::write(e.into()))?;
    writeln!(out).map_err(Fail::write)
}

#[derive(Serialize)]
struct ErrorDoc<'a> {
    schema: String,
    error: ErrorBody<'a>,
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    code: &'a str,
    message: &'a str,
}

pub struct Fail {
    pub code: &'static str,
    pub message: String,
    pub exit: u8,
}

impl Fail {
    pub fn io(message: impl Into<String>) -> Self {
        Self { code: "io", message: message.into(), exit: 3 }
    }
    /// A failed write to stdout. A reader that went away (`| head`) is not an error.
    pub fn write(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::BrokenPipe {
            Self { code: "broken_pipe", message: String::new(), exit: 0 }
        } else {
            Self::io(e.to_string())
        }
    }
    pub fn usage(message: impl Into<String>) -> Self {
        Self { code: "invalid_argument", message: message.into(), exit: 2 }
    }

    pub fn report(self, json: bool) -> ExitCode {
        if self.code == "broken_pipe" {
            return ExitCode::SUCCESS;
        }
        if json {
            let v = ErrorDoc { schema: schema("error"), error: ErrorBody { code: self.code, message: &self.message } };
            eprintln!("{}", serde_json::to_string(&v).unwrap_or_default());
        } else {
            eprintln!("error[{}]: {}", self.code, self.message);
        }
        ExitCode::from(self.exit)
    }
}

impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        let exit = match e.kind {
            ErrorKind::InvalidArgument | ErrorKind::PageOutOfRange => 2,
            ErrorKind::Io => 3,
            ErrorKind::InvalidPdf => 4,
            ErrorKind::Encrypted => 5,
            ErrorKind::Render | ErrorKind::Unsupported | ErrorKind::Cancelled => 6,
        };
        Fail { code: e.code(), message: e.message, exit }
    }
}

/// Run `f` over `items` on `threads` workers, results in input order.
pub fn par_map<T: Sync, R: Send>(items: &[T], threads: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let n = if threads == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) } else { threads };
    let n = n.min(items.len()).max(1);
    if n == 1 {
        return items.iter().map(&f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Option<R>>> = items.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= items.len() {
                        break;
                    }
                    *slots[i].lock().unwrap() = Some(f(&items[i]));
                }
            });
        }
    });
    slots.into_iter().map(|m| m.into_inner().unwrap().expect("every slot filled")).collect()
}
