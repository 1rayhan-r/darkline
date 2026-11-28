//! Pass 2, over the whole document in order: body size, vocabulary, running heads and feet,
//! headings (the outline's heuristic, or the tags), then each page's lines classified into
//! headings, paragraphs, lists, code, captions and footnotes, and paragraphs joined across
//! blocks and pages.

use crate::model::{Block, Inline, Link, Span};
use crate::page::{Item, Line, PageDraft, is_cjk};
use crate::Options;
use reader_core::outline::{HeadingLines, furniture_key, text_headings};
use std::collections::{HashMap, HashSet};

/// Where the headings came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadingSource {
    Tagged,
    Text,
    None,
}

/// What pass 2 found, for the report.
#[derive(Default)]
pub(crate) struct Counts {
    pub furniture: usize,
}

pub(crate) struct Built {
    pub blocks: Vec<Block>,
    pub heading_source: Option<HeadingSource>,
    pub counts: Counts,
}

/// Lower-case letters and digits only, for comparing titles with lines.
fn fold(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// A page number on its own: "12", "- 12 -", "Page 3 of 9", "iv".
fn page_number(t: &str) -> bool {
    let t = t.trim().trim_matches(|c: char| c == '-' || c == '–' || c == '—' || c.is_whitespace()).to_lowercase();
    let t = t.strip_prefix("page").map(|s| s.trim()).unwrap_or(&t);
    let num = |s: &str| !s.is_empty() && (s.chars().all(|c| c.is_ascii_digit()) && s.len() <= 4 || s.len() <= 6 && s.chars().all(|c| "ivxlcdm".contains(c)));
    if num(t) {
        return true;
    }
    for sep in [" of ", "/"] {
        if let Some((a, b)) = t.split_once(sep) {
            return num(a.trim()) && num(b.trim());
        }
    }
    false
}

/// Ends a sentence (so the next block starts a new paragraph).
fn terminated(text: &str) -> bool {
    let t = text.trim_end().trim_end_matches(['"', '”', '’', '\'', ')', ']', '*']);
    t.ends_with(['.', '!', '?', ':', '。', '！', '？', '…', ';'])
}

fn starts_lower(text: &str) -> bool {
    text.trim_start().chars().next().is_some_and(|c| c.is_lowercase())
}

/// Ends in a hyphen after a letter: maybe a word broken over the line.
fn hyphen_end(text: &str) -> bool {
    let mut it = text.trim_end().chars().rev();
    matches!(it.next(), Some('-' | '\u{2010}' | '\u{00AD}')) && it.next().is_some_and(|c| c.is_alphabetic())
}

/// The last `n` characters (about) of inline text, for looking at how it ends.
pub(crate) fn tail(inline: &[Span], n: usize) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let mut have = 0;
    for s in inline.iter().rev() {
        parts.push(&s.text);
        have += s.text.len();
        if have >= n * 4 {
            break;
        }
    }
    let joined: String = parts.into_iter().rev().collect();
    let skip = joined.chars().count().saturating_sub(n);
    joined.chars().skip(skip).collect()
}

/// Merge adjacent spans set alike.
fn tidy(inline: Inline) -> Inline {
    let mut out: Inline = Vec::with_capacity(inline.len());
    for s in inline {
        if s.text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(l) if l.same_style(&s) => l.text.push_str(&s.text),
            _ => out.push(s),
        }
    }
    out
}

