//! A scripted eSCL scanner on `127.0.0.1`, over real HTTP: capabilities, status, jobs and
//! pages, with the paper problems real feeders have.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Script {
    pub sheets: u32,
    /// The feeder reports itself (`AdfState`); some don't, and a job just ends with no page.
    pub reports_feeder: bool,
    pub jam_after: Option<u32>,
    pub double_after: Option<u32>,
    pub busy: bool,
    /// `503`s before each page.
    pub not_ready: u32,
    /// The request for this page (0-based in a job) is held until it's let go ([`Fake::release`],
    /// or `/test/release` from another process; a minute at most, as a hang guard): a test acts
    /// while the scanner is "scanning" it, and the page comes after. The one way tests time
    /// anything against a page: no clock races the scanner.
    pub hold_page: Option<u32>,
    /// The pages to send (JPEG files, in turn); none sends small drawn ones.
    pub images: Arc<Vec<Vec<u8>>>,
}

#[derive(Default)]
struct State {
    script: Script,
    feeder: &'static str,
    job: Option<Job>,
    pages: Vec<Vec<u8>>,
    log: Vec<String>,
    jobs: u32,
    uuid: String,
    status_reads: u32,
    /// Paper to put in (sheets) at the first read of the status from this time on.
    paper_at: Option<(Instant, u32)>,
    /// `NextDocument` requests so far (`/test/page-requests`).
    page_requests: u32,
    /// The held page may go.
    released: bool,
}

struct Job {
    id: u32,
    platen: bool,
    duplex: bool,
    sent: u32,
    done: bool,
    reason: &'static str,
    not_ready: u32,
}

#[derive(Clone)]
pub struct Fake {
    pub url: String,
    pub port: u16,
    state: Arc<Mutex<State>>,
    /// Wakes a held page's request when it's let go, and a test waiting for page requests.
    changed: Arc<Condvar>,
}

impl Fake {
    pub fn start(script: Script) -> Fake {
        Self::start_as(script, UUID)
    }

    /// One with its own UUID (several at once, each seen as its own scanner).
    pub fn start_as(script: Script, uuid: &str) -> Fake {
        Self::bind(0, script, uuid)
    }

    /// On this port (0: any free one): the fake as a program (examples/escl_fake.rs).
    #[allow(dead_code)]
    pub fn start_on(port: u16, script: Script) -> Fake {
        Self::bind(port, script, UUID)
    }

    fn bind(port: u16, script: Script, uuid: &str) -> Fake {
        let l = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let port = l.local_addr().unwrap().port();
        let feeder = if script.sheets > 0 || !script.reports_feeder { "ScannerAdfLoaded" } else { "ScannerAdfEmpty" };
        let state = Arc::new(Mutex::new(State { script, feeder, uuid: uuid.to_string(), ..State::default() }));
        let changed = Arc::new(Condvar::new());
        let (s, g) = (state.clone(), changed.clone());
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let (s, g) = (s.clone(), g.clone());
                std::thread::spawn(move || serve(c, &s, &g));
            }
        });
        Fake { url: format!("http://127.0.0.1:{port}/eSCL"), port, state, changed }
    }

    /// Wait until `n` page requests have come (a held one included), a minute at most.
    pub fn wait_page_requests(&self, n: u32) -> bool {
        let end = Instant::now() + Duration::from_secs(60);
        let mut s = self.state.lock().unwrap();
        while s.page_requests < n {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            s = self.changed.wait_timeout(s, left).unwrap().0;
        }
        true
    }

    /// Let the held page go.
    pub fn release(&self) {
        self.state.lock().unwrap().released = true;
        self.changed.notify_all();
    }

    /// The requests so far, as `METHOD path`.
    pub fn log(&self) -> Vec<String> {
        self.state.lock().unwrap().log.clone()
    }

    /// The JPEGs it sent, in order.
    pub fn pages(&self) -> Vec<Vec<u8>> {
        self.state.lock().unwrap().pages.clone()
    }

    /// Put `sheets` in the feeder (the ImageCaptureCore tests, on macOS only).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn load(&self, sheets: u32) {
        let mut s = self.state.lock().unwrap();
        s.script.sheets = sheets;
        s.feeder = "ScannerAdfLoaded";
    }

    /// Clear the jam (or double feed) and put the feeder back to loaded.
    pub fn clear(&self) {
        let mut s = self.state.lock().unwrap();
        s.script.jam_after = None;
        s.script.double_after = None;
        s.feeder = if s.script.sheets > 0 { "ScannerAdfLoaded" } else { "ScannerAdfEmpty" };
    }
}

