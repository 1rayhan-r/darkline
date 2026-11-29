//! SANE, for scanners only their maker's driver reaches (document scanners, USB flatbeds):
//! `libsane.so.1` loaded at run time, never linked, so a machine without it just has no SANE
//! scanners. It's native code (GPL-2.0+ with the SANE exception, which lets programs use it), so
//! it sits behind the backend trait like any other.
//!
//! SANE isn't thread-safe: every call goes through one lock. It hands over raw pixels and says
//! nothing about the feeder until a scan starts, so status is "unknown" and an empty feeder shows
//! as `NO_DOCS` at the first start.

use crate::*;
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

type Code = i32;
type Handle = *mut c_void;

const GOOD: Code = 0;
const UNSUPPORTED: Code = 1;
const CANCELLED: Code = 2;
const DEVICE_BUSY: Code = 3;
const EOF: Code = 5;
const JAMMED: Code = 6;
const NO_DOCS: Code = 7;
const COVER_OPEN: Code = 8;
const IO_ERROR: Code = 9;
const ACCESS_DENIED: Code = 11;

const TYPE_BOOL: i32 = 0;
const TYPE_INT: i32 = 1;
const TYPE_FIXED: i32 = 2;
const TYPE_STRING: i32 = 3;
const UNIT_MM: i32 = 3;
const CONSTRAINT_RANGE: i32 = 1;
const CONSTRAINT_WORD_LIST: i32 = 2;
const CONSTRAINT_STRING_LIST: i32 = 3;
const GET: i32 = 0;
const SET: i32 = 1;
const CAP_INACTIVE: i32 = 32;

const FRAME_GRAY: i32 = 0;
const FRAME_RGB: i32 = 1;

#[repr(C)]
struct SaneDevice {
    name: *const c_char,
    vendor: *const c_char,
    model: *const c_char,
    kind: *const c_char,
}

#[repr(C)]
struct OptionDescriptor {
    name: *const c_char,
    title: *const c_char,
    desc: *const c_char,
    ty: i32,
    unit: i32,
    size: i32,
    cap: i32,
    constraint_type: i32,
    constraint: *const c_void,
}

#[repr(C)]
struct Range {
    min: i32,
    max: i32,
    quant: i32,
}

#[repr(C)]
#[derive(Default)]
struct Parameters {
    format: i32,
    last_frame: i32,
    bytes_per_line: i32,
    pixels_per_line: i32,
    lines: i32,
    depth: i32,
}

struct Api {
    _lib: Library,
    get_devices: unsafe extern "C" fn(*mut *const *const SaneDevice, i32) -> Code,
    open: unsafe extern "C" fn(*const c_char, *mut Handle) -> Code,
    close: unsafe extern "C" fn(Handle),
    get_option_descriptor: unsafe extern "C" fn(Handle, i32) -> *const OptionDescriptor,
    control_option: unsafe extern "C" fn(Handle, i32, i32, *mut c_void, *mut i32) -> Code,
    get_parameters: unsafe extern "C" fn(Handle, *mut Parameters) -> Code,
    start: unsafe extern "C" fn(Handle) -> Code,
    read: unsafe extern "C" fn(Handle, *mut u8, i32, *mut i32) -> Code,
    cancel: unsafe extern "C" fn(Handle),
}

// SAFETY: the function pointers are plain C entry points; every call is made holding API's lock.
unsafe impl Send for Api {}

static API: OnceLock<std::result::Result<Mutex<Api>, String>> = OnceLock::new();

/// A function from `lib`, as the type it's given.
///
/// # Safety
/// `T` must be the symbol's C signature.
unsafe fn sym<T: Copy>(lib: &Library, name: &[u8]) -> std::result::Result<T, String> {
    // SAFETY: the caller's.
    unsafe { lib.get::<T>(name).map(|s| *s).map_err(|e| e.to_string()) }
}

