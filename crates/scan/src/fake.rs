//! A scripted scanner, for building and testing without hardware: a feeder of so many sheets,
//! two-sided or not, that can jam, double-feed, be busy or not answer. Pages are drawn (lines of
//! "PAGE n" in a block font, for OCR to read) at the asked resolution and colour mode.
//!
//! `READER_SCAN_FAKE` (see [`Script::parse`]) adds one to [`crate::Scanners::platform`].

use crate::*;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How the scanner behaves.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    /// Sheets in the feeder.
    pub sheets: u32,
    /// The feeder scans both sides.
    pub duplex: bool,
    /// It has a glass.
    pub flatbed: bool,
    /// The feeder jams after this many pages of a run (then holds until `clear`ed).
    pub jam_after: Option<u32>,
    /// Two sheets feed together after this many pages of a run.
    pub double_feed_after: Option<u32>,
    /// In use by someone else.
    pub busy: bool,
    /// Not answering.
    pub offline: bool,
    /// Time a page takes.
    pub page_time: Duration,
}

impl Default for Script {
    fn default() -> Self {
        Self { sheets: 3, duplex: true, flatbed: true, jam_after: None, double_feed_after: None, busy: false, offline: false, page_time: Duration::ZERO }
    }
}

impl Script {
    /// A script from `key=value` items separated by commas: `sheets=N`, `simplex`, `no-glass`,
    /// `jam=N` (after N pages), `double=N`, `busy`, `offline`, `ms=N` (a page's time); for example
    /// `sheets=5,jam=3,ms=500`. Unknown items are errors.
    pub fn parse(s: &str) -> std::result::Result<Script, String> {
        let mut out = Script::default();
        for item in s.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            let (k, v) = item.split_once('=').map_or((item, None), |(k, v)| (k, Some(v)));
            let n = || v.and_then(|v| v.parse::<u32>().ok()).ok_or_else(|| format!("{k} needs a number"));
            match k {
                "sheets" => out.sheets = n()?,
                "simplex" => out.duplex = false,
                "no-glass" => out.flatbed = false,
                "jam" => out.jam_after = Some(n()?),
                "double" => out.double_feed_after = Some(n()?),
                "busy" => out.busy = true,
                "offline" => out.offline = true,
                "ms" => out.page_time = Duration::from_millis(n()? as u64),
                _ => return Err(format!("unknown fake scanner item {item:?}")),
            }
        }
        Ok(out)
    }
}

/// One scripted scanner. Clones share it, so a test can load paper or clear a jam while a
/// device is open.
#[derive(Clone)]
pub struct Scanner {
    info: DeviceInfo,
    state: Arc<Mutex<Script>>,
}

impl Scanner {
    pub fn new(name: &str, script: Script) -> Self {
        let key = name.to_lowercase().replace(' ', "-");
        let info = DeviceInfo { id: DeviceId::new("fake", &key), name: name.to_string(), connection: Connection::Unknown, uuid: None, address: None };
        Self { info, state: Arc::new(Mutex::new(script)) }
    }

    pub fn with_uuid(mut self, uuid: &str) -> Self {
        self.info.uuid = Some(uuid.to_string());
        self
    }

    pub fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// Put `sheets` more in the feeder.
    pub fn load(&self, sheets: u32) {
        self.lock().sheets += sheets;
    }

    /// Clear a jam or a double feed (the rest of the stack stays).
    pub fn clear(&self) {
        let mut s = self.lock();
        s.jam_after = None;
        s.double_feed_after = None;
    }

    /// The script as it is now (sheets left included).
    pub fn script(&self) -> Script {
        self.lock().clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Script> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Scripted scanners as a backend.
pub struct Backend {
    name: &'static str,
    scanners: Vec<Scanner>,
}

impl Backend {
    pub fn new(scanners: Vec<Scanner>) -> Self {
        Self::named("fake", scanners)
    }

    /// Under another backend name (two fakes standing for two backends).
    pub fn named(name: &'static str, mut scanners: Vec<Scanner>) -> Self {
        for s in &mut scanners {
            s.info.id = DeviceId::new(name, s.info.id.key());
        }
        Self { name, scanners }
    }
}

impl crate::Backend for Backend {
    fn name(&self) -> &'static str {
        self.name
    }

    fn discover(&self, _timeout: Duration, _cancel: &Cancel, found: &mut dyn FnMut(DeviceInfo)) -> Result<()> {
        for s in &self.scanners {
            found(s.info.clone());
        }
        Ok(())
    }

    fn open(&self, id: &DeviceId) -> Result<Box<dyn Device>> {
        let s = self.scanners.iter().find(|s| &s.info.id == id).ok_or_else(|| Error::new(ErrorKind::NotFound, format!("no scanner {id}")))?;
        if s.lock().offline {
            return Err(Error::new(ErrorKind::Offline, format!("{} isn't answering", s.info.name)));
        }
        Ok(Box::new(s.clone()))
    }
}

impl Device for Scanner {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&mut self) -> Result<Capabilities> {
        let s = self.script();
        let modes = vec![ColourMode::Colour, ColourMode::Grey, ColourMode::BlackAndWhite];
        let resolutions = vec![75, 100, 150, 200, 300, 600];
        let max = Size { w: 612.0, h: 1008.0 };
        let mut sources = Vec::new();
        if s.flatbed {
            sources.push(SourceCaps { source: Source::Flatbed, duplex: false, colour_modes: modes.clone(), resolutions: resolutions.clone(), min_size: Size { w: 18.0, h: 18.0 }, max_size: Size::A4, feeder_capacity: None });
        }
        sources.push(SourceCaps { source: Source::Feeder, duplex: s.duplex, colour_modes: modes, resolutions, min_size: Size { w: 144.0, h: 144.0 }, max_size: max, feeder_capacity: Some(50) });
        Ok(Capabilities { sources })
    }

