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
    std::fs::create_dir_all(state_dir)?;
    let tmp = state_dir.join("session.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?)?;
    std::fs::rename(tmp, file(state_dir))
}

pub fn save_or_log(state_dir: &Path, s: &Session) {
    if let Err(e) = save(state_dir, s) {
        tracing::warn!("can't save the session in {}: {e}", state_dir.display());
    }
}
