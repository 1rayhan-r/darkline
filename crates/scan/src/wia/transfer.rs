//! One WIA transfer's callback: WIA asks it for a stream per page and reports progress and the
//! device's state through it, on RPC threads. Each page's bytes go to the scan's caller as the
//! page ends, with everything else it learns; a cancelled scan answers WIA with S_FALSE.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use windows::Win32::Devices::ImageAcquisition::{IWiaTransferCallback, IWiaTransferCallback_Impl, WIA_TRANSFER_MSG_DEVICE_STATUS, WIA_TRANSFER_MSG_END_OF_STREAM, WiaTransferParams};
use windows::Win32::Foundation::{E_ABORT, HGLOBAL, S_FALSE};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows::core::{BSTR, HRESULT, implement};

/// What a transfer tells the scan's caller, in order.
pub enum Msg {
    /// WIA called back (a page's progress or the device's state): the transfer is alive.
    Alive,
    /// A page began.
    Started { page: u32, back: bool },
    /// A page's file (BMP).
    Page { page: u32, back: bool, data: Vec<u8> },
    /// The device reported a problem (a jam, an empty feeder) while it scanned.
    Device(HRESULT),
    /// Settings changed, or not taken, before the transfer.
    Warning(crate::Warning),
    /// The scan couldn't start.
    Failed(crate::Error),
    /// The transfer ended: S_OK, or why not.
    End(HRESULT),
}

#[implement(IWiaTransferCallback)]
pub struct Callback {
    events: Sender<Msg>,
    stop: Arc<AtomicBool>,
    /// Pages alternate front and back when WIA's item names don't say.
    duplex: bool,
    page: Mutex<Option<(IStream, u32, bool)>>,
    pages: Mutex<u32>,
}

impl Callback {
    pub fn new(events: Sender<Msg>, stop: Arc<AtomicBool>, duplex: bool) -> Self {
        Self { events, stop, duplex, page: Mutex::new(None), pages: Mutex::new(0) }
    }

    /// The page being written, handed over whole (at its end, at the next page's start, or
    /// when the transfer returns).
    pub fn finish(&self) {
        let Some((stream, page, back)) = self.page.lock().unwrap().take() else { return };
        if let Some(data) = contents(&stream) {
            let _ = self.events.send(Msg::Page { page, back, data });
        }
    }
}

impl IWiaTransferCallback_Impl for Callback_Impl {
    #[allow(unsafe_code)]
    fn TransferCallback(&self, _flags: i32, params: *const WiaTransferParams) -> windows::core::Result<()> {
        // SAFETY: WIA passes its parameters for the call's length (or none).
        if let Some(p) = unsafe { params.as_ref() } {
            let _ = self.events.send(Msg::Alive);
            match p.lMessage as u32 {
                WIA_TRANSFER_MSG_END_OF_STREAM => self.finish(),
                WIA_TRANSFER_MSG_DEVICE_STATUS if p.hrErrorStatus.is_err() => {
                    let _ = self.events.send(Msg::Device(p.hrErrorStatus));
                }
                _ => {}
            }
        }
        // S_FALSE asks WIA to cancel the transfer.
        if self.stop.load(Ordering::Relaxed) { Err(S_FALSE.into()) } else { Ok(()) }
    }

    #[allow(unsafe_code)]
    fn GetNextStream(&self, _flags: i32, name: &BSTR, _full_name: &BSTR) -> windows::core::Result<IStream> {
        self.finish();
        if self.stop.load(Ordering::Relaxed) {
            return Err(E_ABORT.into());
        }
        // SAFETY: a stream on memory of its own, freed with the stream.
        let stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }?;
        let mut pages = self.pages.lock().unwrap();
        let named = name.to_string().to_lowercase();
        let back = named.contains("back") || (self.duplex && !named.contains("front") && *pages % 2 == 1);
        *self.page.lock().unwrap() = Some((stream.clone(), *pages, back));
        let _ = self.events.send(Msg::Started { page: *pages, back });
        *pages += 1;
        Ok(stream)
    }
}

/// A finished page's stream, read from its start.
#[allow(unsafe_code)]
fn contents(stream: &IStream) -> Option<Vec<u8>> {
    let mut stat = STATSTG::default();
    // SAFETY: the stream this transfer made; Stat, Seek and Read on it, into a buffer its size.
    unsafe {
        stream.Stat(&mut stat, STATFLAG_NONAME).ok()?;
        let len = usize::try_from(stat.cbSize).ok()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut data = vec![0u8; len];
        let mut done = 0usize;
        while done < len {
            let mut read = 0u32;
            let chunk = (len - done).min(u32::MAX as usize) as u32;
            stream.Read(data[done..].as_mut_ptr().cast(), chunk, Some(&mut read)).ok().ok()?;
            if read == 0 {
                break;
            }
            done += read as usize;
        }
        data.truncate(done);
        (!data.is_empty()).then_some(data)
    }
}