    fn status(&mut self) -> Result<Status> {
        let s = self.script();
        if s.offline {
            return Err(Error::new(ErrorKind::Offline, format!("{} isn't answering", self.info.name)));
        }
        let feeder = if s.jam_after == Some(0) { Feeder::Jam } else if s.sheets > 0 { Feeder::Loaded } else { Feeder::Empty };
        Ok(Status { state: if s.busy { State::Busy } else { State::Idle }, feeder: Some(feeder) })
    }

    fn scan(&mut self, settings: &Settings, cancel: &Cancel, sink: &mut dyn FnMut(Event)) -> Result<Done> {
        let name = self.info.name.clone();
        let s = self.script();
        if s.offline {
            return Err(Error::new(ErrorKind::Offline, format!("{name} isn't answering")));
        }
        if s.busy {
            return Err(Error::new(ErrorKind::Busy, format!("{name} is busy")));
        }
        if settings.source == Source::Flatbed && !s.flatbed {
            return Err(Error::new(ErrorKind::Unsupported, format!("{name} has no glass")));
        }
        let duplex = settings.source == Source::Feeder && settings.duplex;
        if duplex && !s.duplex {
            return Err(Error::new(ErrorKind::Unsupported, format!("{name} scans one side only")));
        }
        let size = settings.size.unwrap_or(Size::A4);
        let dpi = settings.dpi.clamp(50, 600);
        if dpi != settings.dpi {
            sink(Event::Warning(Warning { kind: WarningKind::SettingChanged, message: format!("{name} scanned at {dpi} dpi") }));
        }
        let mut page = 0u32;
        loop {
            if cancel.is_cancelled() {
                return Err(Error::cancelled());
            }
            let sides = if duplex { 2 } else { 1 };
            if settings.source == Source::Feeder {
                let s = self.script();
                if s.jam_after == Some(page) {
                    self.lock().jam_after = Some(0);
                    return Err(Error::new(ErrorKind::PaperJam, format!("paper jam in {name}'s feeder after page {page}")));
                }
                if s.double_feed_after == Some(page) {
                    self.lock().double_feed_after = None;
                    return Err(Error::new(ErrorKind::DoubleFeed, format!("two sheets fed together in {name} after page {page}")));
                }
                if s.sheets == 0 {
                    return if page == 0 { Err(Error::new(ErrorKind::NoPaper, format!("{name}'s feeder is empty"))) } else { Ok(done(sink, page)) };
                }
            }
            for side in [Side::Front, Side::Back].into_iter().take(sides) {
                sink(Event::PageStarted { page, side });
                if cancel.sleep(s.page_time) {
                    return Err(Error::cancelled());
                }
                let image = draw(size, dpi, settings.colour, page);
                sink(Event::Page(Page { page, side, image, dpi: [dpi as f32; 2], blank: None }));
                page += 1;
            }
            if settings.source == Source::Flatbed {
                return Ok(done(sink, page));
            }
            self.lock().sheets -= 1;
        }
    }
}

fn done(sink: &mut dyn FnMut(Event), pages: u32) -> Done {
    let d = Done { pages };
    sink(Event::Done(d));
    d
}

