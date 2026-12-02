//! COM for WIA: threads in the multithreaded apartment (WIA calls its transfer callbacks on RPC
//! threads, which an MTA takes without a message loop), a thread of its own that owns a device's
//! objects and makes every call on them, and WIA's properties read and written as Rust values.

use crate::*;
use std::sync::mpsc;
use windows::Win32::Devices::ImageAcquisition::{IWiaItem2, IWiaPropertyStorage, WIA_FLAG_VALUES, WIA_LIST_VALUES, WIA_PROP_FLAG, WIA_PROP_LIST, WIA_PROP_RANGE, WIA_RANGE_MAX, WIA_RANGE_MIN, WIA_RANGE_STEP};
use windows::Win32::System::Com::StructuredStorage::{PROPSPEC, PROPSPEC_0, PROPVARIANT, PRSPEC_PROPID, PropVariantClear};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Variant::{VARENUM, VT_BSTR, VT_CLSID, VT_I4, VT_INT, VT_LPWSTR, VT_UI4, VT_UINT, VT_VECTOR};
use windows::core::{GUID, Interface};

/// This thread in the MTA while it's held.
pub struct Apartment(());

impl Apartment {
    #[allow(unsafe_code)]
    pub fn enter() -> Result<Self> {
        // SAFETY: paired with CoUninitialize in drop, on the same thread (Apartment isn't Send).
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().map_err(|e| Error::new(ErrorKind::Io, format!("COM: {e}")))?;
        Ok(Self(()))
    }
}

impl Drop for Apartment {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the CoInitializeEx of enter, on this thread.
        unsafe { CoUninitialize() };
    }
}

/// A COM object of the MTA, which any thread in the MTA may call: carried to one that is.
pub struct Mta<T>(pub T);
// SAFETY: only objects made in the MTA go in, and they're only called from threads in the MTA.
#[allow(unsafe_code)]
unsafe impl<T> Send for Mta<T> {}

/// `f` on a thread of its own in the MTA, so a caller's thread (the UI's, or one in another
/// apartment) is never joined to COM.
pub fn on_mta<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    std::thread::Builder::new()
        .name("wia".into())
        .spawn(move || {
            let _mta = Apartment::enter()?;
            f()
        })?
        .join()
        .unwrap_or_else(|_| Err(Error::new(ErrorKind::Failed, "WIA: a call panicked")))
}

type Job<S> = Box<dyn FnOnce(&mut S) + Send>;

/// A thread in the MTA owning `S` (made there, never leaving it), running jobs on it in order.
pub struct Worker<S> {
    jobs: mpsc::Sender<Job<S>>,
}

impl<S: 'static> Worker<S> {
    pub fn start(make: impl FnOnce() -> Result<S> + Send + 'static) -> Result<Self> {
        let (jobs, todo) = mpsc::channel::<Job<S>>();
        let (made_tx, made) = mpsc::channel();
        std::thread::Builder::new().name("wia-device".into()).spawn(move || {
            let mta = match Apartment::enter() {
                Ok(a) => a,
                Err(e) => return drop(made_tx.send(Err(e))),
            };
            let mut s = match make() {
                Ok(s) => s,
                Err(e) => return drop(made_tx.send(Err(e))),
            };
            let _ = made_tx.send(Ok(()));
            for job in todo {
                job(&mut s);
            }
            // The device's objects go before the apartment does.
            drop(s);
            drop(mta);
        })?;
        made.recv().map_err(|_| gone())??;
        Ok(Self { jobs })
    }

    /// `f` on the thread, waiting for its answer.
    pub fn run<T: Send + 'static>(&self, f: impl FnOnce(&mut S) -> T + Send + 'static) -> Result<T> {
        let (tx, rx) = mpsc::channel();
        self.spawn(move |s| drop(tx.send(f(s))))?;
        rx.recv().map_err(|_| gone())
    }

    /// `f` on the thread, not waiting.
    pub fn spawn(&self, f: impl FnOnce(&mut S) + Send + 'static) -> Result<()> {
        self.jobs.send(Box::new(f)).map_err(|_| gone())
    }
}

fn gone() -> Error {
    Error::new(ErrorKind::Failed, "WIA: the device's thread ended")
}

/// The values a property takes.
#[derive(Debug, PartialEq)]
pub enum Valid {
    List(Vec<i32>),
    Range { min: i32, max: i32, step: i32 },
    /// The bits that may be set.
    Flags(i32),
}

/// An item's (or a device's) properties.
pub struct Props(IWiaPropertyStorage);

/// A property's value, cleared when dropped.
struct Var(PROPVARIANT);

impl Drop for Var {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: a PROPVARIANT WIA filled (or an empty one), cleared once.
        let _ = unsafe { PropVariantClear(&mut self.0) };
    }
}