/// libsane, loaded and initialised on first use.
fn api() -> Result<MutexGuard<'static, Api>> {
    let api = API.get_or_init(|| {
        // SAFETY: loading libsane runs its initialisers, which only set up its own state.
        let lib = unsafe { Library::new("libsane.so.1").or_else(|_| Library::new("libsane.so")) }.map_err(|e| format!("SANE isn't installed ({e})"))?;
        // SAFETY: the symbols have these C signatures in every SANE 1.x (sane/sane.h).
        unsafe {
            let init: unsafe extern "C" fn(*mut i32, *const c_void) -> Code = sym(&lib, b"sane_init\0")?;
            let api = Api {
                get_devices: sym(&lib, b"sane_get_devices\0")?,
                open: sym(&lib, b"sane_open\0")?,
                close: sym(&lib, b"sane_close\0")?,
                get_option_descriptor: sym(&lib, b"sane_get_option_descriptor\0")?,
                control_option: sym(&lib, b"sane_control_option\0")?,
                get_parameters: sym(&lib, b"sane_get_parameters\0")?,
                start: sym(&lib, b"sane_start\0")?,
                read: sym(&lib, b"sane_read\0")?,
                cancel: sym(&lib, b"sane_cancel\0")?,
                _lib: lib,
            };
            let mut version = 0;
            if init(&mut version, std::ptr::null()) != GOOD {
                return Err("SANE didn't start".into());
            }
            Ok(Mutex::new(api))
        }
    });
    match api {
        Ok(m) => Ok(m.lock().unwrap_or_else(|e| e.into_inner())),
        Err(e) => Err(Error::new(ErrorKind::Io, e.clone())),
    }
}

fn error(s: Code, what: &str) -> Error {
    let (kind, why) = match s {
        DEVICE_BUSY => (ErrorKind::Busy, "is busy"),
        JAMMED => (ErrorKind::PaperJam, "has a paper jam"),
        NO_DOCS => (ErrorKind::NoPaper, "has no paper in its feeder"),
        COVER_OPEN => (ErrorKind::CoverOpen, "has its cover open"),
        CANCELLED => return Error::cancelled(),
        IO_ERROR => (ErrorKind::Offline, "isn't answering"),
        ACCESS_DENIED => (ErrorKind::Failed, "can't be used by this user (for USB, the scanner group or the system's udev rules)"),
        UNSUPPORTED => (ErrorKind::Unsupported, "can't do that"),
        _ => (ErrorKind::Failed, "failed"),
    };
    Error::new(kind, format!("{what} {why}"))
}

/// SANE's scanners, on Linux.
#[derive(Default)]
pub struct Backend;

impl Backend {
    pub fn new() -> Self {
        Self
    }
}

impl crate::Backend for Backend {
    fn name(&self) -> &'static str {
        "sane"
    }

    fn discover(&self, timeout: Duration, cancel: &Cancel, found: &mut dyn FnMut(DeviceInfo)) -> Result<()> {
        // sane_get_devices can't be cut short (network backends wait seconds): it runs on its own
        // thread, and what it hasn't found by the timeout is left to the next discovery.
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(list());
        });
        let end = std::time::Instant::now() + timeout;
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(devices) => {
                    for d in devices? {
                        found(d);
                    }
                    return Ok(());
                }
                Err(mpsc::RecvTimeoutError::Timeout) if !cancel.is_cancelled() && std::time::Instant::now() < end => {}
                Err(_) => return Ok(()),
            }
        }
    }

    fn open(&self, id: &DeviceId) -> Result<Box<dyn Device>> {
        let api = api()?;
        let name = CString::new(id.key()).map_err(|_| Error::new(ErrorKind::NotFound, format!("no scanner {id}")))?;
        let mut h: Handle = std::ptr::null_mut();
        // SAFETY: name is a C string; h receives the handle.
        let s = unsafe { (api.open)(name.as_ptr(), &mut h) };
        if s != GOOD {
            return Err(if s == 4 { Error::new(ErrorKind::NotFound, format!("no scanner {id}")) } else { error(s, id.key()) });
        }
        drop(api);
        let known = list().ok().and_then(|l| l.into_iter().find(|d| &d.id == id));
        let info = known.unwrap_or(DeviceInfo { id: id.clone(), name: id.key().to_string(), connection: Connection::Unknown, uuid: None, address: None });
        Ok(Box::new(Sane { info, h: Raw(h) }))
    }
}

