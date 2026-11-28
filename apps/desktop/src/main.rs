//! The desktop reader: a thin Rune shell over reader-core.
// A Windows GUI program, so opening the app shows no console window (the CLI is the console one).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(feature = "alloc-stats")]
#[global_allocator]
static COUNTING: reader_core::memtag::Counting = reader_core::memtag::Counting;

mod about;
mod app;
mod scan;
mod arrange;
mod boot;
mod brand;
mod chrome;
#[cfg(target_os = "macos")]
mod cli_tool;
mod compare;
mod edit;
mod export;
mod frames;
mod gpu;
mod i18n;
mod keys;
mod launch;
mod layout;
mod logs;
mod menu;
mod nav;
mod open_url;
mod ocr;
mod outline;
mod print;
mod recovery;
mod repair;
mod session;
mod settings;
mod shortcuts;
mod split;
mod tab;
mod tiles;
mod tools;
mod viewer;

use app::App;
use rune::{AppSpec, Cx, El, PopupMenuRequest, Tx, col};

/// The window size the app opens at.
pub const WINDOW: (f32, f32) = (1180.0, 860.0);

fn view(s: &App, cx: &mut Cx<App>) -> El {
    launch::mark("app.view.first");
    let dark = cx.system_dark();
    let insets = cx.chrome_insets();
    // The strip's width matters only while the tabs can't all have their full width.
    let fits = chrome::full_strip_w(s.tabs.len());
    let strip_w = cx.layout_with(chrome::STRIP, move |r| (r[2] < fits).then_some(r[2])).flatten();
    let k = chrome::kit(dark);
    launch::mark("app.kit");
    cx.caption_color(chrome::caption(k));
    cx.help_look(chrome::help_look(k));
    let root = col()
        .key("root")
        .w_full()
        .h_full()
        .fill(k.c.bg_deep)
        .on_drop_files(|s: &mut App, files: &[std::path::PathBuf], tx: &mut Tx| {
            s.drop_hover = false;
            // A file dropped on a split's chooser with ⌥ (Alt) held is compared (it's old).
            if tx.mods().alt
                && let Some(sp) = &mut s.split
                && sp.choosing()
            {
                sp.compare_pick = true;
            }
            // Images on an empty window: a new document of them (with a document open, images
            // go on a page or in the sidebar, which take them first).
            let images: Vec<std::path::PathBuf> = files.iter().filter(|f| edit::image_pages::is_image(f)).cloned().collect();
            if !images.is_empty() && s.tabs.is_empty() {
                edit::image_pages::new_document(s, &images);
            }
            for f in files.iter().filter(|f| edit::image_pages::is_pdf(f)) {
                s.open_path(f.clone());
            }
        })
        .on_drop_hover(|s: &mut App, over: bool, tx: &mut Tx| {
            tx.instant();
            s.drop_hover = over;
        })
        .accepts_drag(|s: &App, paths: &[std::path::PathBuf]| paths.iter().any(|p| edit::image_pages::is_pdf(p)) || (s.tabs.is_empty() && paths.iter().any(|p| edit::image_pages::is_image(p))))
        .accepts_files(|p| edit::image_pages::is_pdf(p) || edit::image_pages::is_image(p))
        .on_key_up(keys::on_key_up)
        .on_button(nav::on_button)
        .child(chrome::tab_bar(s, k, insets, strip_w))
        .child(chrome::body(s, k, dark, viewer::viewer(s, k, dark)));
    // Linux has no native pop-up menus: Rune hands them over and rune-kit draws them.
    let mut layer = Vec::new();
    layer.extend(tools::drag_el(s, k));
    edit::markup::layers(s, k, &mut layer);
    arrange::layers(s, k, &mut layer);
    scan::layers(s, k, &mut layer);
    edit::redact::dialog(s, k, &mut layer);
    edit::dialogs(s, k, &mut layer);
    export::dialog(s, k, &mut layer);
    edit::closing_dialog(s, k, &mut layer);
    settings::dialog(s, k, &mut layer);
    about::dialog(s, k, &mut layer);
    #[cfg(target_os = "macos")]
    cli_tool::dialog(s, k, &mut layer);
    recovery::dialog(s, k, &mut layer);
    recovery::failed_dialog(s, k, &mut layer);
    recovery::result_dialog(s, k, &mut layer);
    // Last, so a menu a dialog opens (Settings' Language) is over the dialog, not under its scrim.
    if let Some(req) = &s.popup {
        let _ = rune_kit::Menu::from_popup_menu("popup", req, |s: &mut App, picked, tx: &mut Tx| {
            s.popup = None;
            tx.resolve_popup_menu(picked);
        })
        .build(k, &mut layer);
    }
    launch::mark("app.view.built");
    // The window lays out in the interface's language's direction (the pages keep the PDF's).
    rune_kit::root(root, layer).dir(i18n::direction())
}

