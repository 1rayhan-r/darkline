//! WIA 2.0, Windows' own way to scanners: USB scanners with their maker's driver, and network
//! scanners Windows added (WSD). eSCL reaches network scanners itself and is preferred where both
//! see one (`DeviceInfo::same_device`: the WSD endpoint's UUID, else its IP address).
//!
//! The device manager, each device and its transfers live on threads of their own in COM's
//! multithreaded apartment (`com`), so no caller's thread, the UI's included, is joined to COM
//! or waits on a driver; a scan streams its pages from WIA's callbacks to the caller as they come
//! (`transfer`). Pages come as BMP, which every WIA 2.0 driver writes, and go on as raw pixels.

mod bmp;
mod com;
mod transfer;

use crate::*;
use com::{Apartment, Mta, Props, Valid, Worker, on_mta};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use transfer::{Callback, Msg};
use windows::Win32::Devices::ImageAcquisition::*;
use windows::Win32::Foundation::{E_ABORT, ERROR_DEVICE_NOT_CONNECTED, ERROR_NOT_READY, RPC_E_DISCONNECTED, S_OK};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, TYMED_FILE};
use windows::core::{BSTR, HRESULT, Interface};

/// A device type's high word: still image scanners.
const STI_SCANNER: i32 = 1;
/// A scan WIA reports nothing of for this long is taken as lost (unplugged, the service gone).
const SILENCE: Duration = Duration::from_secs(90);
/// How long a cancelled scan has to stop before it's left to finish on its own.
const STOPPING: Duration = Duration::from_secs(15);

/// WIA's scanners, on Windows.
#[derive(Default)]
pub struct Backend;

impl Backend {
    pub fn new() -> Self {
        Self
    }
}

impl crate::Backend for Backend {
    fn name(&self) -> &'static str {
        "wia"
    }

    fn discover(&self, timeout: Duration, cancel: &Cancel, found: &mut dyn FnMut(DeviceInfo)) -> Result<()> {
        // WIA's service may take its time starting: the list comes from a thread of its own, and
        // what isn't there by the timeout is left to the next discovery.
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("wia-list".into()).spawn(move || {
            let _ = tx.send(Apartment::enter().and_then(|_mta| list()));
        })?;
        let end = Instant::now() + timeout;
        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(devices) => {
                    devices?.into_iter().for_each(&mut *found);
                    return Ok(());
                }
                Err(mpsc::RecvTimeoutError::Timeout) if !cancel.is_cancelled() && Instant::now() < end => {}
                Err(_) => return Ok(()),
            }
        }
    }

    fn open(&self, id: &DeviceId) -> Result<Box<dyn Device>> {
        let key = id.key().to_string();
        let known = on_mta(list).ok().and_then(|l| l.into_iter().find(|d| &d.id == id));
        let worker = Worker::start(move || Session::open(&key))?;
        let name = worker.run(|s| s.name.clone())?;
        let info = known.unwrap_or(DeviceInfo { id: id.clone(), name, connection: Connection::Unknown, uuid: None, address: None });
        Ok(Box::new(Wia { info, worker, stuck: false }))
    }
}

/// The scanners WIA knows (on this thread, in the MTA).
#[allow(unsafe_code)]
fn list() -> Result<Vec<DeviceInfo>> {
    // SAFETY: COM calls on interfaces this function holds, on a thread in the MTA.
    unsafe {
        let manager: IWiaDevMgr2 = CoCreateInstance(&WiaDevMgr2, None, CLSCTX_LOCAL_SERVER).map_err(|e| error(e.code(), "WIA"))?;
        let devices = manager.EnumDeviceInfo(WIA_DEVINFO_ENUM_LOCAL as i32).map_err(|e| error(e.code(), "WIA"))?;
        let mut out = Vec::new();
        loop {
            let (mut next, mut n) = ([None], 0u32);
            if devices.Next(1, next.as_mut_ptr(), &mut n).is_err() || n == 0 {
                break;
            }
            let Some(p) = next[0].take().map(Props::new) else { break };
            if p.int(WIA_DIP_DEV_TYPE).is_none_or(|t| t >> 16 != STI_SCANNER) {
                continue;
            }
            let Some(id) = p.string(WIA_DIP_DEV_ID) else { continue };
            let name = p.string(WIA_DIP_DEV_NAME).or_else(|| p.string(WIA_DIP_VEND_DESC)).unwrap_or_else(|| id.clone());
            out.push(info(&id, name, &p.string(WIA_DIP_PNP_ID).unwrap_or_default()));
        }
        Ok(out)
    }
}