/// Append \`next\` to \`acc\` as the following line: a space, nothing between CJK characters, or
/// a broken word joined (keeping its hyphen when the document writes the word with one).
pub(crate) fn join(acc: &mut Inline, next: Inline, vocab: &HashSet<String>) {
    let next_text: String = next.iter().map(|s| s.text.as_str()).collect();
    // Only the end of what's there matters (a paragraph can be long: no copy of all of it).
    let acc_text = tail(acc, 80);
    if acc_text.is_empty() {
        acc.extend(next);
        return;
    }
    if hyphen_end(&acc_text) && starts_lower(&next_text) {
        let trimmed = acc_text.trim_end();
        let hy = trimmed.chars().last().unwrap();
        let left: String = trimmed[..trimmed.len() - hy.len_utf8()].chars().rev().take_while(|c| c.is_alphabetic()).collect::<Vec<_>>().into_iter().rev().collect();
        // The rest of the word after the break: up to a space, so "English-" "to-German" reads as
        // the compound it is.
        let token: String = next_text.split_whitespace().next().unwrap_or("").trim_end_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        let right: String = token.chars().take_while(|c| c.is_alphabetic()).collect();
        let l = left.to_lowercase();
        // A second half that makes compounds ("sequence-aligned", "head-wise"), after a word.
        const TAILS: [&str; 24] = ["aligned", "based", "wise", "like", "level", "free", "specific", "dependent", "independent", "oriented", "driven", "aware", "scale", "grained", "sized", "shaped", "related", "defined", "agnostic", "efficient", "intensive", "friendly", "only", "style"];
        let compound = token.contains('-') && right.len() < token.len() || l.chars().count() >= 3 && vocab.contains(&l) && TAILS.contains(&right.as_str());
        let keep = hy != '\u{00AD}' && !vocab.contains(&format!("{l}{right}")) && (vocab.contains(&format!("{l}-{right}")) || vocab.contains(&format!("{l}-{token}")) || compound);
        // Drop trailing whitespace and, unless kept, the hyphen.
        while let Some(last) = acc.last_mut() {
            let t = last.text.trim_end().to_string();
            if t.is_empty() {
                acc.pop();
                continue;
            }
            last.text = t;
            if !keep {
                last.text.pop();
            }
            break;
        }
        let mut next = next;
        if let Some(f) = next.first_mut() {
            f.text = f.text.trim_start().to_string();
        }
        acc.extend(next);
        return;
    }
    let a = acc_text.trim_end().chars().last();
    let b = next_text.trim_start().chars().next();
    if !(a.is_some_and(is_cjk) && b.is_some_and(is_cjk)) {
        let style = acc.last().cloned().unwrap_or_default();
        acc.push(Span { text: " ".into(), note: None, sup: false, ..style });
    }
    acc.extend(next);
}

/// A list marker at the start of \`text\`: (numbered, its number, characters it takes with the
/// space after it). Letters and roman numerals stay in the text of a bullet item.
fn marker(text: &str) -> Option<(bool, Option<u32>, usize)> {
    let t = text;
    let first = t.chars().next()?;
    const BULLETS: &str = "•◦▪‣●○■□–-*·►▸▪✓\u{F0B7}\u{F0A7}\u{F076}\u{F0D8}\u{F0FC}\u{F0A8}\u{2043}";
    if BULLETS.contains(first) {
        let rest = &t[first.len_utf8()..];
        if rest.starts_with(' ') && rest.trim_start().chars().next().is_some_and(|c| !c.is_ascii_digit() || first != '-') {
            return Some((false, None, 1 + rest.len() - rest.trim_start().len()));
        }
        return None;
    }
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if (1..=3).contains(&digits.len()) {
        let rest = &t[digits.len()..];
        if (rest.starts_with(". ") || rest.starts_with(") ")) && rest.len() > 2 && !rest[2..].starts_with(|c: char| c.is_ascii_digit()) {
            return Some((true, digits.parse().ok(), digits.len() + 2));
        }
    }
    None
}

/// \`n\` characters off the front of \`inline\`, and the spaces after them.
fn strip_front(inline: &mut Inline, n: usize) {
    let mut left = n;
    while left > 0 && !inline.is_empty() {
        let k = inline[0].text.chars().count();
        if k <= left {
            inline.remove(0);
            left -= k;
        } else {
            let cut: usize = inline[0].text.char_indices().nth(left).map(|(i, _)| i).unwrap_or(inline[0].text.len());
            inline[0].text.drain(..cut);
            left = 0;
        }
    }
    if let Some(f) = inline.first_mut() {
        f.text = f.text.trim_start().to_string();
    }
}

/// GitHub's heading anchors: lower case, punctuation dropped, spaces as \`-\`, \`-1\`... for
/// repeats.
fn slugs(titles: &[String]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    titles
        .iter()
        .map(|t| {
            let base: String = t.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_').map(|c| if c == ' ' { '-' } else { c }).collect();
            let n = seen.entry(base.clone()).or_insert(0);
            let s = if *n == 0 { base.clone() } else { format!("{base}-{n}") };
            *n += 1;
            s
        })
        .collect()
}