fn list() -> Result<Vec<DeviceInfo>> {
    let api = api()?;
    let mut list: *const *const SaneDevice = std::ptr::null();
    // SAFETY: SANE fills list with a null-terminated array it owns until the next call.
    let s = unsafe { (api.get_devices)(&mut list, 0) };
    if s != GOOD || list.is_null() {
        return Err(error(s, "SANE"));
    }
    let mut out = Vec::new();
    let text = |p: *const c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
    for i in 0.. {
        // SAFETY: within the null-terminated array.
        let d = unsafe { *list.add(i) };
        if d.is_null() {
            break;
        }
        // SAFETY: d points to a SANE_Device SANE owns.
        let d = unsafe { &*d };
        let name = text(d.name);
        // Scanners our own eSCL client reaches already (sane-airscan's eSCL devices, sane-escl).
        if name.starts_with("airscan:e") || name.starts_with("escl:") {
            continue;
        }
        let model = format!("{} {}", text(d.vendor), text(d.model)).trim().to_string();
        let connection = if name.contains("usb") { Connection::Usb } else if name.contains("net:") || name.starts_with("airscan:") { Connection::Network } else { Connection::Unknown };
        out.push(DeviceInfo { id: DeviceId::new("sane", &name), name: if model.is_empty() { name.clone() } else { model }, connection, uuid: None, address: None });
    }
    Ok(out)
}

struct Raw(Handle);
// SAFETY: a SANE handle is used only holding API's lock.
unsafe impl Send for Raw {}

struct Sane {
    info: DeviceInfo,
    h: Raw,
}

impl Drop for Sane {
    fn drop(&mut self) {
        if let Ok(api) = api() {
            // SAFETY: the handle sane_open gave, closed once.
            unsafe { (api.close)(self.h.0) };
        }
    }
}

/// An option, as SANE describes it.
struct Opt {
    index: i32,
    ty: i32,
    unit: i32,
    size: i32,
    strings: Vec<String>,
    words: Vec<i32>,
    range: Option<(i32, i32)>,
}

impl Sane {
    fn opt(&self, api: &Api, name: &str) -> Option<Opt> {
        let mut count = 0i32;
        // SAFETY: option 0 is the option count, an Int.
        unsafe { (api.control_option)(self.h.0, 0, GET, (&mut count as *mut i32).cast(), std::ptr::null_mut()) };
        for i in 1..count.max(1) {
            // SAFETY: a descriptor SANE owns for as long as the handle is open.
            let d = unsafe { (api.get_option_descriptor)(self.h.0, i) };
            if d.is_null() {
                continue;
            }
            let d = unsafe { &*d };
            if d.name.is_null() || unsafe { CStr::from_ptr(d.name) }.to_bytes() != name.as_bytes() || d.cap & CAP_INACTIVE != 0 {
                continue;
            }
            let mut o = Opt { index: i, ty: d.ty, unit: d.unit, size: d.size, strings: Vec::new(), words: Vec::new(), range: None };
            // SAFETY: the constraint is what its type says (sane.h).
            unsafe {
                match d.constraint_type {
                    CONSTRAINT_STRING_LIST if !d.constraint.is_null() => {
                        let l = d.constraint as *const *const c_char;
                        for k in 0.. {
                            let s = *l.add(k);
                            if s.is_null() {
                                break;
                            }
                            o.strings.push(CStr::from_ptr(s).to_string_lossy().into_owned());
                        }
                    }
                    CONSTRAINT_WORD_LIST if !d.constraint.is_null() => {
                        let l = d.constraint as *const i32;
                        o.words = (1..=*l).map(|k| *l.add(k as usize)).collect();
                    }
                    CONSTRAINT_RANGE if !d.constraint.is_null() => {
                        let r = &*(d.constraint as *const Range);
                        o.range = Some((r.min, r.max));
                    }
                    _ => {}
                }
            }
            return Some(o);
        }
        None
    }

    fn set_string(&self, api: &Api, o: &Opt, v: &str) -> Result<()> {
        // The option's size is the backend's word: a string option is short, so a size past 64 KiB
        // isn't taken (its buffer would be).
        let mut buf = vec![0u8; (o.size.clamp(0, 1 << 16) as usize).max(v.len() + 1)];
        buf[..v.len()].copy_from_slice(v.as_bytes());
        // SAFETY: a buffer of the option's size, NUL-terminated.
        let s = unsafe { (api.control_option)(self.h.0, o.index, SET, buf.as_mut_ptr().cast(), std::ptr::null_mut()) };
        if s == GOOD { Ok(()) } else { Err(error(s, &self.info.name)) }
    }

