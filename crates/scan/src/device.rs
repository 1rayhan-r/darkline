//! The interface every backend implements, and what it hands back.

use crate::{Cancel, Result};
use std::fmt;
use std::time::Duration;

/// A way of reaching scanners (eSCL over the network, SANE, ImageCaptureCore, WIA).
pub trait Backend: Send + Sync {
    /// The backend's name, the first part of its devices' ids: `escl`, `sane`, `ica`, `wia`.
    fn name(&self) -> &'static str;

    /// Report the scanners found, one call of `found` each (from any thread of the backend's),
    /// until `timeout` or `cancel`. A backend that can't look (no network, a library missing)
    /// returns its error having found nothing.
    fn discover(&self, timeout: Duration, cancel: &Cancel, found: &mut dyn FnMut(DeviceInfo)) -> Result<()>;

    /// Open a scanner by id. It needn't have been discovered in this process.
    fn open(&self, id: &DeviceId) -> Result<Box<dyn Device>>;
}

/// One scanner, opened. Calls block (an HTTP round trip, a driver call), so make them off the
/// UI thread. One scan runs at a time per device; [`crate::lock`] keeps other processes off it.
pub trait Device: Send {
    fn info(&self) -> &DeviceInfo;

    /// Sources, two-sided feeding, colour modes, resolutions and sizes.
    fn capabilities(&mut self) -> Result<Capabilities>;

    /// What the scanner is doing and whether paper is in its feeder, as it says now.
    fn status(&mut self) -> Result<Status>;

    /// Scan with `settings`, calling `sink` as pages arrive: `PageStarted` when the scanner starts
    /// on one, `Page` with its image, `Warning`s as they come, and `Done` last when the run ends
    /// well. Returns with the run (pages already handed to `sink` are the caller's to keep,
    /// whatever ends it).
    ///
    /// A run ends with an error when it can't start (`Busy`, `Offline`, `NoPaper`: a feeder
    /// with nothing in it, including a run the scanner calls complete with no page) or stops
    /// partway (`PaperJam`, `DoubleFeed`, `CoverOpen`, `Cancelled`, `Offline`): the pages before
    /// it stand, and scanning again continues the batch.
    fn scan(&mut self, settings: &Settings, cancel: &Cancel, sink: &mut dyn FnMut(Event)) -> Result<Done>;
}

/// A scanner's id: its backend's name and the backend's own key for it (an eSCL scanner's URL,
/// a SANE device name), as `backend:key`. Stable across runs, so it can be remembered.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(transparent))]
pub struct DeviceId(String);

impl DeviceId {
    pub fn new(backend: &str, key: &str) -> Self {
        Self(format!("{backend}:{key}"))
    }
    /// An id as `as_str` gave it; `None` without a `backend:` part.
    pub fn parse(s: &str) -> Option<Self> {
        let (b, k) = s.split_once(':')?;
        (!b.is_empty() && !k.is_empty() && b.bytes().all(|c| c.is_ascii_alphanumeric())).then(|| Self(s.to_string()))
    }
    pub fn backend(&self) -> &str {
        self.0.split_once(':').map_or("", |(b, _)| b)
    }
    pub fn key(&self) -> &str {
        self.0.split_once(':').map_or("", |(_, k)| k)
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A scanner as a discovery reports it.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DeviceInfo {
    pub id: DeviceId,
    /// Its make and model, or the name it announces ("Brother MFC-L2750DW").
    pub name: String,
    pub connection: Connection,
    /// The device's own UUID (eSCL's `uuid`), the same through every backend that sees it.
    pub uuid: Option<String>,
    /// Where it is, for showing: a host or an address.
    pub address: Option<String>,
}

impl DeviceInfo {
    /// Whether `other` is this scanner seen another way (through another backend): the same
    /// UUID, or for network scanners the same IP address (a WSD scanner Windows added, whose
    /// endpoint UUID isn't its eSCL one).
    pub fn same_device(&self, other: &DeviceInfo) -> bool {
        let uuid = self.uuid.is_some() && self.uuid.as_deref().map(crate::normal_uuid) == other.uuid.as_deref().map(crate::normal_uuid);
        let ip = |d: &DeviceInfo| (d.connection == Connection::Network).then(|| d.address.as_deref()?.parse::<std::net::IpAddr>().ok()).flatten();
        uuid || ip(self).is_some_and(|a| ip(other) == Some(a))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum Connection {
    Network,
    Usb,
    Unknown,
}

/// Where the paper is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum Source {
    /// The glass.
    #[default]
    Flatbed,
    /// The document feeder.
    Feeder,
}

/// What the scanner sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum ColourMode {
    #[default]
    Colour,
    Grey,
    /// One bit a pixel.
    BlackAndWhite,
}

/// A width and height in points (1/72 inch).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

impl Size {
    pub const A4: Size = Size { w: 595.28, h: 841.89 };
    pub const LETTER: Size = Size { w: 612.0, h: 792.0 };
}

/// What a scanner can do.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Capabilities {
    /// One entry a source, the glass first.
    pub sources: Vec<SourceCaps>,
}

impl Capabilities {
    pub fn source(&self, s: Source) -> Option<&SourceCaps> {
        self.sources.iter().find(|c| c.source == s)
    }
}

/// What one source can do.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SourceCaps {
    pub source: Source,
    /// Scans both sides of each sheet in one pass (a feeder).
    pub duplex: bool,
    pub colour_modes: Vec<ColourMode>,
    /// Resolutions it takes, ascending, in dots per inch.
    pub resolutions: Vec<u32>,
    /// The smallest and largest area it scans.
    pub min_size: Size,
    pub max_size: Size,
    /// Sheets the feeder holds, when it says.
    pub feeder_capacity: Option<u32>,
}