fn serve(c: TcpStream, state: &Mutex<State>, gate: &Condvar) {
    let mut r = BufReader::new(c.try_clone().unwrap());
    let mut line = String::new();
    if r.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
    let mut len = 0;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).is_err() || h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; len];
    let _ = r.read_exact(&mut body);
    if path.ends_with("/NextDocument") {
        let mut s = state.lock().unwrap();
        s.page_requests += 1;
        gate.notify_all();
        let end = Instant::now() + Duration::from_secs(60);
        while s.script.hold_page.is_some_and(|n| s.job.as_ref().is_some_and(|j| !j.done && j.sent == n)) && !s.released && Instant::now() < end {
            s = gate.wait_timeout(s, Duration::from_secs(1)).unwrap().0;
        }
    }
    let (status, ty, out, location) = handle(state, &method, &path, &body);
    if path == "/test/release" {
        gate.notify_all();
    }
    let mut w = c;
    let mut head = format!("HTTP/1.1 {status} X\r\nContent-Type: {ty}\r\nConnection: close\r\n");
    if let Some(l) = location {
        head.push_str(&format!("Location: {l}\r\n"));
    }
    // Pages go chunked, as many scanners send them; the rest by length.
    if ty == "image/jpeg" {
        head.push_str("Transfer-Encoding: chunked\r\n\r\n");
        let _ = w.write_all(head.as_bytes());
        for chunk in out.chunks(1000) {
            let _ = w.write_all(format!("{:x}\r\n", chunk.len()).as_bytes());
            let _ = w.write_all(chunk);
            let _ = w.write_all(b"\r\n");
        }
        let _ = w.write_all(b"0\r\n\r\n");
    } else {
        head.push_str(&format!("Content-Length: {}\r\n\r\n", out.len()));
        let _ = w.write_all(head.as_bytes());
        let _ = w.write_all(&out);
    }
}