    /// Set a number option (an Int, or a Fixed in 16.16).
    fn set_number(&self, api: &Api, o: &Opt, v: f64) -> Result<()> {
        let mut w: i32 = if o.ty == TYPE_FIXED { (v * 65536.0).round() as i32 } else { v.round() as i32 };
        if o.ty != TYPE_FIXED && o.ty != TYPE_INT && o.ty != TYPE_BOOL {
            return Ok(());
        }
        // SAFETY: one Word.
        let s = unsafe { (api.control_option)(self.h.0, o.index, SET, (&mut w as *mut i32).cast(), std::ptr::null_mut()) };
        if s == GOOD { Ok(()) } else { Err(error(s, &self.info.name)) }
    }

    fn number(o: &Opt, w: i32) -> f64 {
        if o.ty == TYPE_FIXED { w as f64 / 65536.0 } else { w as f64 }
    }

    fn sources(&self, api: &Api) -> Vec<(String, Source, bool)> {
        match self.opt(api, "source") {
            Some(o) if o.ty == TYPE_STRING && !o.strings.is_empty() => o.strings.iter().filter_map(|s| classify(s).map(|(src, duplex)| (s.clone(), src, duplex))).collect(),
            _ => vec![(String::new(), Source::Flatbed, false)],
        }
    }

    /// One frame (a whole page, or one colour of a three-pass scan).
    fn frame(&self, api: &mut MutexGuard<'static, Api>, cancel: &Cancel) -> Result<(Parameters, Vec<u8>)> {
        let mut p = Parameters::default();
        // SAFETY: p receives the frame's parameters.
        let s = unsafe { (api.get_parameters)(self.h.0, &mut p) };
        if s != GOOD {
            return Err(error(s, &self.info.name));
        }
        // The frame's size as the backend says (lines may be -1, unknown), within MAX_FRAME; what it
        // then sends is held to that too.
        let expected = (p.bytes_per_line.max(0) as usize).saturating_mul(p.lines.max(0) as usize);
        let mut data = Vec::with_capacity(expected.min(MAX_FRAME));
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            if cancel.is_cancelled() {
                // SAFETY: ends the scan in progress.
                unsafe { (api.cancel)(self.h.0) };
                return Err(Error::cancelled());
            }
            let mut n = 0;
            // SAFETY: buf has room for buf.len() bytes; n receives how many came.
            let s = unsafe { (api.read)(self.h.0, buf.as_mut_ptr(), buf.len() as i32, &mut n) };
            match s {
                GOOD => {
                    // No more than the buffer it was given, whatever it says it wrote.
                    let n = (n.max(0) as usize).min(buf.len());
                    if data.len() + n > MAX_FRAME {
                        // SAFETY: ends the scan in progress.
                        unsafe { (api.cancel)(self.h.0) };
                        return Err(Error::new(ErrorKind::Failed, format!("{} sent a page larger than {} MiB", self.info.name, MAX_FRAME >> 20)));
                    }
                    data.extend_from_slice(&buf[..n]);
                }
                EOF => break,
                s => return Err(error(s, &self.info.name)),
            }
        }
        Ok((p, data))
    }
}

/// The most a frame may hold: 256 MiB (A3 in colour at 600 dpi is 210).
const MAX_FRAME: usize = 256 << 20;

/// A `source` value's place (feeder or glass) and whether it scans both sides.
fn classify(s: &str) -> Option<(Source, bool)> {
    let l = s.to_lowercase();
    if l.contains("adf") || l.contains("feeder") || l.contains("duplex") || l.contains("document") {
        Some((Source::Feeder, l.contains("duplex") || l.contains("both")))
    } else if l.contains("flatbed") || l.contains("platen") || l.contains("normal") || l.contains("glass") {
        Some((Source::Flatbed, false))
    } else {
        None
    }
}