/// A scanner WIA lists, from its PnP id: USB, or a WSD network scanner with the UUID of its WSD
/// endpoint (most devices announce the same one over eSCL) and its address.
fn info(id: &str, name: String, pnp: &str) -> DeviceInfo {
    let lower = pnp.to_lowercase();
    let uuid = lower.find("uuid:").map(|i| lower[i + 5..].chars().take_while(|c| c.is_ascii_hexdigit() || *c == '-').collect::<String>()).filter(|u| u.len() >= 32);
    let network = uuid.is_some() || lower.contains("wsd");
    let connection = if lower.contains("usb") { Connection::Usb } else if network { Connection::Network } else { Connection::Unknown };
    let address = network.then(|| pnp::address(pnp)).flatten();
    DeviceInfo { id: DeviceId::new("wia", id), name, connection, uuid, address }
}

mod pnp {
    use windows::Win32::Devices::DeviceAndDriverInstallation::{CM_Get_DevNode_PropertyW, CM_Get_Parent, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CR_SUCCESS};
    use windows::Win32::Devices::Properties::DEVPROPTYPE;
    use windows::Win32::Foundation::DEVPROPKEY;
    use windows::core::{GUID, HSTRING, PCWSTR};

    /// PnP-X's IP address property (PKEY_PNPX_IpAddress), a WSD device's addresses.
    const IP_ADDRESS: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x656a3bb3_ecc0_43fd_8477_4ae0404a96cd), pid: 12297 };

    /// A WSD scanner's IPv4 address, from its device node (as WIA names it, an instance id or an
    /// interface path) or one of the nodes above it.
    #[allow(unsafe_code)]
    pub fn address(pnp: &str) -> Option<String> {
        let id = match pnp.strip_prefix(r"\\?\") {
            Some(path) => path.rsplit_once("#{").map_or(path, |(p, _)| p).replace('#', "\\"),
            None => pnp.to_string(),
        };
        let id = HSTRING::from(id);
        let mut node = 0u32;
        // SAFETY: CfgMgr32 calls with a node number and buffers of the sizes passed.
        unsafe {
            if CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                return None;
            }
            for _ in 0..3 {
                let (mut ty, mut buf, mut len) = (DEVPROPTYPE::default(), [0u16; 512], 1024u32);
                if CM_Get_DevNode_PropertyW(node, &IP_ADDRESS, &mut ty, Some(buf.as_mut_ptr().cast()), &mut len, 0) == CR_SUCCESS {
                    let text = String::from_utf16_lossy(&buf[..(len as usize / 2).min(buf.len())]);
                    if let Some(ip) = text.split('\0').find(|s| s.parse::<std::net::Ipv4Addr>().is_ok()) {
                        return Some(ip.to_string());
                    }
                }
                let mut parent = 0u32;
                if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS {
                    return None;
                }
                node = parent;
            }
        }
        None
    }
}

/// An opened device, on its COM thread.
struct Session {
    name: String,
    root: IWiaItem2,
    flatbed: Option<IWiaItem2>,
    feeder: Option<IWiaItem2>,
}

