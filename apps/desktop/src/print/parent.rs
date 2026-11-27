//! The window as a portal dialog's parent (`parent_window`): `x11:XID` on X11; on Wayland the
//! toplevel exported with xdg-foreign (v2) on the window's own connection, `wayland:HANDLE`, so
//! the compositor keeps the dialog over our window and modal to it. The export lives while the
//! dialog is open.

use rune::raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::sync::Mutex;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exported_v2::{self, ZxdgExportedV2};
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exporter_v2::ZxdgExporterV2;

/// The export behind the open dialog.
static EXPORTED: Mutex<Option<Exported>> = Mutex::new(None);

struct Exported {
    conn: Connection,
    exported: ZxdgExportedV2,
    exporter: ZxdgExporterV2,
}

impl Drop for Exported {
    fn drop(&mut self) {
        self.exported.destroy();
        self.exporter.destroy();
        let _ = self.conn.flush();
    }
}

/// The dialog is gone (or the display is closing): stop exporting the window.
pub fn release() {
    EXPORTED.lock().unwrap().take();
}

/// `parent_window` for a portal dialog over `w` (empty when it can't be had).
pub fn window(w: &rune::WindowHandle) -> String {
    // An X11 parent as it is, or the Wayland surface to export.
    let window = w.with_raw_handle(|h| match h.as_raw() {
        RawWindowHandle::Xlib(x) => Some(Err(format!("x11:{:x}", x.window))),
        RawWindowHandle::Xcb(x) => Some(Err(format!("x11:{:x}", x.window.get()))),
        RawWindowHandle::Wayland(s) => Some(Ok(s.surface.as_ptr() as usize)),
        _ => None,
    });
    match window.ok().flatten() {
        Some(Err(x11)) => x11,
        Some(Ok(surface)) => {
            let display = w.with_raw_display_handle(|d| match d.as_raw() {
                RawDisplayHandle::Wayland(d) => Some(d.display.as_ptr() as usize),
                _ => None,
            });
            match display.ok().flatten().and_then(|d| export(d, surface)) {
                Some((handle, e)) => {
                    *EXPORTED.lock().unwrap() = Some(e);
                    format!("wayland:{handle}")
                }
                None => String::new(),
            }
        }
        None => String::new(),
    }
}

#[derive(Default)]
struct State {
    exporter: Option<ZxdgExporterV2>,
    handle: Option<String>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(st: &mut Self, reg: &wl_registry::WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, .. } = e
            && interface == ZxdgExporterV2::interface().name
            && st.exporter.is_none()
        {
            st.exporter = Some(reg.bind(name, 1, qh, ()));
        }
    }
}

impl Dispatch<ZxdgExporterV2, ()> for State {
    fn event(_: &mut Self, _: &ZxdgExporterV2, _: <ZxdgExporterV2 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZxdgExportedV2, ()> for State {
    fn event(st: &mut Self, _: &ZxdgExportedV2, e: zxdg_exported_v2::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zxdg_exported_v2::Event::Handle { handle } = e {
            st.handle = Some(handle);
        }
    }
}

/// Export the toplevel `surface` of `display` (Rune's own, borrowed on the UI thread) on an
/// event queue of our own.
fn export(display: usize, surface: usize) -> Option<(String, Exported)> {
    // SAFETY: Rune's live `wl_display`; we add a queue to it and never close it.
    let backend = unsafe { Backend::from_foreign_display(display as *mut _) };
    let conn = Connection::from_backend(backend);
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    let mut st = State::default();
    let _registry = conn.display().get_registry(&qh, ());
    queue.roundtrip(&mut st).ok()?;
    let exporter = st.exporter.clone()?;
    // SAFETY: Rune's live `wl_surface` for the window, on the same display.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface as *mut _) }.ok()?;
    let surface = WlSurface::from_id(&conn, id).ok()?;
    let exported = exporter.export_toplevel(&surface, &qh, ());
    queue.roundtrip(&mut st).ok()?;
    let handle = st.handle.take()?;
    Some((handle, Exported { conn, exported, exporter }))
}
