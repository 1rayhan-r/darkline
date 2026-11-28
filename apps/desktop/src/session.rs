//! Open tabs, each tab's page and zoom, saved off the UI thread and restored on launch.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const VERSION: u32 = 1;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SavedTab {
    pub path: PathBuf,
    /// 0-based page at the top of the view, and how far down it the view starts (0..1).
    pub page: usize,
    pub page_offset: f32,
    pub zoom: f32,
    /// `"width"`, `"page"` or `"none"`.
    pub fit: String,
    /// Pages per row (1, 2, 4, 8 or 16), and the spread options the reader chose (unset: as
    /// the file asks).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub per_row: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r2l: Option<bool>,
    /// The second view of a document split against itself (`Session::split`): its camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second: Option<Box<SavedTab>>,
}

/// Two panes (split.rs): their tabs (indices in `Session::tabs`, the same twice for one
/// document split against itself), which is focused, stacked or side by side, the left (top)
/// pane's share, and the sync offset (pages, page widths) when locked.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SavedSplit {
    pub tabs: [usize; 2],
    pub focus: usize,
    #[serde(default)]
    pub stacked: bool,
    pub ratio: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<[f32; 2]>,
    /// A comparison: left old, right new (it runs again on launch).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compare: bool,
}

fn one() -> u8 {
    1
}

fn is_one(n: &u8) -> bool {
    *n == 1
}

impl SavedTab {
    pub fn restore(&self) -> crate::tab::Restore {
        let per_row = if crate::layout::Arrange::COUNTS.contains(&self.per_row) { self.per_row } else { 1 };
        crate::tab::Restore { page: self.page, page_offset: self.page_offset, zoom: self.zoom, per_row, cover: self.cover, r2l: self.r2l }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub version: u32,
    pub active: usize,
    pub sidebar: bool,
    pub tabs: Vec<SavedTab>,
    /// Files closed most recently, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<PathBuf>,
    /// The tools row and markup mode's row, shown when the window was closed.
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub markup: bool,
    /// The tools row's own order of tool ids (`tools::SEP` between groups); unset is the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_ids: Option<Vec<String>>,
    /// Outline entries the reader folded or unfolded, per document, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folds: Vec<Folds>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<SavedSplit>,
    /// The last split of two documents was left synced: the next one starts so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sync_two: bool,
}

/// A document's outline entries whose open state the reader changed from the file's (rows in
/// the sidebar's order), kept while the outline has `rows` entries.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Folds {
    pub path: PathBuf,
    pub rows: usize,
    pub changed: Vec<u32>,
}

pub fn file(state_dir: &Path) -> PathBuf {
    state_dir.join("session.json")
}

pub fn load(state_dir: &Path) -> Option<Session> {
    let bytes = std::fs::read(file(state_dir)).ok()?;
    let s: Session = match serde_json::from_slice(&bytes) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("the saved session in {} doesn't read, starting without it: {e}", file(state_dir).display());
            return None;
        }
    };
    if s.version != VERSION {
        tracing::info!("the saved session is version {}, not {VERSION}: starting without it", s.version);
        return None;
    }
    tracing::debug!("restoring {} tab(s)", s.tabs.len());
    Some(s)
}

/// Write atomically (temp file and rename). Call off the UI thread, or at quit.
pub fn save(state_dir: &Path, s: &Session) -> std::io::Result<()> {
    // A temporary file under a random name, created new: never one a fixed name lets someone
    // plant ahead (a symlink there would be written through), nor one two instances share.
    reader_core::private::dir(state_dir)?;
    reader_core::private::write(&file(state_dir), &serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?)
}

pub fn save_or_log(state_dir: &Path, s: &Session) {
    if let Err(e) = save(state_dir, s) {
        tracing::warn!("can't save the session in {}: {e}", state_dir.display());
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// A symlink planted where a fixed temporary name would go is never written through, and the
    /// session still saves (and saves again over itself).
    #[cfg(unix)]
    #[test]
    fn saving_never_writes_through_a_planted_link() {
        let dir = std::env::temp_dir().join(format!("reader-session-{}", std::process::id()));
        let state = dir.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let victim = dir.join("victim");
        std::fs::write(&victim, b"keep").unwrap();
        std::os::unix::fs::symlink(&victim, state.join("session.json.tmp")).unwrap();
        let s = Session { version: VERSION, ..Default::default() };
        save(&state, &s).unwrap();
        save(&state, &s).unwrap();
        let victim_after = std::fs::read(&victim).unwrap();
        let back = load(&state);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(victim_after, b"keep", "the link's target was overwritten");
        assert_eq!(back, Some(s));
    }

    #[test]
    fn pages_per_row_and_the_spread_options_come_back_and_single_saves_as_before() {
        let one = SavedTab { path: "a.pdf".into(), page: 3, zoom: 1.0, fit: "width".into(), per_row: 1, ..Default::default() };
        let json = serde_json::to_string(&one).unwrap();
        assert!(!json.contains("per_row") && !json.contains("cover"), "{json}");
        let old: SavedTab = serde_json::from_str(r#"{"path":"a.pdf","page":3,"page_offset":0.0,"zoom":1.0,"fit":"width"}"#).unwrap();
        assert_eq!(old.restore().per_row, 1);
        let grid = SavedTab { per_row: 8, r2l: Some(true), ..one };
        let back: SavedTab = serde_json::from_str(&serde_json::to_string(&grid).unwrap()).unwrap();
        assert_eq!((back.restore().per_row, back.restore().cover, back.restore().r2l), (8, None, Some(true)));
        assert_eq!(SavedTab { per_row: 3, ..back }.restore().per_row, 1);
    }
}
