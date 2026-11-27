//! The desktop reader: a thin Rune shell over reader-core.

mod app;
mod boot;
mod brand;
mod chrome;
mod gpu;
mod keys;
mod launch;
mod layout;
mod ocr;
mod session;
mod tab;
mod tiles;
mod viewer;

use app::App;
use rune::tok;
use rune::{AppSpec, Cx, El, col, row};

/// The window size the app opens at.
pub const WINDOW: (f32, f32) = (1180.0, 860.0);

fn view(s: &App, cx: &mut Cx<App>) -> El {
    launch::mark("app.view.first");
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let mut body = row().key("body").w_full().grow(1.0);
    if let Some(side) = chrome::sidebar(s, &t, dark) {
        body = body.child(side);
    }
    body = body.child(viewer::viewer(s, dark));
    launch::mark("app.view.built");
    col()
        .key("root")
        .w_full()
        .h_full()
        .fill(t.bg)
        .on_drop_files(|s: &mut App, files: &[std::path::PathBuf], _tx: &mut rune::Tx| {
            for f in files {
                s.open_path(f.clone());
            }
        })
        .accepts_extensions(&["pdf"])
        .child(chrome::tab_bar(s, &t))
        .child(chrome::toolbar(s, &t))
        .child(body)
}

fn main() {
    launch::start();
    // Wayland app_id and X11 WM_CLASS: desktops match it to the .desktop entry and its icon
    // (scripts/linux-desktop-entry.sh names both after it).
    rune::set_app_id(brand::BUNDLE_ID);
    // The GPU device and pipelines are made on a thread while AppKit starts.
    if std::env::var_os(brand::env_var("NO_PREWARM")).is_none() {
        // The GPU page renderer dispatches compute indirectly, which Rune's native Metal backend
        // doesn't do: with it on, Rune draws through wgpu (gpu.rs).
        if gpu::enabled() {
            rune::prewarm_gpu_on(rune::GpuBackend::Wgpu);
        } else {
            rune::prewarm_gpu();
        }
    }
    // Open the document the first frame shows before Rune starts (not for headless runs).
    if !rune::is_headless() && std::env::var_os(brand::env_var("NO_BOOT")).is_none() {
        boot::start(true);
    }
    let spec = AppSpec {
        setup: Some(app::setup),
        poll: Some(app::poll),
        on_key: Some(keys::on_key),
        min_size: Some((480.0, 360.0)),
        ..AppSpec::new(brand::NAME, WINDOW, app::init, view)
    };
    let app = rune::App::new(spec);
    // GPU pages draw in Rune's frame through a compositor; without one the frame is Rune's own.
    #[cfg(feature = "gpu")]
    let app = if gpu::enabled() {
        app.gpu_backend(rune::GpuBackend::Wgpu).compositor(gpu::compositor(std::env::var_os(brand::env_var("TRACE")).is_some()))
    } else {
        app
    };
    app
        .on_open_files(|s: &mut App, files: &[std::path::PathBuf], _tx: &mut rune::Tx| {
            for f in files {
                s.open_path(f.clone());
            }
        })
        .on_quit(|s: &mut App, _tx: &mut rune::Tx| s.save_session(true))
        .on_frame_encoded(launch::on_encoded)
        .on_frame_presented(launch::on_presented)
        .run();
}