impl Session {
    #[allow(unsafe_code)]
    fn open(key: &str) -> Result<Self> {
        // SAFETY: COM calls on interfaces this function holds, on the device's thread in the MTA.
        unsafe {
            let manager: IWiaDevMgr2 = CoCreateInstance(&WiaDevMgr2, None, CLSCTX_LOCAL_SERVER).map_err(|e| error(e.code(), "WIA"))?;
            let root = manager.CreateDevice(0, &BSTR::from(key)).map_err(|e| error(e.code(), key))?;
            let name = Props::of(&root).ok().and_then(|p| p.string(WIA_DIP_DEV_NAME)).unwrap_or_else(|| key.to_string());
            let (mut flatbed, mut feeder) = (None, None);
            if let Ok(items) = root.EnumChildItems(None) {
                loop {
                    let (mut next, mut n) = ([None], 0u32);
                    if items.Next(1, next.as_mut_ptr(), &mut n).is_err() || n == 0 {
                        break;
                    }
                    let Some(item) = next[0].take() else { break };
                    match item.GetItemCategory() {
                        Ok(c) if c == WIA_CATEGORY_FLATBED && flatbed.is_none() => flatbed = Some(item),
                        Ok(c) if c == WIA_CATEGORY_FEEDER && feeder.is_none() => feeder = Some(item),
                        _ => {}
                    }
                }
            }
            Ok(Self { name, root, flatbed, feeder })
        }
    }

    fn item(&self, source: Source) -> Option<&IWiaItem2> {
        match source {
            Source::Flatbed => self.flatbed.as_ref(),
            Source::Feeder => self.feeder.as_ref(),
        }
    }

    /// A property of the item, else of the device (WIA 1.0 drivers keep the feeder's there).
    fn int(&self, item: &IWiaItem2, id: u32) -> Option<i32> {
        Props::of(item).ok().and_then(|p| p.int(id)).or_else(|| Props::of(&self.root).ok()?.int(id))
    }

    fn capabilities(&self) -> Result<Capabilities> {
        let mut sources = Vec::new();
        for source in [Source::Flatbed, Source::Feeder] {
            let Some(item) = self.item(source) else { continue };
            let p = Props::of(item)?;
            let mut colour_modes: Vec<ColourMode> = match p.valid(WIA_IPA_DATATYPE) {
                Some(Valid::List(v)) => v.iter().filter_map(|&t| mode(t as u32)).collect(),
                _ => vec![ColourMode::Colour, ColourMode::Grey],
            };
            colour_modes.dedup();
            let mut resolutions = match p.valid(WIA_IPS_XRES) {
                Some(Valid::List(v)) => v.iter().filter(|&&r| r > 0).map(|&r| r as u32).collect(),
                Some(Valid::Range { min, max, .. }) => [75, 100, 150, 200, 300, 400, 600, 1200].into_iter().filter(|&r| (min..=max).contains(&(r as i32))).collect(),
                _ => Vec::new(),
            };
            resolutions.sort_unstable();
            resolutions.dedup();
            // Thousandths of an inch.
            let pt = |v: Option<i32>, or: f32| v.filter(|&v| v > 0).map_or(or, |v| v as f32 * 72.0 / 1000.0);
            let max_size = Size { w: pt(p.int(WIA_IPS_MAX_HORIZONTAL_SIZE), Size::A4.w), h: pt(p.int(WIA_IPS_MAX_VERTICAL_SIZE), Size::A4.h) };
            let min_size = Size { w: pt(p.int(WIA_IPS_MIN_HORIZONTAL_SIZE), 18.0), h: pt(p.int(WIA_IPS_MIN_VERTICAL_SIZE), 18.0) };
            let duplex = source == Source::Feeder && self.int(item, WIA_DPS_DOCUMENT_HANDLING_CAPABILITIES).is_some_and(|c| c as u32 & DUPLEX != 0);
            sources.push(SourceCaps { source, duplex, colour_modes, resolutions, min_size, max_size, feeder_capacity: None });
        }
        Ok(Capabilities { sources })
    }

    fn status(&self) -> Status {
        let Some(feeder) = &self.feeder else { return Status { state: State::Unknown, feeder: None } };
        let Some(s) = self.int(feeder, WIA_DPS_DOCUMENT_HANDLING_STATUS).map(|s| s as u32) else {
            return Status { state: State::Unknown, feeder: Some(Feeder::Unknown) };
        };
        let paper = if s & PAPER_JAM != 0 {
            Feeder::Jam
        } else if s & PATH_COVER_UP != 0 {
            Feeder::CoverOpen
        } else if s & FEED_READY != 0 {
            Feeder::Loaded
        } else {
            Feeder::Empty
        };
        let state = if matches!(paper, Feeder::Jam | Feeder::CoverOpen) { State::Stopped } else { State::Unknown };
        Status { state, feeder: Some(paper) }
    }