impl Device for Sane {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&mut self) -> Result<Capabilities> {
        let api = api()?;
        let mut modes = Vec::new();
        if let Some(o) = self.opt(&api, "mode") {
            for s in &o.strings {
                let l = s.to_lowercase();
                let m = if l.contains("color") || l.contains("colour") { ColourMode::Colour } else if l.contains("gray") || l.contains("grey") { ColourMode::Grey } else if l.contains("lineart") || l.contains("binary") { ColourMode::BlackAndWhite } else { continue };
                if !modes.contains(&m) {
                    modes.push(m);
                }
            }
        }
        let mut resolutions: Vec<u32> = match self.opt(&api, "resolution") {
            Some(o) if !o.words.is_empty() => o.words.iter().map(|&w| Self::number(&o, w).round() as u32).collect(),
            Some(o) => match o.range {
                Some((lo, hi)) => [75, 100, 150, 200, 300, 400, 600, 1200].into_iter().filter(|&v| (Self::number(&o, lo)..=Self::number(&o, hi)).contains(&(v as f64))).collect(),
                None => Vec::new(),
            },
            None => Vec::new(),
        };
        resolutions.sort_unstable();
        resolutions.dedup();
        let mm = |name: &str| self.opt(&api, name).filter(|o| o.unit == UNIT_MM).and_then(|o| o.range.map(|(_, hi)| (Self::number(&o, hi) * 72.0 / 25.4) as f32));
        let max = Size { w: mm("br-x").unwrap_or(Size::A4.w), h: mm("br-y").unwrap_or(Size::A4.h) };
        let mut sources: Vec<SourceCaps> = Vec::new();
        for (_, src, duplex) in self.sources(&api) {
            match sources.iter_mut().find(|c| c.source == src) {
                Some(c) => c.duplex |= duplex,
                None => sources.push(SourceCaps { source: src, duplex, colour_modes: modes.clone(), resolutions: resolutions.clone(), min_size: Size { w: 18.0, h: 18.0 }, max_size: max, feeder_capacity: None }),
            }
        }
        sources.sort_by_key(|c| c.source != Source::Flatbed);
        Ok(Capabilities { sources })
    }

    fn status(&mut self) -> Result<Status> {
        let api = api()?;
        let feeder = self.sources(&api).iter().any(|s| s.1 == Source::Feeder);
        Ok(Status { state: State::Unknown, feeder: feeder.then_some(Feeder::Unknown) })
    }

    fn scan(&mut self, settings: &Settings, cancel: &Cancel, sink: &mut dyn FnMut(Event)) -> Result<Done> {
        let name = self.info.name.clone();
        let mut api = api()?;
        let feeder = settings.source == Source::Feeder;
        let duplex = feeder && settings.duplex;
        let sources = self.sources(&api);
        let pick = sources.iter().find(|s| s.1 == settings.source && s.2 == duplex).or_else(|| sources.iter().find(|s| s.1 == settings.source && !duplex));
        let Some((source, _, _)) = pick else {
            return Err(Error::new(ErrorKind::Unsupported, format!("{name} has no {}", if !feeder { "glass" } else if duplex { "two-sided feeder" } else { "feeder" })));
        };
        if !source.is_empty()
            && let Some(o) = self.opt(&api, "source")
        {
            self.set_string(&api, &o, source)?;
        }
        if let Some(o) = self.opt(&api, "mode") {
            let want: &[&str] = match settings.colour {
                ColourMode::Colour => &["color", "colour"],
                ColourMode::Grey => &["gray", "grey"],
                ColourMode::BlackAndWhite => &["lineart", "binary", "gray", "grey"],
            };
            if let Some(m) = want.iter().find_map(|w| o.strings.iter().find(|s| s.to_lowercase().contains(w))) {
                self.set_string(&api, &o, m)?;
            }
        }
        let mut dpi = settings.dpi as f64;
        if let Some(o) = self.opt(&api, "resolution") {
            let near = if !o.words.is_empty() {
                o.words.iter().map(|&w| Self::number(&o, w)).min_by(|a, b| (a - dpi).abs().total_cmp(&(b - dpi).abs())).unwrap_or(dpi)
            } else if let Some((lo, hi)) = o.range {
                dpi.clamp(Self::number(&o, lo), Self::number(&o, hi))
            } else {
                dpi
            };
            if (near - dpi).abs() > 0.5 {
                sink(Event::Warning(Warning { kind: WarningKind::SettingChanged, message: format!("{name} scans at {near:.0} dpi, not {}", settings.dpi) }));
            }
            dpi = near;
            self.set_number(&api, &o, dpi)?;
        }
        if let Some(size) = settings.size {
            for (k, v) in [("tl-x", 0.0), ("tl-y", 0.0), ("br-x", size.w as f64 * 25.4 / 72.0), ("br-y", size.h as f64 * 25.4 / 72.0)] {
                if let Some(o) = self.opt(&api, k).filter(|o| o.unit == UNIT_MM) {
                    let v = o.range.map_or(v, |(lo, hi)| v.clamp(Self::number(&o, lo), Self::number(&o, hi)));
                    self.set_number(&api, &o, v)?;
                }
            }
        }

        let mut page = 0u32;
        let result = loop {
            if cancel.is_cancelled() {
                break Err(Error::cancelled());
            }
            // SAFETY: starts the next page of the batch.
            let s = unsafe { (api.start)(self.h.0) };
            if s == NO_DOCS && page > 0 {
                break Ok(());
            }
            if s != GOOD {
                break Err(error(s, &name));
            }
            let side = if duplex && page % 2 == 1 { Side::Back } else { Side::Front };
            sink(Event::PageStarted { page, side });
            let image = match self.page_image(&mut api, cancel) {
                Ok(i) => i,
                Err(e) => break Err(e),
            };
            sink(Event::Page(Page { page, side, image, dpi: [dpi as f32; 2], blank: None }));
            page += 1;
            if !feeder {
                break Ok(());
            }
        };
        // SAFETY: ends the batch (required after the last page, or an error).
        unsafe { (api.cancel)(self.h.0) };
        result.map(|()| {
            let d = Done { pages: page };
            sink(Event::Done(d));
            d
        })
    }
}

