//! eSCL announcements through Windows' own DNS-SD (`DnsServiceBrowse`, `DnsServiceResolve`,
//! Windows 10 1809 and later): the DNS Client service sends and hears the multicast for every
//! app, under its own firewall rule, so this process binds no socket and Windows Firewall asks
//! nothing.

use super::mdns::Found;
use crate::{Cancel, Error, ErrorKind, Result};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::DNS_REQUEST_PENDING;
use windows_sys::Win32::NetworkManagement::Dns::*;

enum Event {
    Named(String),
    Resolved(Found),
}

/// What a callback hears through, on a thread of Windows' own. Each one lives for the rest of the
/// process (a few dozen bytes a scanner): the sender is taken out when discovery ends, so a call
/// that comes after a cancel does nothing, and none can find it freed.
struct Context {
    tx: Mutex<Option<Sender<Event>>>,
    /// The name asked about, NUL-terminated, for as long as Windows may read it.
    name: Vec<u16>,
    done: AtomicBool,
}

impl Context {
    fn new(tx: &Sender<Event>, name: &str) -> &'static Context {
        Box::leak(Box::new(Context { tx: Mutex::new(Some(tx.clone())), name: name.encode_utf16().chain([0]).collect(), done: AtomicBool::new(false) }))
    }

    fn send(&self, e: Event) {
        if let Ok(tx) = self.tx.lock()
            && let Some(tx) = tx.as_ref()
        {
            let _ = tx.send(e);
        }
    }

    fn close(&self) {
        if let Ok(mut tx) = self.tx.lock() {
            *tx = None;
        }
    }

    fn as_ptr(&'static self) -> *mut c_void {
        (self as *const Context).cast_mut().cast()
    }
}

pub(super) fn browse(timeout: Duration, cancel: &Cancel, found: &mut dyn FnMut(Found)) -> Result<()> {
    let end = Instant::now() + timeout;
    let (tx, rx) = channel();
    let ctx = Context::new(&tx, "_uscan._tcp.local");
    let request = DNS_SERVICE_BROWSE_REQUEST {
        Version: DNS_QUERY_REQUEST_VERSION1,
        InterfaceIndex: 0,
        QueryName: ctx.name.as_ptr(),
        Anonymous: DNS_SERVICE_BROWSE_REQUEST_0 { pBrowseCallback: Some(browsed) },
        pQueryContext: ctx.as_ptr(),
    };
    let mut handle = DNS_SERVICE_CANCEL { reserved: std::ptr::null_mut() };
    // SAFETY: the request's name and context outlive the browse (they're never freed).
    let status = unsafe { DnsServiceBrowse(&request, &mut handle) };
    if status != DNS_REQUEST_PENDING {
        ctx.close();
        return Err(Error::new(ErrorKind::Io, format!("DNS-SD: DnsServiceBrowse failed ({status})")));
    }
    let mut named = HashSet::new();
    let mut resolving: Vec<(&'static Context, DNS_SERVICE_CANCEL)> = Vec::new();
    while !cancel.is_cancelled() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(Event::Named(n)) => {
                if named.insert(n.clone())
                    && let Some(r) = resolve(&tx, &n)
                {
                    resolving.push(r);
                }
            }
            Ok(Event::Resolved(f)) => found(f),
            Err(_) => {}
        }
    }
    // SAFETY: the handles DnsServiceBrowse and DnsServiceResolve filled in; a resolve that
    // already answered isn't cancelled.
    unsafe {
        DnsServiceBrowseCancel(&handle);
        for (c, h) in &resolving {
            if !c.done.load(Ordering::Acquire) {
                DnsServiceResolveCancel(h);
            }
            c.close();
        }
    }
    ctx.close();
    Ok(())
}

/// Ask for an instance's host, port, addresses and TXT.
fn resolve(tx: &Sender<Event>, name: &str) -> Option<(&'static Context, DNS_SERVICE_CANCEL)> {
    let ctx = Context::new(tx, name);
    let request = DNS_SERVICE_RESOLVE_REQUEST {
        Version: DNS_QUERY_REQUEST_VERSION1,
        InterfaceIndex: 0,
        QueryName: ctx.name.as_ptr().cast_mut(),
        pResolveCompletionCallback: Some(resolved),
        pQueryContext: ctx.as_ptr(),
    };
    let mut handle = DNS_SERVICE_CANCEL { reserved: std::ptr::null_mut() };
    // SAFETY: as for the browse; Windows reads the name, never writes it.
    let status = unsafe { DnsServiceResolve(&request, &mut handle) };
    if status == DNS_REQUEST_PENDING {
        Some((ctx, handle))
    } else {
        ctx.close();
        None
    }
}

/// The browse's answers: an instance's name in each PTR record (a TTL of 0 is its goodbye).
unsafe extern "system" fn browsed(status: u32, context: *const c_void, records: *const DNS_RECORDW) {
    // SAFETY: the context `browse` gave, never freed; the records are Windows', ours to free.
    let ctx = unsafe { &*context.cast::<Context>() };
    let mut r = records;
    while !r.is_null() {
        let rec = unsafe { &*r };
        if status == 0
            && rec.wType == DNS_TYPE_PTR
            && rec.dwTtl > 0
            && let Some(n) = unsafe { wide(rec.Data.PTR.pNameHost) }
        {
            ctx.send(Event::Named(n));
        }
        r = rec.pNext;
    }
    if !records.is_null() {
        unsafe { DnsFree(records.cast(), DnsFreeRecordList) };
    }
}

unsafe extern "system" fn resolved(status: u32, context: *const c_void, instance: *const DNS_SERVICE_INSTANCE) {
    // SAFETY: the context `resolve` gave, never freed; the instance is Windows', ours to free.
    let ctx = unsafe { &*context.cast::<Context>() };
    ctx.done.store(true, Ordering::Release);
    if instance.is_null() {
        return;
    }
    if status == 0 {
        let i = unsafe { &*instance };
        let full = unsafe { wide(i.pszInstanceName) }.unwrap_or_default();
        let v4 = if i.ip4Address.is_null() { Vec::new() } else { vec![Ipv4Addr::from(unsafe { *i.ip4Address }.to_ne_bytes())] };
        let mut txt = HashMap::new();
        for n in 0..i.dwPropertyCount as usize {
            if let Some(k) = unsafe { wide(*i.keys.add(n)) } {
                txt.insert(k.to_ascii_lowercase(), unsafe { wide(*i.values.add(n)) }.unwrap_or_default());
            }
        }
        ctx.send(Event::Resolved(Found { instance: instance_name(&full), host: unsafe { wide(i.pszHostName) }.unwrap_or_default(), v4, port: i.wPort, txt }));
    }
    unsafe { DnsServiceFreeInstance(instance) };
}

/// A NUL-terminated UTF-16 string Windows gave.
unsafe fn wide(p: *const u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let mut n = 0;
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    Some(String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) }))
}

/// An instance's name as people read it: the service type taken off, `\DDD` and `\c` undone.
fn instance_name(full: &str) -> String {
    let name = full.trim_end_matches('.');
    let name = name.strip_suffix("._uscan._tcp.local").unwrap_or(name);
    let b = name.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            let digits = b.get(i + 1..i + 4).filter(|d| d.iter().all(u8::is_ascii_digit));
            match digits.and_then(|d| std::str::from_utf8(d).ok()?.parse::<u8>().ok()) {
                Some(c) => {
                    out.push(c);
                    i += 4;
                }
                None => {
                    out.push(b[i + 1]);
                    i += 2;
                }
            }
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