    /// Settings onto the item, then the transfer, reporting to `events` (always ending with
    /// `End` or `Failed`).
    #[allow(unsafe_code)]
    fn scan(&self, settings: &Settings, events: mpsc::Sender<Msg>, stop: Arc<AtomicBool>, running: &Mutex<Option<Mta<IWiaTransfer>>>) {
        let started = (|| {
            let item = self.item(settings.source).ok_or_else(|| Error::new(ErrorKind::Unsupported, format!("{} has no {}", self.name, if settings.source == Source::Flatbed { "glass" } else { "feeder" })))?;
            let duplex = settings.source == Source::Feeder && settings.duplex;
            if duplex && self.int(item, WIA_DPS_DOCUMENT_HANDLING_CAPABILITIES).is_none_or(|c| c as u32 & DUPLEX == 0) {
                return Err(Error::new(ErrorKind::Unsupported, format!("{} has no two-sided feeder", self.name)));
            }
            apply(&self.name, &Props::of(item)?, settings, duplex, &mut |w| drop(events.send(Msg::Warning(w))))?;
            item.cast::<IWiaTransfer>().map(|t| (t, duplex)).map_err(|e| error(e.code(), &self.name))
        })();
        let (transfer, duplex) = match started {
            Ok(t) => t,
            Err(e) => return drop(events.send(Msg::Failed(e))),
        };
        let callback = windows_core::ComObject::new(Callback::new(events.clone(), stop, duplex));
        *running.lock().unwrap() = Some(Mta(transfer.clone()));
        // SAFETY: a download into the callback, on the device's thread; it returns with the transfer.
        let end = unsafe { transfer.Download(0, &callback.to_interface::<IWiaTransferCallback>()) };
        *running.lock().unwrap() = None;
        callback.finish();
        let _ = events.send(Msg::End(end.map_or_else(|e| e.code(), |()| S_OK)));
    }
}

fn mode(datatype: u32) -> Option<ColourMode> {
    match datatype {
        WIA_DATA_COLOR => Some(ColourMode::Colour),
        WIA_DATA_GRAYSCALE => Some(ColourMode::Grey),
        WIA_DATA_THRESHOLD => Some(ColourMode::BlackAndWhite),
        _ => None,
    }
}

