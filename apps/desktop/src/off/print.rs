//! Printing without the `printing` feature (the browser build): the names the rest of the app
//! uses, doing nothing. The real module is src/print.

use crate::app::App;
use rune::Tx;

#[derive(Default)]
pub struct Printing;

/// No dialogs to parent.
pub fn attach(app: rune::App<App>) -> rune::App<App> {
    app
}
pub fn open(_s: &mut App, _tx: &mut Tx) {}
pub fn save_as_pdf(_s: &mut App, _tx: &mut Tx) {}
pub fn poll(_s: &mut App, _tx: &mut Tx) -> bool {
    false
}
pub fn pill(_s: &App) -> Option<String> {
    None
}
