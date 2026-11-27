//! Errors with stable, machine-readable codes (the CLI prints `code()`).

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// Reading the file failed.
    Io,
    /// The bytes are not a PDF the engine can parse.
    InvalidPdf,
    /// The document is encrypted and the password is missing or wrong.
    Encrypted,
    /// A page index past the end.
    PageOutOfRange,
    /// A malformed argument (page range, scale, region).
    InvalidArgument,
    /// The work was cancelled before it finished.
    Cancelled,
    /// The engine failed to render.
    Render,
    /// The engine cannot do this.
    Unsupported,
}

impl ErrorKind {
    pub fn code(self) -> &'static str {
        match self {
            ErrorKind::Io => "io",
            ErrorKind::InvalidPdf => "invalid_pdf",
            ErrorKind::Encrypted => "encrypted",
            ErrorKind::PageOutOfRange => "page_out_of_range",
            ErrorKind::InvalidArgument => "invalid_argument",
            ErrorKind::Cancelled => "cancelled",
            ErrorKind::Render => "render_failed",
            ErrorKind::Unsupported => "unsupported",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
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
    pub fn page(index: usize, count: usize) -> Self {
        Self::new(ErrorKind::PageOutOfRange, format!("page index {index} is out of range (the document has {count} pages)"))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::new(ErrorKind::Io, e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
