//! The command-line interface. Conventions (output, exit codes, schemas) are in docs/cli.md.

mod cmd;
mod out;

use clap::{Args, Parser, Subcommand};
use out::Fail;
use reader_core::Document;
use std::io::Read;
use std::process::ExitCode;

/// Read, render, search and extract from PDFs. Every command takes `--json` for stable,
/// versioned output; errors exit non-zero with a machine-readable code.
#[derive(Parser)]
#[command(version, about, long_about = None, propagate_version = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// Flags every command shares.
#[derive(Args, Clone)]
pub struct Common {
    /// The PDF to read, or `-` for stdin.
    pub file: String,
    /// Pages to work on, 1-based: `1-5,9`, `3-`, `-2`, `last`, `all` (default).
    #[arg(short, long, default_value = "all")]
    pub pages: String,
    /// Emit one JSON document (or JSON Lines where the command streams per page).
    #[arg(long)]
    pub json: bool,
    /// Password for an encrypted document.
    #[arg(long, env = "READER_PDF_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,
    /// Worker threads for per-page work (0: one per core).
    #[arg(long, default_value_t = 0)]
    pub threads: usize,
}

#[derive(Subcommand)]
enum Command {
    /// Page count, page sizes, metadata, outline, and whether each page has text or is image-only.
    Info(cmd::info::InfoArgs),
    /// Extract text per page, plain or with line and word boxes.
    Text(cmd::text::TextArgs),
    /// Render pages or a region to PNG at a scale, DPI or width.
    Render(cmd::render::RenderArgs),
    /// Find text; hits come with their page and highlight rectangles.
    Search(cmd::search::SearchArgs),
    /// Recognise text in scanned pages and images: words with quads and confidence.
    Ocr(cmd::ocr::OcrArgs),
}

impl Common {
    pub fn open(&self) -> Result<Document, Fail> {
        let pw = self.password.as_deref();
        let doc = if self.file == "-" {
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).map_err(|e| Fail::io(format!("reading stdin: {e}")))?;
            Document::from_bytes(bytes, pw)
        } else {
            Document::open_with_password(&self.file, pw)
        };
        doc.map_err(Fail::from)
    }

    pub fn pages(&self, doc: &Document) -> Result<Vec<usize>, Fail> {
        reader_core::parse_page_range(&self.pages, doc.page_count()).map_err(Fail::from)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let (json, result) = match &cli.command {
        Command::Info(a) => (a.common.json, cmd::info::run(a)),
        Command::Text(a) => (a.common.json, cmd::text::run(a)),
        Command::Render(a) => (a.common.json, cmd::render::run(a)),
        Command::Search(a) => (a.common.json, cmd::search::run(a)),
        Command::Ocr(a) => (a.common.json, cmd::ocr::run(a)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(f) => f.report(json),
    }
}