impl Var {
    #[allow(unsafe_code)]
    fn vt(&self) -> VARENUM {
        // SAFETY: vt is valid in every PROPVARIANT.
        unsafe { self.0.Anonymous.Anonymous.vt }
    }
}

fn spec(id: u32) -> PROPSPEC {
    PROPSPEC { ulKind: PRSPEC_PROPID, Anonymous: PROPSPEC_0 { propid: id } }
}

impl Props {
    pub fn new(storage: IWiaPropertyStorage) -> Self {
        Self(storage)
    }

    pub fn of(item: &IWiaItem2) -> Result<Self> {
        item.cast().map(Self).map_err(|e| Error::new(ErrorKind::Failed, format!("WIA: no properties ({e})")))
    }

    #[allow(unsafe_code)]
    fn read(&self, id: u32) -> Option<Var> {
        let mut v = Var(PROPVARIANT::default());
        // SAFETY: one spec, one PROPVARIANT to fill (VT_EMPTY when the property isn't there).
        unsafe { self.0.ReadMultiple(1, &spec(id), &mut v.0) }.ok()?;
        Some(v)
    }

    #[allow(unsafe_code)]
    pub fn int(&self, id: u32) -> Option<i32> {
        let v = self.read(id)?;
        // SAFETY: lVal is the member for these types.
        [VT_I4, VT_UI4, VT_INT, VT_UINT].contains(&v.vt()).then(|| unsafe { v.0.Anonymous.Anonymous.Anonymous.lVal })
    }

    #[allow(unsafe_code)]
    pub fn string(&self, id: u32) -> Option<String> {
        let v = self.read(id)?;
        // SAFETY: the member of the type vt names.
        let s = unsafe {
            match v.vt() {
                VT_BSTR => v.0.Anonymous.Anonymous.Anonymous.bstrVal.to_string(),
                VT_LPWSTR => v.0.Anonymous.Anonymous.Anonymous.pwszVal.to_string().ok()?,
                _ => return None,
            }
        };
        Some(s)
    }

    /// What `id` may be set to, when the driver says.
    #[allow(unsafe_code)]
    pub fn valid(&self, id: u32) -> Option<Valid> {
        let mut flags = 0u32;
        let mut v = Var(PROPVARIANT::default());
        // SAFETY: one spec; WIA fills its flags and the vector of valid values.
        unsafe { self.0.GetPropertyAttributes(1, &spec(id), &mut flags, &mut v.0) }.ok()?;
        if v.vt() != VARENUM(VT_VECTOR.0 | VT_I4.0) && v.vt() != VARENUM(VT_VECTOR.0 | VT_UI4.0) {
            return None;
        }
        // SAFETY: a VT_VECTOR of 4-byte integers: cal's count and elements.
        let all: Vec<i32> = unsafe {
            let cal = v.0.Anonymous.Anonymous.Anonymous.cal;
            if cal.pElems.is_null() { Vec::new() } else { std::slice::from_raw_parts(cal.pElems, cal.cElems as usize).to_vec() }
        };
        let at = |i: u32| all.get(i as usize).copied();
        if flags & WIA_PROP_LIST != 0 {
            Some(Valid::List(all.get(WIA_LIST_VALUES as usize..).unwrap_or_default().to_vec()))
        } else if flags & WIA_PROP_RANGE != 0 {
            Some(Valid::Range { min: at(WIA_RANGE_MIN)?, max: at(WIA_RANGE_MAX)?, step: at(WIA_RANGE_STEP).unwrap_or(1).max(1) })
        } else if flags & WIA_PROP_FLAG != 0 {
            Some(Valid::Flags(at(WIA_FLAG_VALUES)?))
        } else {
            None
        }
    }

    #[allow(unsafe_code)]
    pub fn set_int(&self, id: u32, value: i32) -> Result<()> {
        let mut v = PROPVARIANT::default();
        // SAFETY: a VT_I4 PROPVARIANT owning nothing, written once.
        unsafe {
            let inner = &mut v.Anonymous.Anonymous;
            inner.vt = VT_I4;
            inner.Anonymous.lVal = value;
            self.0.WriteMultiple(1, &spec(id), &v, 2)
        }
        .map_err(|e| Error::new(ErrorKind::Failed, format!("WIA: property {id} not set to {value} ({e})")))
    }

    #[allow(unsafe_code)]
    pub fn set_guid(&self, id: u32, value: &GUID) -> Result<()> {
        let mut g = *value;
        let mut v = PROPVARIANT::default();
        // SAFETY: a VT_CLSID PROPVARIANT pointing at g, which outlives the call; never cleared.
        unsafe {
            let inner = &mut v.Anonymous.Anonymous;
            inner.vt = VT_CLSID;
            inner.Anonymous.puuid = &mut g;
            self.0.WriteMultiple(1, &spec(id), &v, 2)
        }
        .map_err(|e| Error::new(ErrorKind::Failed, format!("WIA: property {id} not set ({e})")))
    }
}
