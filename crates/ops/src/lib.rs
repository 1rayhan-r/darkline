//! `reader-ops`: a PDF's structure, and new PDFs made from old ones.
//!
//! - [`inspect`]: read-only reports on what a document holds (fonts, images with their
//!   placements, annotations, links, outline, form fields, attachments, layers, security),
//!   through hayro's lazy parser, so a report on a 1000-page file touches only the objects it
//!   needs.
//! - [`edit`]: write new documents with lopdf: pick and reorder pages from one or more files,
//!   rotate, crop, compress, encrypt and decrypt, set metadata, stamp text, make PDFs from
//!   images, redact. Every writer re-opens its output with `reader-core` before reporting
//!   success.
//!
//! Reports are serialisable as they are: page numbers in reports are 1-based and coordinates
//! are page space (points, origin top-left of the displayed page, y down), rounded to 0.01.

pub mod edit;
pub mod inspect;
mod util;

pub use reader_core::{Error, ErrorKind, Result};
pub use lopdf;
pub use util::Bytes;