impl Sane {
    /// A page's frames (one, or red, green and blue) as an image.
    fn page_image(&self, api: &mut MutexGuard<'static, Api>, cancel: &Cancel) -> Result<Image> {
        let mut planes: Vec<(Parameters, Vec<u8>)> = Vec::new();
        loop {
            let (p, d) = self.frame(api, cancel)?;
            let last = p.last_frame != 0;
            planes.push((p, d));
            if last || planes.len() >= 3 {
                break;
            }
            // SAFETY: the next frame of the same page.
            let s = unsafe { (api.start)(self.h.0) };
            if s != GOOD {
                return Err(error(s, &self.info.name));
            }
        }
        let (p, _) = &planes[0];
        let (w, bpl, depth) = (p.pixels_per_line.max(1) as u32, p.bytes_per_line.max(1) as usize, p.depth);
        let rows = |d: &[u8]| d.len() / bpl;
        // Every plane as many rows as the shortest has (a backend's planes may differ).
        let h = planes.iter().map(|(_, d)| rows(d)).min().unwrap_or(0) as u32;
        let pixels = match (planes.len(), p.format, depth) {
            (1, FRAME_GRAY, 1) => Pixels::Bilevel,
            (1, FRAME_GRAY, _) => Pixels::Grey8,
            (1, FRAME_RGB, _) | (3, _, _) => Pixels::Rgb8,
            _ => return Err(Error::new(ErrorKind::Unsupported, format!("{} sent a page in a form we don't read", self.info.name))),
        };
        let stride = pixels.row_bytes(w);
        // A row the backend says holds the pixels it says: enough bytes for its samples, or it's
        // refused (indexing past it panicked).
        let sample_bytes = if depth == 16 { 2 } else { 1 };
        let need = match (planes.len(), pixels) {
            (_, Pixels::Bilevel) => stride,
            (1, Pixels::Rgb8) => 3 * w as usize * sample_bytes,
            _ => w as usize * sample_bytes,
        };
        if bpl < need || (w as usize).saturating_mul(h as usize) > MAX_FRAME {
            return Err(Error::new(ErrorKind::Failed, format!("{} sent a page whose rows don't hold its pixels", self.info.name)));
        }
        let mut out = vec![0u8; stride * h as usize];
        // 16-bit samples are in the machine's byte order; their high byte is kept.
        let sample = |d: &[u8], i: usize| if depth == 16 { (u16::from_ne_bytes([d[2 * i], d[2 * i + 1]]) >> 8) as u8 } else { d[i] };
        for y in 0..h as usize {
            let dst = &mut out[y * stride..][..stride];
            if planes.len() == 3 {
                for (c, (_, d)) in planes.iter().enumerate() {
                    let src = &d[y * bpl..][..bpl];
                    for x in 0..w as usize {
                        dst[3 * x + c] = sample(src, x);
                    }
                }
            } else {
                let src = &planes[0].1[y * bpl..][..bpl];
                match pixels {
                    Pixels::Bilevel => dst.copy_from_slice(&src[..stride]),
                    _ => {
                        for (i, v) in dst.iter_mut().enumerate() {
                            *v = sample(src, i);
                        }
                    }
                }
            }
        }
        Ok(Image { format: Format::Raw(pixels), width: w, height: h, data: out })
    }
}
