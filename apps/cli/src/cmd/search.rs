//! Finding text: `search` (one file, hits with highlight rectangles) and `grep` (many files,
//! line-oriented, grep-style).

use crate::Global;
use crate::input::{Input, expand};
use crate::out::{Fail, line, note, par_map, par_stream, print_json, rect, schema};
use clap::Args;
use reader_core::{SearchOptions, TextPage};
use regex::Regex;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Args, Debug)]
pub struct SearchArgs {
    /// The PDF to search, or `-` for stdin.
    pub file: String,
    /// Text to find. Whitespace matches any run of whitespace, including line breaks. With
    /// --regex, a regular expression (Rust syntax) over the page text, lines joined by `\n`.
    pub query: String,
    /// Pages to search, 1-based (`1-5,9`, `3-`, `last`, `all`).
    #[arg(short, long, default_value = "all")]
    pub pages: String,
    /// Password for an encrypted document.
    #[arg(long, env = "READER_PDF_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,
    /// Treat the query as a regular expression.
    #[arg(long, short = 'e')]
    pub regex: bool,
    #[arg(long, short = 's')]
    pub case_sensitive: bool,
    #[arg(long, short = 'w')]
    pub whole_word: bool,
    /// Match letters regardless of accents ("cafe" finds "café").
    #[arg(long)]
    pub ignore_diacritics: bool,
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

#[derive(Serialize, JsonSchema)]
struct Hit {
    page: usize,
    text: String,
    before: String,
    after: String,
    /// Highlight rectangles in page space, one per line the hit spans.
    rects: Vec<[f32; 4]>,
}

/// `reader.search/1`
#[derive(Serialize, JsonSchema)]
pub struct SearchResult {
    schema: String,
    file: String,
    query: String,
    regex: bool,
    hit_count: usize,
    hits: Vec<Hit>,
}

/// The page text as one string (lines joined by `\n`, hyphenated words joined) with the caret
/// index of every byte.
pub fn page_string(tp: &TextPage) -> (String, Vec<usize>) {
    let mut s = String::with_capacity(tp.chars.len() + tp.lines.len());
    let mut map = Vec::with_capacity(s.capacity());
    let mut join = false;
    for l in &tp.lines {
        if join {
            if s.ends_with('-') {
                s.pop();
                map.pop();
            }
        } else if !s.is_empty() {
            s.push('\n');
            map.push(l.chars.start);
        }
        join = l.hyphenated;
        for i in l.chars.clone() {
            let c = tp.chars[i].c;
            let start = s.len();
            s.push(c);
            map.extend(std::iter::repeat_n(i, s.len() - start));
        }
    }
    map.push(tp.chars.len());
    (s, map)
}

pub fn build_regex(pattern: &str, literal: bool, case_sensitive: bool, whole_word: bool) -> Result<Regex, Fail> {
    let mut p = if literal {
        // Whitespace in a literal query matches any run of whitespace.
        pattern.split_whitespace().map(regex::escape).collect::<Vec<_>>().join(r"\s+")
    } else {
        pattern.to_string()
    };
    if whole_word {
        p = format!(r"\b(?:{p})\b");
    }
    regex::RegexBuilder::new(&p).case_insensitive(!case_sensitive).multi_line(true).build().map_err(|e| Fail::usage(format!("bad regular expression: {e}")).hint("regexes use Rust syntax (https://docs.rs/regex); pass --fixed-strings for plain text"))
}

pub fn run(a: &SearchArgs, g: &Global) -> Result<(), Fail> {
    if a.query.trim().is_empty() {
        return Err(Fail::usage("the query is empty"));
    }
    let input = Input::open(&a.file, a.password.as_deref())?;
    let doc = input.doc()?;
    let pages = crate::input::parse_pages(&a.pages, doc.page_count(), false)?;
    crate::cmd::ocr::prepare(doc, &pages, a.ocr, &a.ocr_opts)?;
    let opts = SearchOptions { case_sensitive: a.case_sensitive, whole_word: a.whole_word, ignore_diacritics: a.ignore_diacritics, regex: a.regex };
    let query = reader_core::Query::new(&a.query, opts).map_err(|e| Fail::from(e).hint("regexes use Rust syntax (https://docs.rs/regex)"))?;
    // The core's search: its text index when the document stays open (batch, mcp), page by
    // page otherwise.
    let mut req = reader_core::FindRequest::new(query);
    req.pages = Some(pages.clone());
    req.threads = g.threads;
    req.build_index = crate::input::cached();
    if a.max_hits > 0 {
        req.max_matches = a.max_hits;
    }
    let mut found = Vec::new();
    doc.find(&req, &reader_core::CancelToken::new(), |ev| {
        if let reader_core::FindEvent::Page(pm) = ev
            && !pm.matches.is_empty()
        {
            found.push(pm);
        }
        true
    })
    .map_err(Fail::from)?;
    let per_page = par_map(&found, g.threads, |pm| -> Result<Vec<Hit>, Fail> {
        let tp = doc.text_page(pm.page)?;
        let flat = |s: String| s.replace('\n', " ");
        Ok(doc
            .resolve_matches(pm.page, &pm.matches)?
            .into_iter()
            .map(|h| {
                let (start, end) = (h.start, h.end);
                let before = tp.text_range(start.saturating_sub(a.context)..start);
                let after = tp.text_range(end..(end + a.context).min(tp.chars.len()));
                Hit { page: pm.page + 1, text: flat(tp.text_range(start..end)), before: flat(before), after: flat(after), rects: h.rects.iter().map(rect).collect() }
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
    if g.json {
        return print_json(&SearchResult { schema: schema("search"), file: a.file.clone(), query: a.query.clone(), regex: a.regex, hit_count: hits.len(), hits });
    }
    for h in &hits {
        line(format!("page {}: {}[{}]{}", h.page, h.before, h.text, h.after))?;
    }
    if hits.is_empty() {
        note("no matches");
    }
    Ok(())
}

// ---- grep ----

#[derive(Args, Debug)]
pub struct GrepArgs {
    /// Regular expression (Rust syntax), or plain text with -F.
    pub pattern: String,
    /// PDF files, quoted globs or directories.
    #[arg(required = true, num_args = 1.., value_name = "FILE")]
    pub files: Vec<String>,
    /// The pattern is plain text, not a regular expression.
    #[arg(short = 'F', long)]
    pub fixed_strings: bool,
    #[arg(short = 'i', long)]
    pub ignore_case: bool,
    #[arg(short = 'w', long)]
    pub word: bool,
    /// Print only the number of matching lines per file.
    #[arg(short = 'c', long)]
    pub count: bool,
    /// Print only the names of files with a match.
    #[arg(short = 'l', long)]
    pub files_with_matches: bool,
    /// Stop reading a file after this many matching lines (0: no limit).
    #[arg(short = 'm', long, default_value_t = 0)]
    pub max_count: usize,
    /// Pages to search in every file.
    #[arg(short, long, default_value = "all")]
    pub pages: String,
    #[arg(long, env = "READER_PDF_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct Span {
    /// Character offsets in the line, end exclusive.
    start: usize,
    end: usize,
    text: String,
    rects: Vec<[f32; 4]>,
}

/// `reader.grep/1`, one per matching line (or per file with --count / --files-with-matches).
#[derive(Serialize, JsonSchema)]
pub struct GrepLine {
    schema: String,
    file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<usize>,
    /// 1-based line on the page, in reading order.
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    matches: Vec<Span>,
    /// Matching lines in the file (with --count).
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
}

fn grep_file(a: &GrepArgs, re: &Regex, name: &str, threads: usize) -> Result<Vec<GrepLine>, Fail> {
    let input = Input::open(name, a.password.as_deref())?;
    let doc = input.doc()?;
    let pages = crate::input::parse_pages(&a.pages, doc.page_count(), false)?;
    let per = par_map(&pages, threads, |&p| -> Result<Vec<GrepLine>, Fail> {
        let tp = doc.text_page(p)?;
        let mut out = Vec::new();
        for (li, l) in tp.lines.iter().enumerate() {
            let chars: Vec<char> = tp.chars[l.chars.clone()].iter().map(|c| c.c).collect();
            let text: String = chars.iter().collect();
            let mut spans = Vec::new();
            for m in re.find_iter(&text) {
                if m.is_empty() {
                    continue;
                }
                let (cs, ce) = (text[..m.start()].chars().count(), text[..m.end()].chars().count());
                let range = l.chars.start + cs..l.chars.start + ce;
                spans.push(Span { start: cs, end: ce, text: m.as_str().to_string(), rects: tp.range_rects(range).iter().map(rect).collect() });
            }
            if !spans.is_empty() {
                out.push(GrepLine { schema: schema("grep"), file: name.to_string(), page: Some(p + 1), line: Some(li + 1), text: Some(text), matches: spans, count: None });
            }
        }
        Ok(out)
    });
    let mut all = Vec::new();
    for v in per {
        all.extend(v?);
        if a.max_count > 0 && all.len() >= a.max_count {
            all.truncate(a.max_count);
            break;
        }
    }
    Ok(all)
}

pub fn grep(a: &GrepArgs, g: &Global) -> Result<(), Fail> {
    let re = build_regex(&a.pattern, a.fixed_strings, !a.ignore_case, a.word)?;
    let files = expand(&a.files)?;
    let many = files.len() > 1;
    // Many small files: one file per worker. A few files: one at a time, pages in parallel.
    let cores = if g.threads > 0 { g.threads } else { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) };
    let (outer, inner) = if files.len() >= cores { (cores, 1) } else { (1, cores) };
    let mut any = false;
    let mut fails = crate::out::Failures::default();
    let mut err = None;
    par_stream(&files, outer, |f| grep_file(a, &re, f, inner), |i, r| {
        let name = &files[i];
        let res = (|| -> Result<(), Fail> {
            let lines = r?;
            any |= !lines.is_empty();
            if a.files_with_matches {
                if !lines.is_empty() {
                    if g.json {
                        print_json(&GrepLine { schema: schema("grep"), file: name.clone(), page: None, line: None, text: None, matches: vec![], count: Some(lines.len()) })?;
                    } else {
                        line(name)?;
                    }
                }
                return Ok(());
            }
            if a.count {
                return if g.json {
                    print_json(&GrepLine { schema: schema("grep"), file: name.clone(), page: None, line: None, text: None, matches: vec![], count: Some(lines.len()) })
                } else if many {
                    line(format!("{name}:{}", lines.len()))
                } else {
                    line(lines.len().to_string())
                };
            }
            for l in lines {
                if g.json {
                    print_json(&l)?;
                } else {
                    line(format!("{}:{}:{}:{}", l.file, l.page.unwrap_or(0), l.line.unwrap_or(0), l.text.unwrap_or_default()))?;
                }
            }
            Ok(())
        })();
        match res {
            Ok(()) => true,
            Err(e) if e.code == "broken_pipe" => {
                err = Some(e);
                false
            }
            Err(e) => {
                fails.add(e.file(name), g.json);
                true
            }
        }
    });
    if let Some(e) = err {
        return Err(e);
    }
    fails.finish()?;
    if !any {
        // grep's convention: 1 when nothing matched.
        return Err(Fail { reported: true, ..Fail::new("no_match", 1, "") });
    }
    Ok(())
}