fn main() {
    reader_core::memtag::set(reader_core::memtag::Tag::Ui);
    launch::start();
    // First, so a panic anywhere after it is in the log.
    // The interface's language is worked out beside the rest of the launch (`i18n::init` below).
    i18n::start();
    logs::init();
    launch::mark("logs.started");
    // Wayland app_id and X11 WM_CLASS: desktops match it to the .desktop entry and its icon
    // (scripts/linux-desktop-entry.sh names both after it).
    rune::set_app_id(brand::BUNDLE_ID);
    // The windows' icon where the desktop doesn't take it from the bundle or the desktop entry:
    // the executable's own icon on Windows (build.rs), on Linux the
    // 256 px PNG (X11, and Wayland compositors with xdg-toplevel-icon).
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = rune::set_app_icon(include_bytes!("../assets/icon/png/icon-256.png"));
    frames::init();
    // The theme's kit is parsed from its tokens once per appearance; do it while AppKit starts.
    std::thread::spawn(|| {
        chrome::kit(true);
        chrome::kit(false);
    });
    // The GPU device is made on a thread while AppKit starts. Not the page pipelines: built
    // beside AppKit's launch they put the window on screen ~10 ms later (src/gpu.rs).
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
        .titlebar(rune::Titlebar::new(chrome::TITLEBAR_H).traffic_lights(chrome::TRAFFIC_LIGHTS.0, chrome::TRAFFIC_LIGHTS.1))
        // ⌥ (Alt) held moves one pane of a synced split alone.
        .on_modifiers(|s: &mut App, m: rune::Mods, tx: &mut Tx| {
            if !split::alt(s, m.alt) {
                tx.live_only();
            }
        });
    // GPU pages draw in Rune's frame through a compositor; without one the frame is Rune's own.
    #[cfg(feature = "gpu")]
    let app = if gpu::enabled() {
        app.compositor(gpu::compositor(std::env::var_os(brand::env_var("TRACE")).is_some()))
    } else {
        app
    };
    let app = app
        .on_open_files(|s: &mut App, files: &[std::path::PathBuf], _tx: &mut rune::Tx| {
            for f in files {
                s.open_path(f.clone());
            }
        })
        .on_quit(|s: &mut App, _tx: &mut rune::Tx| {
            s.save_session(true);
            recovery::flush(s);
            for t in s.tabs.iter().filter(|t| t.edit.untitled) {
                edit::image_pages::forget(&t.path);
            }
            // The process may end inside Rune's quit (macOS): no GPU build may outlive it.
            gpu::settle();
            reader_log::flush();
        })
        .on_window(print::on_window)
        .on_popup_menu(|s: &mut App, req: PopupMenuRequest, _tx: &mut Tx| s.popup = Some(req))
        .on_close_request(edit::on_close_request)
        .on_quit_request(edit::on_quit_request)
        .on_frame_encoded(|f| {
            launch::on_encoded(f);
            frames::on_encoded(f);
        })
        .on_frame_presented(|p| {
            launch::on_presented(p);
            frames::on_presented(p);
        });
    // The menu bar names the window's commands (`menu.rs`).
    // Elsewhere Rune has no menu bar; the titlebar's menu button opens the same commands.
    i18n::init();
    launch::mark("i18n.started");
    let app = if cfg!(target_os = "macos") { menu::items().into_iter().fold(app, rune::App::menu_item) } else { app };
    // To put the user's changed shortcuts in the menu bar (`menu::refresh`).
    menu::set_handle(app.handle());
    app.run();
    // A run that returns (headless, and Linux windows) exits next: no GPU build may outlive it.
    gpu::settle();
}
#[cfg(test)]
mod tests {
    use super::*;

    /// The tab row's left and right ends of its tabs, with the window's controls taking
    /// `leading` and `trailing` points (as the native window reports them: the traffic lights at
    /// the leading edge on macOS, at the trailing edge right to left, none in full screen). The
    /// start is the row's first control: off macOS the menu button, with the tabs after it.
    fn tab_span(leading: f32, trailing: f32) -> (f32, f32) {
        let mut rt = rune::Runtime::new(app::init(), view, (1180.0, 860.0), rune::Env::new(true, 2.0));
        let mut insets = rune::ChromeInsets::default();
        insets.leading = leading;
        insets.trailing = trailing;
        insets.height = chrome::TITLEBAR_H;
        rt.set_chrome_insets(insets);
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let rect = |key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).map(|e| e.rect);
        let r = rect("tabs-tabs").expect("tab slot");
        let start = match rect("app-menu") {
            Some(m) => {
                if cfg!(target_os = "macos") {
                    panic!("macOS has a menu bar, not a menu button");
                }
                assert!(r[0] >= m[0] + m[2], "the tabs start after the menu button");
                m[0]
            }
            None => r[0],
        };
        (start, r[0] + r[2])
    }

    /// The first page renders for `chrome::viewport_in` while the window is made; if the laid-out
    /// viewer were another size, it would be laid out and rendered again. (A launch with a tab:
    /// a window with none has no toolbar.) With the tools row restored too.
    #[test]
    fn the_viewport_guess_is_the_layout() {
        for row in [false, true] {
            let mut state = app::init();
            state.open_path("no-such.pdf".into());
            state.tools = row;
            let mut rt = rune::Runtime::new(state, view, WINDOW, rune::Env::new(true, 2.0));
            let mut insets = rune::ChromeInsets::default();
            insets.leading = 74.0;
            insets.height = chrome::TITLEBAR_H;
            rt.set_chrome_insets(insets);
            rt.frame(0.0);
            rt.frame(1.0 / 60.0);
            let r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("viewport")).expect("viewport").rect;
            assert_eq!([r[2], r[3]], chrome::viewport_in(WINDOW, false, row), "with the tools row {row}");
        }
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