/// A heading as matched to lines: level 0 is the title.
struct H {
    level: u8,
    page: usize,
    top: Option<f32>,
    bottom: Option<f32>,
    title: String,
    folded: String,
}

/// Internal before \`Block\`: list items keep their position for nesting.
enum Pre {
    Block(Block),
    List(Vec<ListItem>),
}

/// A list item before nesting: its marker's x, its size, numbered, its number, its text.
type ListItem = (f32, f32, bool, Option<u32>, Inline);

/// The footnote mark a line starts with, and how many characters it takes.
fn note_mark(line: &Line) -> Option<(String, usize)> {
    let first = line.spans.first()?;
    if first.sup && !first.text.trim().is_empty() && first.text.trim().chars().count() <= 3 {
        return Some((first.text.trim().to_string(), first.text.chars().count()));
    }
    let t = &line.text;
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if (1..=3).contains(&digits.len()) && t[digits.len()..].starts_with(' ') {
        return Some((digits.clone(), digits.len()));
    }
    let syms: String = t.chars().take_while(|c| "*∗†‡§¶".contains(*c)).collect();
    if !syms.is_empty() && syms.chars().count() <= 3 {
        return Some((syms.clone(), syms.chars().count()));
    }
    None
}

fn caption(text: &str) -> bool {
    let t = text.trim_start();
    let lead = ["Figure", "Fig.", "Table", "Listing", "Algorithm", "Chart", "Exhibit", "FIGURE", "TABLE"];
    lead.iter().any(|w| {
        t.strip_prefix(w).is_some_and(|rest| {
            let rest = rest.trim_start();
            let num: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
            num.chars().any(|c| c.is_ascii_digit()) && rest[num.len()..].trim_start().starts_with([':', '.', '–', '-', '—', ' ']) || rest[num.len()..].is_empty() && !num.is_empty()
        })
    })
}

