//! What the person sees of agents: the strip over the pages while one works (Stop, Resume), the
//! Agents section of Settings (OpenCode, other apps), and the offer to connect OpenCode.

use crate::app::App;
use rune::El;
use rune_kit::Kit;

/// The strip under the toolbar while an agent works in the shown document.
pub fn strip(s: &App, k: &Kit) -> Option<El> {
    todo!("{}{}", s.tabs.len(), k.c.text_base.r)
}

/// Settings' Agents section, its own block so it can move to a page of its own.
pub fn settings(s: &App, k: &Kit) -> El {
    todo!("{}{}", s.tabs.len(), k.c.text_base.r)
}