type Answer = (u16, &'static str, Vec<u8>, Option<String>);

fn handle(state: &Mutex<State>, method: &str, path: &str, body: &[u8]) -> Answer {
    let mut s = state.lock().unwrap();
    // For a test's other process, not part of the scanner: how many status reads and page
    // requests so far, the held page let go, and paper put in as the first read from a time on
    // is answered (`/test/paper/<ms>/<sheets>`).
    if path == "/test/status-reads" {
        return (200, "text/plain", s.status_reads.to_string().into_bytes(), None);
    }
    if path == "/test/page-requests" {
        return (200, "text/plain", s.page_requests.to_string().into_bytes(), None);
    }
    if path == "/test/release" {
        s.released = true;
        return (200, "text/plain", Vec::new(), None);
    }
    if let Some([ms, sheets]) = path.strip_prefix("/test/paper/").and_then(|p| p.split('/').map(|n| n.parse::<u64>().ok()).collect::<Option<Vec<_>>>()).as_deref().and_then(|v| <[u64; 2]>::try_from(v).ok()) {
        s.paper_at = Some((std::time::Instant::now() + Duration::from_millis(ms), sheets as u32));
        return (200, "text/plain", Vec::new(), None);
    }
    s.log.push(format!("{method} {path}"));
    let xml = |x: String| (200, "text/xml", x.into_bytes(), None);
    match (method, path) {
        ("GET", "/eSCL/ScannerCapabilities") => xml(CAPS.replace(UUID, &s.uuid)),
        ("GET", "/eSCL/ScannerStatus") => {
            s.status_reads += 1;
            if let Some((at, sheets)) = s.paper_at
                && std::time::Instant::now() >= at
            {
                s.paper_at = None;
                s.script.sheets = sheets;
                s.feeder = "ScannerAdfLoaded";
            }
            let state = if s.script.busy || s.job.as_ref().is_some_and(|j| !j.done) { "Processing" } else { "Idle" };
            let job = s.job.as_ref().map_or(String::new(), |j| {
                let js = if j.done { "Completed" } else { "Processing" };
                format!("<scan:Jobs><scan:JobInfo><pwg:JobUri>/eSCL/ScanJobs/{}</pwg:JobUri><pwg:JobState>{js}</pwg:JobState><pwg:JobStateReasons><pwg:JobStateReason>{}</pwg:JobStateReason></pwg:JobStateReasons></scan:JobInfo></scan:Jobs>", j.id, j.reason)
            });
            let adf = if s.script.reports_feeder { format!("<scan:AdfState>{}</scan:AdfState>", s.feeder) } else { String::new() };
            xml(format!("<?xml version='1.0'?><scan:ScannerStatus xmlns:scan='http://schemas.hp.com/imaging/escl/2011/05/03' xmlns:pwg='http://www.pwg.org/schemas/2010/12/sm'><pwg:Version>2.63</pwg:Version><pwg:State>{state}</pwg:State>{adf}{job}</scan:ScannerStatus>"))
        }
        ("POST", "/eSCL/ScanJobs") => {
            let body = String::from_utf8_lossy(body);
            if s.script.busy {
                return (503, "text/plain", Vec::new(), None);
            }
            let platen = body.contains("<pwg:InputSource>Platen</pwg:InputSource>");
            if !platen && s.script.reports_feeder && s.feeder == "ScannerAdfEmpty" {
                return (409, "text/plain", Vec::new(), None);
            }
            s.jobs += 1;
            let id = s.jobs;
            let not_ready = s.script.not_ready;
            s.job = Some(Job { id, platen, duplex: body.contains("<scan:Duplex>true</scan:Duplex>"), sent: 0, done: false, reason: "JobScanning", not_ready });
            // A broken host, as some devices send: only the path is to be used.
            (201, "text/plain", Vec::new(), Some(format!("http://[fe80::bad%eth9]:1/eSCL/ScanJobs/{id}")))
        }
        // Not eSCL: the paper handled from outside, by a check driving the app
        // (`examples/escl_fake.rs`): `load=N`, `clear`, `jam=N`, `double=N`, `busy=0|1`.
        ("POST", "/control") => {
            for item in String::from_utf8_lossy(body).split(',').map(str::trim) {
                let (k, v) = item.split_once('=').unwrap_or((item, ""));
                let n = v.parse::<u32>().ok();
                match k {
                    "load" => {
                        s.script.sheets = n.unwrap_or(0);
                        s.feeder = if s.script.sheets > 0 { "ScannerAdfLoaded" } else { "ScannerAdfEmpty" };
                    }
                    "clear" => {
                        s.script.jam_after = None;
                        s.script.double_after = None;
                        s.feeder = if s.script.sheets > 0 { "ScannerAdfLoaded" } else { "ScannerAdfEmpty" };
                    }
                    "jam" => s.script.jam_after = n,
                    "double" => s.script.double_after = n,
                    "busy" => s.script.busy = n == Some(1),
                    _ => return (400, "text/plain", format!("unknown control {item:?}").into_bytes(), None),
                }
            }
            (200, "text/plain", b"ok".to_vec(), None)
        }
        ("DELETE", p) if p.starts_with("/eSCL/ScanJobs/") => {
            if let Some(j) = s.job.as_mut() {
                j.done = true;
                j.reason = "JobCanceledByUser";
            }
            (200, "text/plain", Vec::new(), None)
        }
        ("GET", p) if p.starts_with("/eSCL/ScanJobs/") && p.ends_with("/NextDocument") => next_document(&mut s),
        _ => (404, "text/plain", Vec::new(), None),
    }
}

fn next_document(s: &mut State) -> Answer {
    let none = (404, "text/plain", Vec::new(), None);
    let Some(mut j) = s.job.take() else { return none };
    let answer = (|| {
        if j.done {
            return none;
        }
        if j.not_ready > 0 {
            j.not_ready -= 1;
            return (503, "text/plain", Vec::new(), None);
        }
        if j.platen {
            if j.sent > 0 {
                j.done = true;
                j.reason = "JobCompletedSuccessfully";
                return none;
            }
        } else {
            if s.script.jam_after == Some(j.sent) {
                (s.feeder, j.done, j.reason) = ("ScannerAdfJam", true, "JobAborted");
                return none;
            }
            if s.script.double_after == Some(j.sent) {
                (s.feeder, j.done, j.reason) = ("ScannerAdfMultipickDetected", true, "JobAborted");
                return none;
            }
            let back = j.duplex && j.sent % 2 == 1;
            if !back && s.script.sheets == 0 {
                j.done = true;
                j.reason = "JobCompletedSuccessfully";
                if s.script.reports_feeder {
                    s.feeder = "ScannerAdfEmpty";
                }
                return none;
            }
            if back || !j.duplex {
                s.script.sheets -= 1;
            }
        }
        j.sent += 1;
        j.not_ready = s.script.not_ready;
        let n = s.pages.len();
        let page = if s.script.images.is_empty() { jpeg(n as u32) } else { s.script.images[n % s.script.images.len()].clone() };
        s.pages.push(page.clone());
        (200, "image/jpeg", page, None)
    })();
    s.job = Some(j);
    answer
}

/// A small grey JPEG, a different one each page.
pub fn jpeg(n: u32) -> Vec<u8> {
    let (w, h) = (120u16, 160u16);
    let px: Vec<u8> = (0..w as u32 * h as u32).map(|i| if (i / w as u32 + n * 7) % 23 < 3 { 40 } else { 245 }).collect();
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, 80).encode(&px, w, h, jpeg_encoder::ColorType::Luma).unwrap();
    out
}