/// Our settings as the item's properties: the source's handling, the format, the colour, the
/// resolution (its nearest, with a warning) and the area (after the resolution: it's in pixels).
fn apply(name: &str, p: &Props, s: &Settings, duplex: bool, warn: &mut dyn FnMut(Warning)) -> Result<()> {
    let changed = |message: String| Warning { kind: WarningKind::SettingChanged, message };
    if s.source == Source::Feeder {
        p.set_int(WIA_IPS_DOCUMENT_HANDLING_SELECT, (FEEDER | if duplex { DUPLEX | FRONT_FIRST } else { 0 }) as i32)?;
        let _ = p.set_int(WIA_IPS_PAGES, ALL_PAGES as i32);
    }
    p.set_guid(WIA_IPA_FORMAT, &WiaImgFmt_BMP)?;
    let _ = p.set_int(WIA_IPA_TYMED, TYMED_FILE.0);
    // Black and white falls back to grey (the pipeline makes it black and white), grey to colour.
    let modes: &[(ColourMode, u32, i32)] = match s.colour {
        ColourMode::BlackAndWhite => &[(ColourMode::BlackAndWhite, WIA_DATA_THRESHOLD, 1), (ColourMode::Grey, WIA_DATA_GRAYSCALE, 8), (ColourMode::Colour, WIA_DATA_COLOR, 24)],
        ColourMode::Grey => &[(ColourMode::Grey, WIA_DATA_GRAYSCALE, 8), (ColourMode::Colour, WIA_DATA_COLOR, 24)],
        ColourMode::Colour => &[(ColourMode::Colour, WIA_DATA_COLOR, 24)],
    };
    // The depth follows the data type on most drivers; one that wants it set has it set.
    let set = modes.iter().find(|(_, t, depth)| {
        let taken = p.set_int(WIA_IPA_DATATYPE, *t as i32).is_ok();
        if taken {
            let _ = p.set_int(WIA_IPA_DEPTH, *depth);
        }
        taken
    });
    match set {
        Some((m, ..)) if *m != s.colour => warn(changed(format!("{name} scans {m:?} rather than {:?}", s.colour))),
        Some(_) => {}
        None => return Err(Error::new(ErrorKind::Unsupported, format!("{name} takes none of our colour modes"))),
    }
    let want = s.dpi as i32;
    let dpi = match p.valid(WIA_IPS_XRES) {
        Some(Valid::List(v)) => v.iter().copied().filter(|&r| r > 0).min_by_key(|&r| (r - want).abs()).unwrap_or(want),
        Some(Valid::Range { min, max, step }) => (min + ((want.clamp(min, max) - min) + step / 2) / step * step).min(max),
        _ => want,
    };
    if dpi != want {
        warn(changed(format!("{name} scans at {dpi} dpi, not {want}")));
    }
    p.set_int(WIA_IPS_XRES, dpi)?;
    p.set_int(WIA_IPS_YRES, dpi)?;
    let most = |id: u32| match p.valid(id) {
        Some(Valid::Range { max, .. }) => Some(max),
        Some(Valid::List(v)) => v.into_iter().max(),
        _ => None,
    };
    let area = match s.size {
        Some(size) => Some(((size.w / 72.0 * dpi as f32).round() as i32, (size.h / 72.0 * dpi as f32).round() as i32)),
        // The whole glass; a feeder's page as the driver finds it.
        None if s.source == Source::Flatbed => most(WIA_IPS_XEXTENT).zip(most(WIA_IPS_YEXTENT)),
        None => None,
    };
    if let Some((w, h)) = area {
        let _ = (p.set_int(WIA_IPS_XPOS, 0), p.set_int(WIA_IPS_YPOS, 0));
        p.set_int(WIA_IPS_XEXTENT, most(WIA_IPS_XEXTENT).map_or(w, |m| w.min(m)))?;
        p.set_int(WIA_IPS_YEXTENT, most(WIA_IPS_YEXTENT).map_or(h, |m| h.min(m)))?;
    }
    Ok(())
}

/// A WIA (or COM) failure as one of ours.
fn error(hr: HRESULT, name: &str) -> Error {
    let (kind, what) = match hr {
        WIA_ERROR_BUSY | WIA_ERROR_DEVICE_LOCKED => (ErrorKind::Busy, "is busy"),
        WIA_ERROR_PAPER_EMPTY => (ErrorKind::NoPaper, "has no paper in its feeder"),
        WIA_ERROR_PAPER_JAM | WIA_ERROR_PAPER_PROBLEM => (ErrorKind::PaperJam, "has a paper jam"),
        WIA_ERROR_MULTI_FEED => (ErrorKind::DoubleFeed, "took two sheets at once"),
        WIA_ERROR_COVER_OPEN => (ErrorKind::CoverOpen, "has its cover open"),
        WIA_ERROR_OFFLINE | WIA_S_NO_DEVICE_AVAILABLE | RPC_E_DISCONNECTED => (ErrorKind::Offline, "isn't connected"),
        h if h == ERROR_DEVICE_NOT_CONNECTED.to_hresult() || h == ERROR_NOT_READY.to_hresult() => (ErrorKind::Offline, "isn't connected"),
        WIA_ERROR_USER_INTERVENTION => (ErrorKind::Failed, "needs someone at it"),
        E_ABORT => (ErrorKind::Cancelled, "stopped"),
        _ => return Error::new(ErrorKind::Failed, format!("{name}: WIA error {:#010x}", hr.0 as u32)),
    };
    Error::new(kind, format!("{name} {what}"))
}

struct Wia {
    info: DeviceInfo,
    worker: Worker<Session>,
    /// A scan its driver didn't stop: the device's thread is still in it.
    stuck: bool,
}

impl Wia {
    fn usable(&self) -> Result<()> {
        if self.stuck { Err(Error::new(ErrorKind::Busy, format!("{} is still finishing a scan that was stopped", self.info.name))) } else { Ok(()) }
    }
}

