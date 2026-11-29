//! The tools agents get, as `reader-mcp` tools: status, open, read, search, show, edit, undo,
//! save and page_image. A call comes on a worker; what touches the app's state runs on the UI
//! thread between frames (a request in [`super::poll`]), and heavy reading (text, search, a page
//! rendered) runs back on the worker over a snapshot of the document.

use super::Session;
use reader_mcp::{Backend, Call, Info, Reply, Tool};
use std::path::PathBuf;

/// The tools, for one transport's caller.
pub struct Live {
    pub origin: Origin,
}

pub enum Origin {
    /// OpenCode's client MCP for a project: the session comes with each call (`_meta`), and
    /// files open only inside the project.
    OpenCode { project: PathBuf },
    /// A local connection: one session, the client's own name.
    Local { connection: u64, client: String },
}

impl Backend for Live {
    fn info(&self) -> Info {
        todo!()
    }
    fn tools(&self) -> Vec<Tool> {
        todo!()
    }
    fn call(&self, call: &Call) -> Reply {
        todo!("{}", call.name)
    }
}

/// A call's part that runs on the UI thread.
pub(crate) struct Request {
    pub session: Session,
    pub action: Action,
    pub reply: std::sync::mpsc::SyncSender<Result<serde_json::Value, String>>,
}

pub(crate) enum Action {}

/// Run a request on the UI thread.
pub(crate) fn run(s: &mut crate::app::App, r: Request) {
    todo!("{:?}{}", r.session, s.tabs.len())
}
