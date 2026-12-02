//! Being the default PDF reader, without the `fs` feature (the browser build: the system's file
//! associations aren't the page's to change): never offered. The real module is src/default_app.rs.

use crate::app::App;
use rune::El;
use rune_kit::Kit;

pub enum Status {
    Default,
    Other,
    Unavailable,
}

#[derive(Clone)]
pub enum Note {
    Choose,
    Failed(String),
}

/// Not known: Settings shows nothing about it.
pub fn state() -> (Option<Status>, bool, Option<Note>) {
    (None, false, None)
}

#[derive(Default)]
pub struct Offer;

impl Offer {
    pub fn showing(&self) -> bool {
        false
    }
}

pub fn news() -> bool {
    false
}
pub fn refresh() {}
pub fn set(_s: &mut App) {}
pub fn settle(_s: &mut App) {}
pub fn opened(_s: &mut App) {}
pub fn focused(_s: &mut App) {}
pub fn acted(_s: &mut App) {}
pub fn in_real_use(_s: &mut App) -> bool {
    false
}
pub fn due(_s: &mut App) -> bool {
    false
}
pub fn toast(_s: &App, _k: &Kit, _window_w: Option<f32>) -> Option<El> {
    None
}