/// A page: white, with lines of text in a 5 × 7 block font ("PAGE 3"), large enough for OCR to
/// read, so a scan's text layer can be made from it.
fn draw(size: Size, dpi: u32, mode: ColourMode, page: u32) -> Image {
    let (w, h) = ((size.w / 72.0 * dpi as f32).round().max(1.0) as u32, (size.h / 72.0 * dpi as f32).round().max(1.0) as u32);
    // A font dot is 0.6 mm: letters 4.2 mm high (about 16 pt type).
    let dot = (dpi as f32 * 0.6 / 25.4).max(1.0);
    let text: Vec<u8> = format!("PAGE {}", page + 1).into_bytes();
    let (m, line, advance) = (w as f32 / 8.0, 12.0 * dot, 6.0 * dot);
    let px = |x: u32, y: u32| -> bool {
        let (fx, fy) = (x as f32 - m, y as f32 - m);
        if fx < 0.0 || fy < 0.0 || x as f32 >= w as f32 - m || y as f32 >= h as f32 - m {
            return false;
        }
        let (row, within) = ((fy / line) as usize, fy % line);
        // Every other line, so the lines stand apart.
        if row % 2 == 1 || within >= 7.0 * dot {
            return false;
        }
        let (ci, cx) = ((fx / advance) as usize, fx % advance);
        let Some(&c) = text.get(ci % (text.len() + 2)) else { return false };
        let (gx, gy) = ((cx / dot) as usize, (within / dot) as usize);
        gx < 5 && glyph(c)[gy] >> (4 - gx) & 1 == 1
    };
    let pixels = match mode {
        ColourMode::Colour => Pixels::Rgb8,
        ColourMode::Grey => Pixels::Grey8,
        ColourMode::BlackAndWhite => Pixels::Bilevel,
    };
    let stride = pixels.row_bytes(w);
    let mut data = vec![0u8; stride * h as usize];
    for y in 0..h {
        let row = &mut data[y as usize * stride..][..stride];
        for x in 0..w {
            let ink = px(x, y);
            match pixels {
                Pixels::Grey8 => row[x as usize] = if ink { 30 } else { 250 },
                Pixels::Rgb8 => row[3 * x as usize..][..3].copy_from_slice(if ink { &[20, 20, 60] } else { &[250, 250, 245] }),
                Pixels::Bilevel => row[x as usize / 8] |= (ink as u8) << (7 - x % 8),
            }
        }
    }
    Image { format: Format::Raw(pixels), width: w, height: h, data }
}

/// A letter of the 5 × 7 font, its rows top down, the leftmost dot the highest bit.
fn glyph(c: u8) -> [u8; 7] {
    match c {
        b'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        b'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        b'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
        b'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        b'0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        b'1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        b'2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        b'3' => [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
        b'4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        b'5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        b'6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        b'7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        b'8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        b'9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Scanner, settings: &Settings) -> (Vec<Event>, Result<Done>) {
        let mut ev = Vec::new();
        let r = s.scan(settings, &Cancel::new(), &mut |e| ev.push(e));
        (ev, r)
    }

    fn feeder(duplex: bool) -> Settings {
        Settings { source: Source::Feeder, duplex, dpi: 50, ..Settings::default() }
    }

    #[test]
    fn a_duplex_feeder_gives_both_sides_of_each_sheet() {
        let mut s = Scanner::new("F", Script { sheets: 3, ..Script::default() });
        let (ev, r) = run(&mut s, &feeder(true));
        assert_eq!(r, Ok(Done { pages: 6 }));
        let sides: Vec<Side> = ev.iter().filter_map(|e| if let Event::Page(p) = e { Some(p.side) } else { None }).collect();
        assert_eq!(sides, [Side::Front, Side::Back, Side::Front, Side::Back, Side::Front, Side::Back]);
        assert!(matches!(ev.last(), Some(Event::Done(Done { pages: 6 }))));
        assert_eq!(s.status().unwrap().feeder, Some(Feeder::Empty));
    }

    #[test]
    fn an_empty_feeder_is_no_paper_and_a_jam_keeps_the_pages_before_it() {
        let mut s = Scanner::new("F", Script { sheets: 0, ..Script::default() });
        assert_eq!(run(&mut s, &feeder(false)).1.unwrap_err().kind, ErrorKind::NoPaper);
        let mut s = Scanner::new("F", Script { sheets: 5, jam_after: Some(2), ..Script::default() });
        let (ev, r) = run(&mut s, &feeder(false));
        assert_eq!((ev.iter().filter(|e| matches!(e, Event::Page(_))).count(), r.unwrap_err().kind), (2, ErrorKind::PaperJam));
        assert_eq!(s.status().unwrap().feeder, Some(Feeder::Jam));
        s.clear();
        assert_eq!(run(&mut s, &feeder(false)).1, Ok(Done { pages: 3 }), "the rest of the stack, after clearing it");
    }

    #[test]
    fn a_script_from_text() {
        let s = Script::parse("sheets=5, jam=3,simplex,ms=200").unwrap();
        assert_eq!((s.sheets, s.jam_after, s.duplex, s.page_time), (5, Some(3), false, Duration::from_millis(200)));
        assert!(Script::parse("sheets").is_err() && Script::parse("paper=2").is_err());
    }
}
