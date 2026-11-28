//! The scanner's side of the scan row, off the window's thread: a worker that opens the scanner,
//! reads its status and runs scans, each page processed as it comes (straightened, cropped,
//! classed, encoded: `reader_scan::process`); discovery on threads of its own while the row is open;
//! and a reader that recognises the scanned pages' text. Each wakes the window with what it has.
//! Nothing here starts before the row first opens.

use reader_scan::process::{Options, Processed, process};
use reader_scan::{Cancel, Capabilities, DeviceId, DeviceInfo, Error, ErrorKind, Event, Scanners, Settings, Side, Status};
use rune::Waker;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the row asks of the worker.
pub enum Cmd {
    /// Open a scanner: its capabilities, then its status.
    Open(DeviceId),
    Status(DeviceId),
    Scan(Box<Job>),
}

pub struct Job {
    pub device: DeviceId,
    pub settings: Settings,
    pub options: Options,
}

/// What the worker and discovery tell the row.
pub enum Msg {
    Found(DeviceInfo),
    Opened(DeviceId, Result<(DeviceInfo, Capabilities), Error>),
    /// Its status, and who else holds it (another session: the CLI's, an agent's), if anyone.
    Status(DeviceId, Result<Status, Error>, Option<String>),
    PageStarted,
    Page(Box<Arrived>),
    Warning(String),
    /// The run is over: how many pages it handed over, or why it stopped.
    Ended(Result<u32, Error>),
}

/// A scanned side, processed.
pub struct Arrived {
    pub side: Side,
    pub page: Processed,
}

pub struct Worker {
    tx: Sender<Cmd>,
    pub rx: Receiver<Msg>,
    events: Sender<Msg>,
    run: Arc<Mutex<Option<Cancel>>>,
    looking: Option<Cancel>,
    scanners: Scanners,
    waker: Option<Waker>,
}

impl Worker {
    /// The worker thread, for `scanners`; `locks` is the folder scanners are claimed in.
    pub fn start(scanners: Scanners, locks: Option<PathBuf>, waker: Option<Waker>) -> Worker {
        let (tx, cmds) = channel::<Cmd>();
        let (events, rx) = channel::<Msg>();
        let run: Arc<Mutex<Option<Cancel>>> = Arc::default();
        let (sc, ev, r, w) = (scanners.clone(), events.clone(), run.clone(), waker.clone());
        let _ = std::thread::Builder::new().name("scan".into()).spawn(move || work(sc, locks, cmds, ev, r, w));
        Worker { tx, rx, events, run, looking: None, scanners, waker }
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    /// Stop the run under way: the pages already handed over stand.
    pub fn stop(&self) {
        if let Some(c) = self.run.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            c.cancel();
        }
    }

    /// Look for scanners until `stop_looking` (or the row closes), reporting each as found.
    pub fn look(&mut self) {
        self.stop_looking();
        let cancel = Cancel::new();
        let (sc, ev, w, c) = (self.scanners.clone(), self.events.clone(), self.waker.clone(), cancel.clone());
        let _ = std::thread::Builder::new().name("scan-look".into()).spawn(move || {
            sc.discover(Duration::from_secs(3600), &c, &mut |d| {
                let _ = ev.send(Msg::Found(d.clone()));
                if let Some(w) = &w {
                    w();
                }
            });
        });
        self.looking = Some(cancel);
    }

