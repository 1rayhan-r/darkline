//! Errors a caller can act on, each with a stable code (the CLI and agents print `code()`).

use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// No backend here has a scanner by that id.
    NotFound,
    /// Someone else is using it: another session here, or another computer.
    Busy,
    /// It doesn't answer (off, asleep, or off the network).
    Offline,
    /// The feeder is empty (also a feeder run that the scanner calls complete with no page).
    NoPaper,
    PaperJam,
    /// Two sheets went through together (the scanner noticed).
    DoubleFeed,
    CoverOpen,
    Cancelled,
    /// A setting this scanner doesn't have (a source, two-sided feeding).
    Unsupported,
    /// The scanner failed or answered in a way that makes no sense.
    Failed,
    /// Local I/O (the network stack, a library missing).
    Io,
}

impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            ErrorKind::NotFound => "scanner_not_found",
            ErrorKind::Busy => "scanner_busy",
            ErrorKind::Offline => "scanner_offline",
            ErrorKind::NoPaper => "no_paper",
            ErrorKind::PaperJam => "paper_jam",
            ErrorKind::DoubleFeed => "double_feed",
            ErrorKind::CoverOpen => "cover_open",
            ErrorKind::Cancelled => "cancelled",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Failed => "scanner_error",
            ErrorKind::Io => "io",
        }
    }

    /// Whether the person at the scanner can fix it (paper, a jam, the cover) and then go on.
    pub fn needs_paper_handling(self) -> bool {
        matches!(self, ErrorKind::NoPaper | ErrorKind::PaperJam | ErrorKind::DoubleFeed | ErrorKind::CoverOpen)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    /// English, for logs and agents; the app shows its own words for the kind.
    pub message: String,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
    pub fn code(&self) -> &'static str {
        self.kind.code()
    }
    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "cancelled")
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::new(ErrorKind::Io, e.to_string())
    }
}
