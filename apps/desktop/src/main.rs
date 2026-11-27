//! The desktop reader: a thin Rune shell over reader-core.

mod app;
mod boot;
mod brand;
mod chrome;
mod frames;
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
    let insets = cx.chrome_insets();
    // The strip's width matters only while the tabs can't all have their full width.
    let fits = chrome::full_strip_w(s.tabs.len());
    let strip_w = cx.layout_with(chrome::STRIP, move |r| (r[2] < fits).then_some(r[2])).flatten();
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
        .child(chrome::tab_bar(s, &t, insets, dark, strip_w))
        .child(chrome::toolbar(s, &t))
        .child(body)
}

fn main() {
    launch::start();
    // Wayland app_id and X11 WM_CLASS: desktops match it to the .desktop entry and its icon
    // (scripts/linux-desktop-entry.sh names both after it).
    rune::set_app_id(brand::BUNDLE_ID);
    frames::init();
    // The GPU device and pipelines are made on a thread while AppKit starts.
    if std::env::var_os(brand::env_var("NO_PREWARM")).is_none() {
        rune::prewarm_gpu();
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
    // The tabs sit in the titlebar band, the traffic lights centred on them.
    let app = rune::App::new(spec)
        .titlebar(rune::Titlebar::new(chrome::TITLEBAR_H).traffic_lights(chrome::TRAFFIC_LIGHTS.0, chrome::TRAFFIC_LIGHTS.1));
    // GPU pages draw in Rune's frame through a compositor; without one the frame is Rune's own.
    #[cfg(feature = "gpu")]
    let app = if gpu::enabled() {
        app.compositor(gpu::compositor(std::env::var_os(brand::env_var("TRACE")).is_some()))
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
        .on_frame_encoded(|f| {
            launch::on_encoded(f);
            frames::on_encoded(f);
        })
        .on_frame_presented(|p| {
            launch::on_presented(p);
            frames::on_presented(p);
        })
        .run();
}
#[cfg(test)]
mod tests {
    use super::*;

    /// The tab row's left and right ends of its tabs, with the window's controls taking
    /// `leading` and `trailing` points (as the native window reports them: the traffic lights at
    /// the leading edge on macOS, at the trailing edge right to left, none in full screen).
    fn tab_span(leading: f32, trailing: f32) -> (f32, f32) {
        let mut rt = rune::Runtime::new(app::init(), view, (1180.0, 860.0), rune::Env::new(true, 2.0));
        let mut insets = rune::ChromeInsets::default();
        insets.leading = leading;
        insets.trailing = trailing;
        insets.height = chrome::TITLEBAR_H;
        rt.set_chrome_insets(insets);
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("tabs-tabs")).expect("tab slot").rect;
        (r[0], r[0] + r[2])
    }

    #[test]
    fn tabs_keep_clear_of_the_window_controls() {
        // macOS 26: three 14 pt buttons on a 23 pt pitch from the close button's x.
        let lights_end = chrome::TRAFFIC_LIGHTS.0 + 2.0 * 23.0 + 14.0;
        let (start, _) = tab_span(lights_end, 0.0);
        assert!(start >= lights_end + 8.0, "tabs start at {start}, the traffic lights end at {lights_end}");
        // Full screen: no traffic lights, the space comes back.
        let (start, _) = tab_span(0.0, 0.0);
        assert!(start < 20.0, "full screen keeps a {start} pt inset");
        // Right to left: the traffic lights at the right edge.
        let (_, end) = tab_span(0.0, lights_end);
        assert!(end <= 1180.0 - lights_end - 8.0, "tabs end at {end}, under the traffic lights");
    }
}