//! Scanners, UI-free and portable: find them, read what they can do and how they are, and scan
//! page by page. Everything a scanner does goes through two traits, [`Backend`] (a way of reaching
//! scanners: eSCL, SANE, ImageCaptureCore, WIA) and [`Device`] (one scanner, opened), so the app,
//! the CLI and the tests drive every backend the same way.
//!
//! Nothing here runs until it's called: no backend loads, listens or starts a thread before
//! [`Scanners::discover`] or [`Scanners::open`].
//!
//! ```text
//! let scanners = Scanners::platform();
//! let found = scanners.discover(Duration::from_secs(3), &Cancel::new(), &mut |d| println!("{}", d.name));
//! let mut device = scanners.open(&found[0].id)?;
//! let settings = Settings { source: Source::Feeder, duplex: true, ..Settings::default() };
//! device.scan(&settings, &Cancel::new(), &mut |event| { /* Event::Page(page) ... */ })?;
//! ```

mod cancel;
mod device;
mod error;
pub mod escl;
pub mod fake;
pub mod lock;
#[cfg(feature = "process")]
pub mod process;
#[cfg(target_os = "linux")]
pub mod sane;

pub use cancel::Cancel;
pub use device::*;
pub use error::{Error, ErrorKind, Result};

use std::sync::Arc;
use std::time::Duration;

/// The backends of a platform, in order of preference, as one set of scanners.
#[derive(Clone)]
pub struct Scanners {
    backends: Vec<Arc<dyn Backend>>,
}

impl Scanners {
    /// This platform's backends. eSCL comes first everywhere off macOS; SANE follows on Linux for
    /// scanners only their maker's driver reaches.
    ///
    /// Slots: ImageCaptureCore leads on macOS (it already reaches AirScan and makers' ICA drivers);
    /// WIA follows eSCL on Windows. `READER_SCAN_FAKE` adds [`fake::Backend`]'s scripted scanner
    /// (see [`fake::Script::parse`]), for building and testing without hardware.
    pub fn platform() -> Self {
        let mut backends: Vec<Arc<dyn Backend>> = vec![Arc::new(escl::Backend::new())];
        #[cfg(target_os = "linux")]
        backends.push(Arc::new(sane::Backend::new()));
        if let Some(script) = std::env::var_os("READER_SCAN_FAKE") {
            let script = fake::Script::parse(&script.to_string_lossy()).unwrap_or_default();
            backends.push(Arc::new(fake::Backend::new(vec![fake::Scanner::new("Fake Scanner", script)])));
        }
        Self { backends }
    }

    /// Exactly these backends, in this order of preference.
    pub fn with(backends: Vec<Arc<dyn Backend>>) -> Self {
        Self { backends }
    }

    pub fn backends(&self) -> &[Arc<dyn Backend>] {
        &self.backends
    }

    /// Look for scanners for up to `timeout` (or until `cancel`), every backend at once, calling
    /// `found` for each scanner as it turns up (on this thread). A scanner several backends see
    /// (its eSCL `uuid` the same) is reported once, by the first to find it. A backend that fails
    /// (no network, its library missing) finds nothing; the others go on.
    ///
    /// For discovery that keeps running while a scanner list is open, give a long timeout and
    /// cancel it when the list closes.
    pub fn discover(&self, timeout: Duration, cancel: &Cancel, found: &mut dyn FnMut(&DeviceInfo)) -> Vec<DeviceInfo> {
        let (tx, rx) = std::sync::mpsc::channel::<DeviceInfo>();
        let mut seen: Vec<DeviceInfo> = Vec::new();
        std::thread::scope(|s| {
            for b in &self.backends {
                let (tx, cancel) = (tx.clone(), cancel.clone());
                s.spawn(move || {
                    let _ = b.discover(timeout, &cancel, &mut |d| {
                        let _ = tx.send(d);
                    });
                });
            }
            drop(tx);
            for d in rx {
                let dup = seen.iter().any(|s| s.id == d.id || (d.uuid.is_some() && s.uuid.as_deref().map(normal_uuid) == d.uuid.as_deref().map(normal_uuid)));
                if !dup {
                    found(&d);
                    seen.push(d);
                }
            }
        });
        seen
    }

    /// Open the scanner `id` names: one a discovery found, or one remembered from before (an
    /// eSCL scanner by its address needs no discovery). `NotFound` when no backend here has it.
    pub fn open(&self, id: &DeviceId) -> Result<Box<dyn Device>> {
        match self.backends.iter().find(|b| b.name() == id.backend()) {
            Some(b) => b.open(id),
            None => Err(Error::new(ErrorKind::NotFound, format!("no scanner backend here reaches {id}"))),
        }
    }
}

/// UUIDs compared without case, dashes or a `urn:uuid:` prefix (devices and backends differ).
fn normal_uuid(u: &str) -> String {
    let u = u.trim();
    let u = u.strip_prefix("urn:uuid:").unwrap_or(u);
    u.chars().filter(|c| *c != '-').flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_scanner_seen_by_two_backends_is_listed_once() {
        let a = fake::Scanner::new("Office MFP", fake::Script::default()).with_uuid("4509a320-00a0-008f-00b6-002507510eca");
        let b = fake::Scanner::new("Office MFP (SANE)", fake::Script::default()).with_uuid("urn:uuid:4509A32000A0008F00B6002507510ECA");
        let c = fake::Scanner::new("Other", fake::Script::default());
        let s = Scanners::with(vec![Arc::new(fake::Backend::new(vec![a, c])), Arc::new(fake::Backend::named("fake2", vec![b]))]);
        let mut n = 0;
        let found = s.discover(Duration::from_millis(10), &Cancel::new(), &mut |_| n += 1);
        assert_eq!((found.len(), n), (2, 2), "{found:?}");
    }

    #[test]
    fn an_id_no_backend_reaches_is_not_found() {
        let e = Scanners::with(Vec::new()).open(&DeviceId::new("escl", "http://192.0.2.1/eSCL")).err().unwrap();
        assert_eq!(e.code(), "scanner_not_found");
    }
}