const UUID: &str = "4509a320-00a0-008f-00b6-002507510eca";

macro_rules! formats {
    () => {
        "<scan:DocumentFormats><pwg:DocumentFormat>image/jpeg</pwg:DocumentFormat><pwg:DocumentFormat>application/pdf</pwg:DocumentFormat><scan:DocumentFormatExt>image/jpeg</scan:DocumentFormatExt><scan:DocumentFormatExt>application/pdf</scan:DocumentFormatExt></scan:DocumentFormats><scan:ColorSpaces><scan:ColorSpace>sRGB</scan:ColorSpace></scan:ColorSpaces>"
    };
}

macro_rules! intents {
    () => {
        "<scan:SupportedIntents><scan:Intent>Document</scan:Intent><scan:Intent>TextAndGraphic</scan:Intent><scan:Intent>Photo</scan:Intent><scan:Intent>Preview</scan:Intent></scan:SupportedIntents><scan:MaxOpticalXResolution>600</scan:MaxOpticalXResolution><scan:MaxOpticalYResolution>600</scan:MaxOpticalYResolution>"
    };
}

macro_rules! adf {
    () => {
        concat!(
            "<scan:MinWidth>600</scan:MinWidth><scan:MaxWidth>2550</scan:MaxWidth><scan:MinHeight>600</scan:MinHeight><scan:MaxHeight>4200</scan:MaxHeight>",
            "<scan:SettingProfiles><scan:SettingProfile><scan:ColorModes><scan:ColorMode>RGB24</scan:ColorMode><scan:ColorMode>Grayscale8</scan:ColorMode></scan:ColorModes>",
            "<scan:DocumentFormats><pwg:DocumentFormat>image/jpeg</pwg:DocumentFormat><pwg:DocumentFormat>application/pdf</pwg:DocumentFormat><scan:DocumentFormatExt>image/jpeg</scan:DocumentFormatExt><scan:DocumentFormatExt>application/pdf</scan:DocumentFormatExt></scan:DocumentFormats><scan:ColorSpaces><scan:ColorSpace>sRGB</scan:ColorSpace></scan:ColorSpaces>",
            "<scan:SupportedResolutions><scan:DiscreteResolutions><scan:DiscreteResolution><scan:XResolution>300</scan:XResolution><scan:YResolution>300</scan:YResolution></scan:DiscreteResolution></scan:DiscreteResolutions></scan:SupportedResolutions>",
            "</scan:SettingProfile></scan:SettingProfiles>",
            "<scan:SupportedIntents><scan:Intent>Document</scan:Intent><scan:Intent>TextAndGraphic</scan:Intent><scan:Intent>Photo</scan:Intent></scan:SupportedIntents><scan:MaxOpticalXResolution>600</scan:MaxOpticalXResolution><scan:MaxOpticalYResolution>600</scan:MaxOpticalYResolution>",
        )
    };
}

