//! eSCL scanners found over DNS-SD (`_uscan._tcp`), and on Linux the USB ones ipp-usb exposes
//! at `localhost:60000`. The responder runs only while `discover` does.

use super::http::Url;
use crate::{Cancel, Connection, DeviceId, DeviceInfo, Error, ErrorKind, Result};
use std::time::{Duration, Instant};

pub(crate) fn discover(timeout: Duration, cancel: &Cancel, found: &mut dyn FnMut(DeviceInfo)) -> Result<()> {
    let end = Instant::now() + timeout;
    #[cfg(target_os = "linux")]
    if let Some(d) = ipp_usb() {
        found(d);
    }
    let daemon = mdns_sd::ServiceDaemon::new().map_err(|e| Error::new(ErrorKind::Io, format!("DNS-SD: {e}")))?;
    let rx = daemon.browse("_uscan._tcp.local.").map_err(|e| Error::new(ErrorKind::Io, format!("DNS-SD: {e}")))?;
    let mut seen = std::collections::HashSet::new();
    while !cancel.is_cancelled() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(mdns_sd::ServiceEvent::ServiceResolved(s)) => {
                if let Some(d) = info(&s)
                    && seen.insert(d.id.clone())
                {
                    found(d);
                }
            }
            Ok(_) | Err(mdns_sd::RecvTimeoutError::Timeout) => {}
            Err(mdns_sd::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = daemon.shutdown();
    Ok(())
}

/// An address a scanner on the network may announce: not this machine's own (loopback: a
/// network announcement naming it would make a call to a local service look like a scanner),
/// nor link-local (`169.254.169.254`, a cloud's metadata service), unspecified or multicast.
/// ipp-usb's USB scanners at `localhost` are found by asking it directly (`ipp_usb`).
fn announceable(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(a) => !(a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_multicast() || a.is_broadcast()),
        std::net::IpAddr::V6(a) => !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || (a.segments()[0] & 0xffc0) == 0xfe80),
    }
}

fn info(s: &mdns_sd::ResolvedService) -> Option<DeviceInfo> {
    let mut v4: Vec<_> = s.get_addresses_v4().into_iter().filter(|a| announceable(std::net::IpAddr::V4(*a))).collect();
    v4.sort();
    let host = match v4.first() {
        Some(a) => a.to_string(),
        // No address of its own: only a name that isn't this machine.
        None if s.get_addresses_v4().is_empty() => s.host.trim_end_matches('.').to_string(),
        None => return None,
    };
    if host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| !announceable(ip)) {
        return None;
    }
    let rs = s.get_property_val_str("rs").unwrap_or("eSCL").trim_matches('/');
    let url = Url { host: host.clone(), port: s.port, path: if rs.is_empty() { String::new() } else { format!("/{rs}") } };
    // Its path (TXT `rs`) goes into every request: only a path, nothing that breaks one apart.
    if !super::http::path_ok(&url.path) {
        return None;
    }
    let instance = mdns_sd::instance_name_unescaped(&s.fullname);
    let instance = instance.strip_suffix("._uscan._tcp.local.").unwrap_or(&instance);
    let name = s.get_property_val_str("ty").filter(|t| !t.is_empty()).unwrap_or(instance).to_string();
    let uuid = s.get_property_val_str("uuid").filter(|u| !u.is_empty()).map(str::to_string);
    Some(DeviceInfo { id: DeviceId::new("escl", &url.to_url()), name, connection: Connection::Network, uuid, address: Some(host) })
}

/// ipp-usb's first device, when it runs (a refused connection says no at once).
#[cfg(target_os = "linux")]
fn ipp_usb() -> Option<DeviceInfo> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], 60000));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(100)).ok()?;
    let mut d = super::probe("http://127.0.0.1:60000/eSCL").ok()?;
    d.connection = Connection::Usb;
    Some(d)
}
