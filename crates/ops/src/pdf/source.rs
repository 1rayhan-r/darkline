//! A source document, read lazily: objects are parsed when asked for, straight from the
//! memory-mapped file (hayro's parser, the one reader-core uses), and stream data is handed out
//! as stored, without decoding.

use super::obj::{Dict, Obj, Ref, dict_from_hayro, from_hayro};
use super::parse;
use crate::util::{Bytes, bad_pdf};
use hayro_interpret::hayro_syntax::object::{Dict as HDict, Object, ObjectIdentifier, Stream};
use hayro_interpret::hayro_syntax::{DecryptionError, LoadPdfError, Pdf, PdfData};
use reader_core::{Error, ErrorKind, Result};
use std::borrow::Cow;
use std::sync::Arc;

/// What the last trailer says (hayro keeps it private, so it is read here).
#[derive(Clone, Debug, Default)]
pub struct Trailer {
    /// Offset of the last cross-reference section; `None` when it can't be found (the file was
    /// repaired on open), which rules out incremental updates.
    pub startxref: Option<u64>,
    pub size: u32,
    pub info: Option<Ref>,
    pub id: Option<Vec<Vec<u8>>>,
    pub encrypted: bool,
    /// The last section is a cross-reference stream (an update should be one too).
    pub xref_stream: bool,
}

pub struct Source {
    pub(crate) pdf: Pdf,
    pub bytes: Arc<Bytes>,
    pub index: u16,
    pub trailer: Trailer,
    /// The file it was read from (an incremental save to another path copies it).
    pub path: Option<std::path::PathBuf>,
    pub(crate) pages: Vec<Ref>,
    root: Ref,
}

impl Source {
    pub fn open(bytes: Arc<Bytes>, password: Option<&str>, index: u16) -> Result<Source> {
        let data: PdfData = bytes.clone().into();
        let pdf = Pdf::new_with_password(data, password.unwrap_or("")).map_err(|e| match e {
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => Error::new(ErrorKind::Encrypted, "the document is password-protected"),
            LoadPdfError::Decryption(e) => Error::new(ErrorKind::Encrypted, format!("cannot decrypt the document: {e:?}")),
            LoadPdfError::Invalid => bad_pdf("not a PDF the engine can read"),
        })?;
        let pages: Vec<Ref> = pdf.pages().iter().filter_map(|p| p.raw().obj_id()).map(|id| Ref { src: index, num: id.obj_number, gn: id.gen_number as u16 }).collect();
        if pages.is_empty() {
            return Err(bad_pdf("the document has no pages the engine can read"));
        }
        let rid = pdf.xref().root_id();
        let root = Ref { src: index, num: rid.obj_number, gn: rid.gen_number as u16 };
        let mut s = Source { pdf, bytes, index, trailer: Trailer::default(), path: None, pages, root };
        s.trailer = s.read_trailer();
        Ok(s)
    }

    fn read_trailer(&self) -> Trailer {
        let b = self.data();
        let mut t = Trailer { encrypted: false, ..Default::default() };
        let decode = |n: u32, g: u16| self.decoded(n, g);
        if let Some(off) = parse::startxref(b)
            && let Some(sec) = parse::section(b, off, &decode)
        {
            t.startxref = Some(off);
            t.xref_stream = sec.stream;
            let d = &sec.trailer;
            t.size = d.get(b"Size").and_then(|s| s.as_f64()).unwrap_or(0.0) as u32;
            t.info = d.get(b"Info").and_then(|r| r.as_ref()).map(|r| Ref { src: self.index, ..r });
            t.id = d.get(b"ID").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|s| if let Obj::Str(s) = s { Some(s.clone()) } else { None }).collect());
            t.encrypted = d.has(b"Encrypt");
            // A root that disagrees with what was parsed means the trailer isn't the one in use.
            if d.get(b"Root").and_then(|r| r.as_ref()).is_none_or(|r| r.num != self.root.num) {
                t.startxref = None;
            }
        }
        if t.size == 0 {
            t.size = self.pdf.objects().into_iter().count() as u32 + 1;
        }
        t
    }

    pub fn data(&self) -> &[u8] {
        self.bytes.as_ref().as_ref()
    }

    pub fn root(&self) -> Ref {
        self.root
    }

    pub fn page_refs(&self) -> &[Ref] {
        &self.pages
    }

    fn oid(num: u32, gn: u16) -> ObjectIdentifier {
        ObjectIdentifier::new(num, gn as i32)
    }

    /// The object, owned (stream data left in the file).
    pub fn get(&self, num: u32, gn: u16) -> Option<Obj> {
        self.pdf.xref().get::<Object<'_>>(Self::oid(num, gn)).map(|o| from_hayro(&o, self.index))
    }

    /// The dictionary as the parser holds it (for reading it with hayro's own font loader).
    pub(crate) fn hayro_dict(&self, num: u32, gn: u16) -> Option<HDict<'_>> {
        self.pdf.xref().get::<HDict<'_>>(Self::oid(num, gn))
    }

    pub fn get_dict(&self, num: u32, gn: u16) -> Option<Dict> {
        self.pdf.xref().get::<HDict<'_>>(Self::oid(num, gn)).map(|d| dict_from_hayro(&d, self.index))
    }

    /// One entry of a dictionary object, without converting the rest (page tree nodes can hold
    /// thousands of kids).
    pub fn get_key(&self, num: u32, gn: u16, key: &[u8]) -> Option<Obj> {
        let d = self.pdf.xref().get::<HDict<'_>>(Self::oid(num, gn))?;
        d.get_raw::<Object<'_>>(key).map(|m| super::obj::maybe(&m, self.index))
    }

    /// A stream's bytes as stored (still filtered, decrypted): borrowed from the map when the
    /// file isn't encrypted.
    pub fn raw(&self, num: u32, gn: u16) -> Option<Cow<'_, [u8]>> {
        let s = self.pdf.xref().get::<Stream<'_>>(Self::oid(num, gn))?;
        Some(s.raw_data())
    }

    /// Give the pages of `part` (data this source handed out) back to the system.
    pub fn release(&self, part: &[u8]) {
        self.bytes.release(part);
    }

    pub fn will_need(&self, part: &[u8]) {
        self.bytes.will_need(part);
    }

    pub fn release_all(&self) {
        self.bytes.release_all();
    }

    /// A stream's bytes with its filters applied.
    pub fn decoded(&self, num: u32, gn: u16) -> Option<Vec<u8>> {
        let s = self.pdf.xref().get::<Stream<'_>>(Self::oid(num, gn))?;
        s.decoded().ok().map(|d| d.into_owned())
    }

    /// The xref chain, for the compaction decision.
    pub fn sections(&self) -> Vec<parse::Section> {
        let decode = |n: u32, g: u16| self.decoded(n, g);
        parse::chain(self.data(), &decode)
    }

    pub fn version(&self) -> String {
        let v = format!("{:?}", self.pdf.version());
        let d: String = v.chars().filter(|c| c.is_ascii_digit()).collect();
        if d.len() == 2 { format!("{}.{}", &d[..1], &d[1..]) } else { "1.7".into() }
    }
}