/// Ask WIA to stop a transfer, from a thread in the MTA (the device's is in it).
#[allow(unsafe_code)]
fn cancel_transfer(running: &Arc<Mutex<Option<Mta<IWiaTransfer>>>>) {
    let running = running.clone();
    let _ = std::thread::Builder::new().name("wia-cancel".into()).spawn(move || {
        let Ok(_mta) = Apartment::enter() else { return };
        let transfer = running.lock().unwrap().as_ref().map(|t| t.0.clone());
        if let Some(t) = transfer {
            // SAFETY: a transfer of the MTA, called from a thread in it.
            let _ = unsafe { t.Cancel() };
        }
    });
}

impl Device for Wia {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&mut self) -> Result<Capabilities> {
        self.usable()?;
        self.worker.run(|s| s.capabilities())?
    }

    fn status(&mut self) -> Result<Status> {
        self.usable()?;
        self.worker.run(|s| s.status())
    }

    fn scan(&mut self, settings: &Settings, cancel: &Cancel, sink: &mut dyn FnMut(Event)) -> Result<Done> {
        self.usable()?;
        let name = self.info.name.clone();
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let running: Arc<Mutex<Option<Mta<IWiaTransfer>>>> = Arc::default();
        let (s, st, r) = (settings.clone(), stop.clone(), running.clone());
        self.worker.spawn(move |session| session.scan(&s, tx, st, &r))?;
        let dpi = settings.dpi as f32;
        let (mut pages, mut device, mut problem) = (0u32, None::<HRESULT>, None::<Error>);
        let (mut heard, mut stopping) = (Instant::now(), None::<Instant>);
        let end = loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Msg::Alive) => heard = Instant::now(),
                Ok(Msg::Warning(w)) => sink(Event::Warning(w)),
                Ok(Msg::Started { page, back }) => {
                    heard = Instant::now();
                    sink(Event::PageStarted { page, side: if back { Side::Back } else { Side::Front } });
                }
                Ok(Msg::Page { page, back, data }) => match bmp::decode(&data) {
                    Some(image) => {
                        sink(Event::Page(Page { page, side: if back { Side::Back } else { Side::Front }, image, dpi: [dpi; 2], blank: None }));
                        pages += 1;
                    }
                    None if problem.is_none() => problem = Some(Error::new(ErrorKind::Failed, format!("{name} sent a page in a form we don't read"))),
                    None => {}
                },
                Ok(Msg::Device(hr)) => device = Some(hr),
                Ok(Msg::Failed(e)) => return Err(e),
                Ok(Msg::End(hr)) => break hr,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::new(ErrorKind::Failed, format!("{name}: the scan ended without a word from WIA"))),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let lost = heard.elapsed() > SILENCE;
            if (cancel.is_cancelled() || problem.is_some() || lost) && stopping.is_none() {
                stop.store(true, Ordering::Relaxed);
                cancel_transfer(&running);
                stopping = Some(Instant::now());
                if lost && problem.is_none() {
                    problem = Some(Error::new(ErrorKind::Offline, format!("{name} stopped answering")));
                }
            }
            if stopping.is_some_and(|t| t.elapsed() > STOPPING) {
                self.stuck = true;
                return Err(problem.unwrap_or_else(Error::cancelled));
            }
        };
        if let Some(e) = problem {
            return Err(e);
        }
        if cancel.is_cancelled() {
            return Err(Error::cancelled());
        }
        let feeder = settings.source == Source::Feeder;
        // A feeder that ran out after some pages has finished the batch.
        let finished = end.is_ok() || (feeder && pages > 0 && [end, device.unwrap_or(S_OK)].contains(&WIA_ERROR_PAPER_EMPTY));
        if !finished {
            // The device's own word (a jam) says more than the transfer's failure.
            return Err(error(device.filter(|d| d.is_err()).unwrap_or(end), &name));
        }
        if pages == 0 {
            return Err(if feeder { Error::new(ErrorKind::NoPaper, format!("{name} has no paper in its feeder")) } else { Error::new(ErrorKind::Failed, format!("{name} sent no page")) });
        }
        let d = Done { pages };
        sink(Event::Done(d));
        Ok(d)
    }
}
