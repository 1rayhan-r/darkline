//! The desktop reader: a thin Rune shell over reader-core.

mod app;
mod brand;
mod chrome;
mod frames;
mod keys;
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
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let mut body = row().key("body").w_full().grow(1.0);
    if let Some(side) = chrome::sidebar(s, &t, dark) {
        body = body.child(side);
    }
    body = body.child(viewer::viewer(s, dark));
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
    let spec = AppSpec {
        setup: Some(app::setup),
        poll: Some(app::poll),
        on_key: Some(keys::on_key),
        min_size: Some((480.0, 360.0)),
        ..AppSpec::new(brand::NAME, WINDOW, app::init, view)
    };
    frames::install(rune::App::new(spec))
        .on_open_files(|s: &mut App, files: &[std::path::PathBuf], _tx: &mut rune::Tx| {
            for f in files {
                s.open_path(f.clone());
            }
        })
        .on_quit(|s: &mut App, _tx: &mut rune::Tx| s.save_session(true))
        .run();
}