// Complete enough for ImageCaptureCore's AirScan module, which, without DocumentFormats, starts a
// bare job (the glass, one bit a pixel) whatever was asked.
const CAPS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8"?>
<scan:ScannerCapabilities xmlns:scan="http://schemas.hp.com/imaging/escl/2011/05/03" xmlns:pwg="http://www.pwg.org/schemas/2010/12/sm">
<pwg:Version>2.63</pwg:Version><pwg:MakeAndModel>Fake MFP-9000</pwg:MakeAndModel><scan:UUID>4509a320-00a0-008f-00b6-002507510eca</scan:UUID>
<scan:Platen><scan:PlatenInputCaps><scan:MinWidth>16</scan:MinWidth><scan:MaxWidth>2550</scan:MaxWidth><scan:MinHeight>16</scan:MinHeight><scan:MaxHeight>3508</scan:MaxHeight>
<scan:SettingProfiles><scan:SettingProfile><scan:ColorModes><scan:ColorMode>RGB24</scan:ColorMode><scan:ColorMode>Grayscale8</scan:ColorMode></scan:ColorModes>"#,
    formats!(),
    r#"<scan:SupportedResolutions><scan:DiscreteResolutions><scan:DiscreteResolution><scan:XResolution>200</scan:XResolution><scan:YResolution>200</scan:YResolution></scan:DiscreteResolution><scan:DiscreteResolution><scan:XResolution>300</scan:XResolution><scan:YResolution>300</scan:YResolution></scan:DiscreteResolution><scan:DiscreteResolution><scan:XResolution>600</scan:XResolution><scan:YResolution>600</scan:YResolution></scan:DiscreteResolution></scan:DiscreteResolutions></scan:SupportedResolutions>
</scan:SettingProfile></scan:SettingProfiles>"#,
    intents!(),
    r#"</scan:PlatenInputCaps></scan:Platen>
<scan:Adf><scan:AdfSimplexInputCaps>"#,
    adf!(),
    r#"</scan:AdfSimplexInputCaps><scan:AdfDuplexInputCaps>"#,
    adf!(),
    r#"</scan:AdfDuplexInputCaps>
<scan:FeederCapacity>50</scan:FeederCapacity><scan:AdfOptions><scan:AdfOption>DetectPaperLoaded</scan:AdfOption><scan:AdfOption>Duplex</scan:AdfOption></scan:AdfOptions></scan:Adf>
</scan:ScannerCapabilities>"#
);