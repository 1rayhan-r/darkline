use crate::Common;
use crate::out::{Fail, par_map, print_json, rect, schema};
use clap::Args;
use reader_core::SearchOptions;
use serde::Serialize;

#[derive(Args)]
pub struct SearchArgs {
    #[command(flatten)]
    pub common: Common,
    /// Text to find. Whitespace matches any run of whitespace, including line breaks.
    pub query: String,
    #[arg(long)]
    pub case_sensitive: bool,
    #[arg(long)]
    pub whole_word: bool,
    /// Characters of context around each hit.
    #[arg(long, default_value_t = 40)]
    pub context: usize,
    /// Stop after this many hits (0: no limit).
    #[arg(long, default_value_t = 0)]
    pub max_hits: usize,
    /// Recognise text in scanned pages and images first: `off`, `auto` or `force`.
    #[arg(long, value_enum, default_value_t = crate::cmd::ocr::OcrMode::Off)]
    pub ocr: crate::cmd::ocr::OcrMode,
    #[command(flatten)]
    pub ocr_opts: crate::cmd::ocr::OcrOpts,
}

#[derive(Serialize)]
struct Hit {
    page: usize,
    text: String,
    before: String,
    after: String,
    rects: Vec<[f32; 4]>,
}

#[derive(Serialize)]
struct Result_ {
    schema: String,
    query: String,
    hit_count: usize,
    hits: Vec<Hit>,
}

pub fn run(a: &SearchArgs) -> Result<(), Fail> {
    if a.query.trim().is_empty() {
        return Err(Fail::usage("the query is empty"));
    }
    let doc = a.common.open()?;
    let pages = a.common.pages(&doc)?;
    crate::cmd::ocr::prepare(&doc, &pages, a.ocr, &a.ocr_opts)?;
    let opts = SearchOptions { case_sensitive: a.case_sensitive, whole_word: a.whole_word, ..Default::default() };
    let per_page = par_map(&pages, a.common.threads, |&p| -> Result<Vec<Hit>, Fail> {
        let tp = doc.text_page(p)?;
        let flat = |s: String| s.replace('\n', " ");
        Ok(tp
            .find(&a.query, opts)
            .into_iter()
            .map(|h| {
                let before = tp.text_range(h.start.saturating_sub(a.context)..h.start);
                let after = tp.text_range(h.end..(h.end + a.context).min(tp.chars.len()));
                Hit { page: p + 1, text: flat(tp.text_range(h.start..h.end)), before: flat(before), after: flat(after), rects: h.rects.iter().map(rect).collect() }
            })
            .collect())
    });
    let mut hits = Vec::new();
    for h in per_page {
        hits.extend(h?);
    }
    if a.max_hits > 0 {
        hits.truncate(a.max_hits);
    }
    if a.common.json {
        return print_json(&Result_ { schema: schema("search"), query: a.query.clone(), hit_count: hits.len(), hits });
    }
    for h in &hits {
        println!("page {}: {}[{}]{}", h.page, h.before, h.text, h.after);
    }
    if hits.is_empty() {
        eprintln!("no matches");
    }
    Ok(())
}