pub(crate) fn build(mut drafts: Vec<PageDraft>, tagged: bool, opts: &Options) -> Built {
    let mut counts = Counts::default();
    // Body size and vocabulary.
    let mut by_size: HashMap<i32, usize> = HashMap::new();
    let mut vocab: HashSet<String> = HashSet::new();
    let mut furniture: HashMap<String, HashSet<usize>> = HashMap::new();
    for d in &drafts {
        for it in &d.items {
            let Item::Lines(lines) = it else { continue };
            for l in lines {
                *by_size.entry((l.size * 2.0).round() as i32).or_default() += l.text.chars().count();
                let words: Vec<&str> = l.text.split_whitespace().collect();
                for (k, w) in words.iter().enumerate() {
                    let t = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-').to_lowercase();
                    if t.is_empty() || (k + 1 == words.len() && t.ends_with('-')) {
                        continue;
                    }
                    if t.contains('-') {
                        for p in t.split('-') {
                            if !p.is_empty() {
                                vocab.insert(p.to_string());
                            }
                        }
                    }
                    vocab.insert(t);
                }
                if l.bbox.y0 < 0.1 * d.size.h || l.bbox.y1 > 0.9 * d.size.h {
                    furniture.entry(furniture_key(&l.text)).or_default().insert(d.page);
                }
            }
        }
    }
    let body = by_size.iter().max_by_key(|(s, n)| (**n, -**s)).map(|(s, _)| *s as f32 / 2.0).unwrap_or(10.0);
    let is_furniture = |l: &Line, h: f32| (l.bbox.y0 < 0.1 * h || l.bbox.y1 > 0.9 * h) && (furniture.get(&furniture_key(&l.text)).is_some_and(|s| s.len() >= 3) || page_number(&l.text));

    // Headings.
    let mut hs: Vec<H> = Vec::new();
    let mut source = None;
    if tagged {
        source = Some(HeadingSource::Tagged);
        for d in &drafts {
            for (level, top, title) in &d.tagged {
                hs.push(H { level: (*level).clamp(1, 6), page: d.page, top: *top, bottom: None, folded: fold(title), title: title.clone() });
            }
        }
    } else {
        let lines: Vec<HeadingLines> = drafts.iter_mut().filter_map(|d| d.heading_lines.take()).collect();
        if !lines.is_empty() {
            let (flat, title) = text_headings(&lines);
            source = Some(if flat.is_empty() { HeadingSource::None } else { HeadingSource::Text });
            let shift = title.is_some() as u8;
            if let Some(t) = title {
                hs.push(H { level: 0, page: t.page, top: Some(t.top), bottom: Some(t.bottom), folded: fold(&t.title), title: t.title });
            }
            for h in flat {
                hs.push(H { level: (h.level + shift).min(6), page: h.page, top: Some(h.top), bottom: Some(h.bottom), folded: fold(&h.title), title: h.title });
            }
        }
    }
    // No title from the headings (numbered headings start after a title page): the first
    // page's largest line, set well above the body in its top half.
    if source == Some(HeadingSource::Text) && !hs.iter().any(|h| h.level == 0)
        && let Some(d) = drafts.first().filter(|d| d.page == 0)
    {
        let lines: Vec<&Line> = d.items.iter().filter_map(|it| if let Item::Lines(l) = it { Some(l) } else { None }).flatten().collect();
        if let Some(top) = lines.iter().filter(|l| l.bbox.y1 < 0.5 * d.size.h && l.text.split_whitespace().count() <= 20 && l.text.chars().any(char::is_alphabetic)).min_by(|a, b| b.size.total_cmp(&a.size).then(a.bbox.y0.total_cmp(&b.bbox.y0)))
            && top.size >= 1.3 * body
            && !hs.iter().any(|h| h.page == 0 && h.folded.contains(&fold(&top.text)))
        {
            // With the lines of the same size just under it.
            let mut bottom = top.bbox.y1;
            let mut title = top.text.clone();
            for l in lines.iter().filter(|l| l.bbox.y0 > top.bbox.y0 && (l.size - top.size).abs() < 0.5) {
                if l.bbox.y0 - bottom < 0.8 * top.size {
                    bottom = l.bbox.y1;
                    title = format!("{title} {}", l.text);
                }
            }
            for h in &mut hs {
                h.level = (h.level + 1).min(6);
            }
            hs.insert(0, H { level: 0, page: 0, top: Some(top.bbox.y0), bottom: Some(bottom), folded: fold(&title), title });
        }
    }
    let anchors = slugs(&hs.iter().map(|h| h.title.clone()).collect::<Vec<_>>());
    let mut by_page: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, h) in hs.iter().enumerate() {
        by_page.entry(h.page).or_default().push(i);
    }
    let heading_of = |page: usize, l: &Line| -> Option<usize> {
        let f = fold(&l.text);
        if f.chars().count() < 2 {
            return None;
        }
        by_page.get(&page)?.iter().copied().find(|&i| {
            let h = &hs[i];
            let near = match (h.top, h.bottom) {
                (Some(t), Some(b)) => l.bbox.y1.min(b + 2.0) - l.bbox.y0.max(t - 2.0) > 0.0,
                (Some(t), None) => l.bbox.y1 >= t - 2.0 && l.bbox.y0 <= t + 3.0 * l.size,
                _ => l.size >= body * 0.95,
            };
            near && h.folded.contains(&f)
        })
    };
    // Where an internal link goes: a heading at (or just below) its destination.
    let resolve = |link: &Option<Link>| -> Option<Link> {
        match link {
            Some(Link::Page(p, top)) => {
                let on = by_page.get(p)?;
                let i = match top {
                    Some(t) => on.iter().copied().filter(|&i| hs[i].top.is_none_or(|ht| ht >= t - 40.0 && ht <= t + 80.0)).min_by(|&a, &b| hs[a].top.unwrap_or(0.0).total_cmp(&hs[b].top.unwrap_or(0.0)))?,
                    None => on[0],
                };
                Some(Link::Uri(format!("#{}", anchors[i])))
            }
            other => other.clone(),
        }
    };

    let mut out: Vec<Pre> = Vec::new();
    let mut notes = 0u32;
    for d in drafts {
        let h = d.size.h;
        // Each page's start (the writers mark it, or break the page, as asked).
        out.push(Pre::Block(Block::Page { page: d.page, empty: d.chars == 0 }));
        // Runs of lines between headings, each item's lines in order.
        enum Run {
            Lines(Vec<Line>),
            Heading(usize),
            Table(Block),
            Figure(Block),
        }
        let mut runs: Vec<Run> = Vec::new();
        for it in d.items {
            match it {
                Item::Table { rows, header_rows, method } => runs.push(Run::Table(Block::Table { rows, header_rows, method })),
                Item::Figure { path, .. } => runs.push(Run::Figure(Block::Figure { path, alt: String::new() })),
                Item::Lines(lines) => {
                    let mut cur: Vec<Line> = Vec::new();
                    for mut l in lines {
                        if !opts.keep_furniture && is_furniture(&l, h) {
                            counts.furniture += 1;
                            continue;
                        }
                        for s in &mut l.spans {
                            if s.link.is_some() {
                                s.link = resolve(&s.link);
                            }
                        }
                        match heading_of(d.page, &l) {
                            Some(i) => {
                                if !cur.is_empty() {
                                    runs.push(Run::Lines(std::mem::take(&mut cur)));
                                }
                                if !matches!(runs.last(), Some(Run::Heading(j)) if *j == i) {
                                    runs.push(Run::Heading(i));
                                }
                            }
                            None => cur.push(l),
                        }
                    }
                    if !cur.is_empty() {
                        runs.push(Run::Lines(cur));
                    }
                }
            }
        }
        // Footnotes first: the marks the page's text refers to.
        let mut marks: HashMap<String, u32> = HashMap::new();
        let mut is_note = vec![false; runs.len()];
        for (ri, r) in runs.iter().enumerate() {
            let Run::Lines(ls) = r else { continue };
            let small = ls.iter().all(|l| l.size <= body * 0.92);
            if ls[0].bbox.y0 > 0.6 * h && small && note_mark(&ls[0]).is_some() {
                is_note[ri] = true;
                let x0 = ls[0].bbox.x0;
                for l in ls {
                    if (l.bbox.x0 - x0).abs() < 2.0 * l.size
                        && let Some((m, _)) = note_mark(l)
                    {
                        notes += 1;
                        marks.entry(m).or_insert(notes);
                    }
                }
            }
        }
        let mut referenced: HashSet<u32> = HashSet::new();
        for (ri, r) in runs.into_iter().enumerate() {
            match r {
                Run::Table(b) | Run::Figure(b) => out.push(Pre::Block(b)),
                Run::Heading(i) => {
                    let hd = &hs[i];
                    let text = vec![Span::plain(hd.title.clone())];
                    out.push(Pre::Block(if hd.level == 0 { Block::Title(text) } else { Block::Heading { level: hd.level, text } }));
                }
                Run::Lines(mut ls) if is_note[ri] => {
                    let x0 = ls[0].bbox.x0;
                    let mut cur: Option<(String, Inline)> = None;
                    let flush = |cur: &mut Option<(String, Inline)>, out: &mut Vec<Pre>, referenced: &HashSet<u32>| {
                        if let Some((m, t)) = cur.take() {
                            let n = marks.get(&m).copied().unwrap_or(0);
                            out.push(Pre::Block(Block::Footnote { n, mark: m, text: tidy(t), referenced: referenced.contains(&n) }));
                        }
                    };
                    for l in ls.iter_mut() {
                        let start = if (l.bbox.x0 - x0).abs() < 2.0 * l.size { note_mark(l) } else { None };
                        let mut spans = std::mem::take(&mut l.spans);
                        match start {
                            Some((m, k)) => {
                                flush(&mut cur, &mut out, &referenced);
                                strip_front(&mut spans, k);
                                for s in &mut spans {
                                    s.sup = false;
                                }
                                cur = Some((m, spans));
                            }
                            None => match &mut cur {
                                Some((_, t)) => join(t, spans, &vocab),
                                None => cur = Some((String::new(), spans)),
                            },
                        }
                    }
                    flush(&mut cur, &mut out, &referenced);
                }
                Run::Lines(mut ls) => {
                    // References to the page's footnotes.
                    for l in &mut ls {
                        for s in &mut l.spans {
                            if s.sup
                                && let Some(&n) = marks.get(s.text.trim())
                            {
                                s.note = Some(n);
                                referenced.insert(n);
                            }
                        }
                    }
                    classify(ls, body, &vocab, &mut out);
                }
            }
        }
    }

    // Paragraphs continued across blocks and pages; lists continued; figures' alt text.
    let mut blocks: Vec<Block> = Vec::new();
    let mut open: Option<usize> = None;
    let mut list: Option<Vec<ListItem>> = None;
    let finish_list = |list: &mut Option<Vec<ListItem>>, blocks: &mut Vec<Block>| {
        if let Some(items) = list.take() {
            let size = median(items.iter().map(|i| i.1).collect()).max(1.0);
            let xs: Vec<f32> = {
                let mut v: Vec<f32> = items.iter().map(|i| i.0).collect();
                v.sort_by(f32::total_cmp);
                let mut c: Vec<f32> = Vec::new();
                for x in v {
                    if c.last().is_none_or(|l| x - l > 0.8 * size) {
                        c.push(x);
                    }
                }
                c
            };
            let ordered = items.first().is_some_and(|i| i.2);
            let items = items.into_iter().map(|(x, _, _, n, t)| ((xs.iter().rposition(|c| x >= c - 0.8 * size).unwrap_or(0)).min(3) as u8, n, tidy(t))).collect();
            blocks.push(Block::List { ordered, items });
        }
    };
    for p in out {
        match p {
            Pre::List(items) => {
                open = None;
                match &mut list {
                    Some(l) => l.extend(items),
                    None => list = Some(items),
                }
            }
            Pre::Block(Block::Para(text)) => {
                finish_list(&mut list, &mut blocks);
                let t = crate::model::plain(&text);
                if let Some(i) = open
                    && let Block::Para(prev) = &mut blocks[i]
                {
                    let pt = tail(prev, 80);
                    if !terminated(&pt) && (starts_lower(&t) || hyphen_end(&pt)) {
                        join(prev, text, &vocab);
                        if terminated(&tail(prev, 80)) {
                            open = None;
                        }
                        continue;
                    }
                }
                let done = terminated(&t);
                blocks.push(Block::Para(tidy(text)));
                open = (!done).then_some(blocks.len() - 1);
            }
            // Floats and page marks between the halves of a paragraph keep it open.
            Pre::Block(b @ (Block::Page { .. } | Block::Footnote { .. } | Block::Figure { .. } | Block::Caption(_) | Block::Table { .. })) => {
                if !matches!(b, Block::Page { .. }) {
                    finish_list(&mut list, &mut blocks);
                }
                blocks.push(b);
            }
            Pre::Block(b) => {
                finish_list(&mut list, &mut blocks);
                open = None;
                blocks.push(b);
            }
        }
    }
    finish_list(&mut list, &mut blocks);
    for b in &mut blocks {
        if let Block::Para(t) = b {
            *t = tidy(std::mem::take(t));
        }
    }
    for i in 0..blocks.len() {
        if let Block::Figure { alt, .. } = &blocks[i] {
            if !alt.is_empty() {
                continue;
            }
            let cap = [i + 1, i.wrapping_sub(1)].into_iter().filter_map(|j| blocks.get(j)).find_map(|b| match b {
                Block::Caption(t) => Some(crate::model::plain(t)),
                _ => None,
            });
            let text = cap.map(|c| {
                let c = c.trim().to_string();
                if c.chars().count() > 80 { format!("{}…", c.chars().take(79).collect::<String>().trim_end()) } else { c }
            });
            if let Block::Figure { alt, .. } = &mut blocks[i] {
                *alt = text.unwrap_or_else(|| "Figure".into());
            }
        }
    }
    Built { blocks, heading_source: source, counts }
}