/// How a scanner is, as it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Status {
    pub state: State,
    /// The feeder's paper, for a scanner with one.
    pub feeder: Option<Feeder>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum State {
    Idle,
    /// Scanning (for anyone: another computer included).
    Busy,
    WarmingUp,
    /// Stopped until someone sees to it (a jam, an open cover, an error on its panel).
    Stopped,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum Feeder {
    Loaded,
    Empty,
    Jam,
    DoubleFeed,
    CoverOpen,
    /// The scanner can't tell (many can't until a scan starts).
    Unknown,
}

/// What to scan.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Settings {
    pub source: Source,
    /// Both sides of each sheet (a feeder that does it).
    pub duplex: bool,
    pub colour: ColourMode,
    /// Dots per inch; the scanner's nearest is used (with a warning) when it lacks this one.
    pub dpi: u32,
    /// The area from the top left, in points; `None` is the whole glass, or the feeder's
    /// largest page (the scanner's own size detection when it has it).
    pub size: Option<Size>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { source: Source::Flatbed, duplex: false, colour: ColourMode::Colour, dpi: 300, size: None }
    }
}

/// Front or back of a sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize), serde(rename_all = "snake_case"))]
pub enum Side {
    #[default]
    Front,
    Back,
}

/// What a scan reports, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The scanner started on page `page` (0-based in the run): a place for it can show.
    PageStarted { page: u32, side: Side },
    /// A page's image.
    Page(Page),
    Warning(Warning),
    /// The run ended well (always last).
    Done(Done),
}

/// One scanned side of a sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// 0-based in the run, in the order the pages came (front, back, front... in duplex).
    pub page: u32,
    pub side: Side,
    pub image: Image,
    /// Horizontal and vertical resolution, dots per inch.
    pub dpi: [f32; 2],
    /// The scanner's own blank-page detection, when it has it.
    pub blank: Option<bool>,
}

/// A page's pixels as the scanner sent them.
#[derive(Clone, PartialEq)]
pub struct Image {
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({:?}, {}x{}, {} bytes)", self.format, self.width, self.height, self.data.len())
    }
}

impl Image {
    /// A JPEG file's bytes, its size read from its header; `None` if they aren't a JPEG.
    pub fn jpeg(data: Vec<u8>) -> Option<Image> {
        let (width, height) = jpeg_size(&data)?;
        Some(Image { format: Format::Jpeg, width, height, data })
    }
}

/// A JPEG's size from its frame header.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xFF {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if m == 0xFF || m == 0x01 || (0xD0..=0xD8).contains(&m) {
            i += if m == 0xFF { 1 } else { 2 };
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            let s = b.get(i + 4..i + 9)?;
            let (h, w) = (u16::from_be_bytes([s[1], s[2]]) as u32, u16::from_be_bytes([s[3], s[4]]) as u32);
            return (w > 0 && h > 0).then_some((w, h));
        }
        if m == 0xDA {
            return None;
        }
        i += 2 + len;
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// A JPEG file, as the scanner encoded it.
    Jpeg,
    /// A PNG file.
    Png,
    /// Pixels: rows top to bottom, each starting on a byte.
    Raw(Pixels),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    Grey8,
    Rgb8,
    /// One bit a pixel, the most significant bit first, 1 black.
    Bilevel,
}

impl Pixels {
    /// Bytes in a row `width` pixels wide.
    pub fn row_bytes(self, width: u32) -> usize {
        let w = width as usize;
        match self {
            Pixels::Grey8 => w,
            Pixels::Rgb8 => 3 * w,
            Pixels::Bilevel => w.div_ceil(8),
        }
    }
}

/// Something worth saying that didn't stop the run.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub kind: WarningKind,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarningKind {
    /// The scanner used other settings than asked (its nearest resolution, one side only).
    SettingChanged,
    /// The scanner reported something about the paper that didn't stop it.
    Paper,
    Other,
}

impl WarningKind {
    pub fn code(self) -> &'static str {
        match self {
            WarningKind::SettingChanged => "setting_changed",
            WarningKind::Paper => "paper",
            WarningKind::Other => "other",
        }
    }
}

/// A run that ended well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Done {
    /// Pages handed over (at least one).
    pub pages: u32,
}