    pub fn stop_looking(&mut self) {
        if let Some(c) = self.looking.take() {
            c.cancel();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop_looking();
        self.stop();
    }
}

fn work(scanners: Scanners, locks: Option<PathBuf>, cmds: Receiver<Cmd>, events: Sender<Msg>, run: Arc<Mutex<Option<Cancel>>>, waker: Option<Waker>) {
    let send = |m: Msg| {
        let _ = events.send(m);
        if let Some(w) = &waker {
            w();
        }
    };
    let holder = |device: &DeviceId| {
        let dir = locks.as_ref()?;
        let h = reader_scan::lock::holder(dir, device)?;
        Some(h.owner)
    };
    for cmd in cmds {
        match cmd {
            Cmd::Open(id) => {
                let r = scanners.open(&id).and_then(|mut d| {
                    let caps = d.capabilities()?;
                    Ok((d.info().clone(), caps, d.status()))
                });
                match r {
                    Ok((info, caps, status)) => {
                        send(Msg::Opened(id.clone(), Ok((info, caps))));
                        send(Msg::Status(id.clone(), status, holder(&id)));
                    }
                    Err(e) => send(Msg::Opened(id, Err(e))),
                }
            }
            Cmd::Status(id) => {
                let r = scanners.open(&id).and_then(|mut d| d.status());
                send(Msg::Status(id.clone(), r, holder(&id)));
            }
            Cmd::Scan(job) => {
                let cancel = Cancel::new();
                *run.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
                let r = scan(&scanners, locks.as_deref(), &job, &cancel, &send);
                *run.lock().unwrap_or_else(|e| e.into_inner()) = None;
                send(Msg::Ended(r));
            }
        }
    }
}

/// One run: the scanner claimed (another session holding it is `Busy`, naming it), scanned, each
/// page processed and handed over as it comes, the claim let go.
fn scan(scanners: &Scanners, locks: Option<&std::path::Path>, job: &Job, cancel: &Cancel, send: &dyn Fn(Msg)) -> Result<u32, Error> {
    let claim = match locks {
        Some(dir) => match reader_scan::lock::claim(dir, &job.device, &reader_scan::lock::Holder { owner: crate::brand::NAME.into(), session: None }) {
            Ok(c) => Some(c),
            Err(e) => {
                // Another session has it (the CLI's, an agent's): the row names it.
                if e.kind == ErrorKind::Busy {
                    let owner = reader_scan::lock::holder(dir, &job.device).map_or_else(|| "?".to_string(), |h| h.owner);
                    send(Msg::Status(job.device.clone(), Err(Error::new(ErrorKind::Busy, e.message.clone())), Some(owner)));
                }
                return Err(e);
            }
        },
        None => None,
    };
    let mut device = scanners.open(&job.device)?;
    let mut failed: Option<Error> = None;
    let r = device.scan(&job.settings, cancel, &mut |ev| match ev {
        Event::PageStarted { .. } => send(Msg::PageStarted),
        Event::Page(p) => match process(&p, &job.options) {
            Ok(page) => send(Msg::Page(Box::new(Arrived { side: p.side, page }))),
            Err(e) => failed = Some(e),
        },
        Event::Warning(w) => send(Msg::Warning(w.message)),
        Event::Done(_) => {}
    });
    drop(claim);
    if let Some(e) = failed {
        return Err(e);
    }
    r.map(|d| d.pages)
}

/// Whether a run's end is the paper's or the person's, for the row: the pages before it stand.
pub fn kind(r: &Result<u32, Error>) -> Option<ErrorKind> {
    r.as_ref().err().map(|e| e.kind)
}

/// Recognises scanned pages' text, one at a time, with the app's engine and cache.
pub struct Reader {
    tx: Sender<(u64, reader_core::Document, usize, u64)>,
    pub rx: Receiver<(u64, reader_core::Document, usize, u64)>,
}

impl Reader {
    pub fn start(recognizer: crate::ocr::Recognizer, waker: Option<Waker>) -> Reader {
        let (tx, jobs) = channel::<(u64, reader_core::Document, usize, u64)>();
        let (done, rx) = channel();
        let _ = std::thread::Builder::new().name("scan-text".into()).spawn(move || {
            for (tab, doc, page, key) in jobs {
                recognizer.recognize(&doc, page, &reader_core::CancelToken::new());
                let _ = done.send((tab, doc, page, key));
                if let Some(w) = &waker {
                    w();
                }
            }
        });
        Reader { tx, rx }
    }

    /// Recognise page `page` of `doc` (tab `tab`'s, page key `key`).
    pub fn read(&self, tab: u64, doc: reader_core::Document, page: usize, key: u64) {
        let _ = self.tx.send((tab, doc, page, key));
    }
}