/// A run of lines (no headings in it) as code, a caption, lists and paragraphs.
fn classify(ls: Vec<Line>, body: f32, vocab: &HashSet<String>, out: &mut Vec<Pre>) {
    let chars: usize = ls.iter().map(|l| l.text.chars().count()).sum();
    let mono: usize = ls.iter().filter(|l| l.mono).map(|l| l.text.chars().count()).sum();
    if chars > 0 && mono * 5 >= chars * 4 && ls.len() == 1 && !ls[0].text.trim().contains(' ') && chars <= 80 {
        // One word set in a fixed-pitch font (an address, a name): inline code, not a block.
        let spans = ls[0].spans.iter().map(|s| Span { code: true, ..s.clone() }).collect();
        out.push(Pre::Block(Block::Para(spans)));
        return;
    }
    if chars > 0 && mono * 5 >= chars * 4 {
        let x0 = ls.iter().map(|l| l.bbox.x0).fold(f32::MAX, f32::min);
        let adv = median(ls.iter().filter(|l| l.advance > 0.0).map(|l| l.advance).collect());
        let adv = if adv > 0.0 { adv } else { 0.6 * body };
        let lines = ls.iter().map(|l| format!("{}{}", " ".repeat(((l.bbox.x0 - x0) / adv).round().max(0.0) as usize), l.text)).collect();
        out.push(Pre::Block(Block::Code(lines)));
        return;
    }
    if caption(&ls[0].text) {
        let mut t: Inline = Vec::new();
        for l in ls {
            join(&mut t, l.spans, vocab);
        }
        out.push(Pre::Block(Block::Caption(tidy(t))));
        return;
    }
    let x0 = ls.iter().map(|l| l.bbox.x0).fold(f32::MAX, f32::min);
    let x1 = ls.iter().map(|l| l.bbox.x1).fold(f32::MIN, f32::max);
    let width = (x1 - x0).max(1.0);
    let mut para: Option<Inline> = None;
    let mut items: Vec<ListItem> = Vec::new();
    let flush_para = |para: &mut Option<Inline>, out: &mut Vec<Pre>| {
        if let Some(p) = para.take()
            && !p.is_empty()
        {
            out.push(Pre::Block(Block::Para(p)));
        }
    };
    let flush_list = |items: &mut Vec<ListItem>, out: &mut Vec<Pre>| {
        if !items.is_empty() {
            out.push(Pre::List(std::mem::take(items)));
        }
    };
    for i in 0..ls.len() {
        let l = &ls[i];
        let prev = i.checked_sub(1).map(|j| &ls[j]);
        let size = l.size.max(1.0);
        let m = marker(&l.text).filter(|(numbered, n, _)| {
            // A number starting a line inside a paragraph is wrapped text, unless it follows
            // the item before it or the line before ended a sentence.
            !*numbered || items.last().is_some_and(|it| it.3.is_some_and(|k| Some(k + 1) == *n)) || prev.is_none_or(|p| terminated(&p.text)) && *n == Some(1) || prev.is_none()
        });
        if let Some((numbered, n, k)) = m
            && (l.bbox.x0 <= x0 + 3.0 * size || !items.is_empty())
        {
            flush_para(&mut para, out);
            let mut spans = l.spans.clone();
            strip_front(&mut spans, k);
            items.push((l.bbox.x0, size, numbered, n, spans));
            continue;
        }
        if let Some(last) = items.last_mut() {
            // A wrapped item: indented past its marker.
            if l.bbox.x0 > last.0 + 0.3 * size {
                join(&mut last.4, l.spans.clone(), vocab);
                continue;
            }
            flush_list(&mut items, out);
        }
        let new_para = match prev {
            None => true,
            Some(p) => {
                // A line ending short of the block's edge ends a paragraph: after a sentence, a
                // CJK line (they run to the margin otherwise), or one shorter than most.
                let last = p.text.trim_end().chars().last().unwrap_or(' ');
                let short = p.bbox.x1 < x1 - (1.5 * size).max(0.1 * width) && (terminated(&p.text) || is_cjk(last) || p.bbox.width() < 0.6 * width) && !hyphen_end(&p.text) && !p.text.trim_end().ends_with(',');
                let next_flush = ls.get(i + 1).is_none_or(|n| n.bbox.x0 < x0 + 0.4 * size);
                let indent = l.bbox.x0 > x0 + 0.8 * size && p.bbox.x0 < x0 + 0.4 * size && next_flush && terminated(&p.text);
                let restyle = (l.size - p.size).abs() > 0.15 * p.size.max(l.size) || l.bold != p.bold && (l.bold || p.bold) && terminated(&p.text);
                short || indent || restyle || para.is_none()
            }
        };
        if new_para {
            flush_para(&mut para, out);
            para = Some(l.spans.clone());
        } else if let Some(p) = &mut para {
            join(p, l.spans.clone(), vocab);
        }
    }
    flush_para(&mut para, out);
    flush_list(&mut items, out);
}
