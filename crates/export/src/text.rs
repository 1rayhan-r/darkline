//! Plain text: paragraphs from the document model, or a page's lines as they are.

use crate::model::{Block, plain};
use crate::Options;
use reader_core::TextPage;

/// A page's lines in order, one per line, a word broken by a hyphen at a line's end joined
/// on the first line (as \`pdftotext\` does): the hyphen goes when the next line starts in
/// lower case, unless the page spells the word with it and never without.
pub fn lines_text(tp: &TextPage) -> String {
    let chars = |l: &reader_core::TextLine| tp.chars[l.chars.clone()].iter().map(|c| c.c);
    let lines: Vec<&reader_core::TextLine> = tp.lines.iter().filter(|l| chars(l).any(|c| !c.is_whitespace())).collect();
    let broken = |a: &reader_core::TextLine, b: &reader_core::TextLine| {
        let mut it = chars(a).rev().filter(|c| !c.is_whitespace());
        matches!(it.next(), Some('-' | '\u{2010}' | '\u{00AD}')) && it.next().is_some_and(char::is_alphabetic) && chars(b).find(|c| !c.is_whitespace()).is_some_and(char::is_lowercase)
    };
    // Most pages have no broken word: their text as it is.
    if !lines.windows(2).any(|w| broken(w[0], w[1])) {
        return tp.text();
    }
    // Whether the page spells a word (case aside, punctuation trimmed) somewhere whole.
    let page = tp.text();
    let spelled = |word: &str| page.split_whitespace().any(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-').eq_ignore_ascii_case(word));
    let mut out = String::with_capacity(page.len() + 16);
    // Characters of the next line already written (its first word, joined to this line's end).
    let mut skip = 0usize;
    for (i, l) in lines.iter().enumerate() {
        // A line that was only the joined word leaves nothing.
        let start = out.len();
        if i > 0 && !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        let mut cs = chars(l).skip(skip).peekable();
        if skip > 0 {
            while cs.next_if(|c| c.is_whitespace()).is_some() {}
        }
        out.extend(cs);
        while out.ends_with(char::is_whitespace) && out.len() > start {
            out.pop();
        }
        skip = 0;
        if let Some(next) = lines.get(i + 1)
            && broken(l, next)
        {
            let stem_start = out.rfind(char::is_whitespace).map_or(0, |k| k + 1);
            let hy = out.chars().last().map_or(0, char::len_utf8);
            let stem = out[stem_start..out.len() - hy].to_string();
            let lead = chars(next).take_while(|c| c.is_whitespace()).count();
            let right: String = chars(next).skip(lead).take_while(|c| !c.is_whitespace()).collect();
            let word_r: String = right.chars().take_while(|c| c.is_alphabetic()).collect();
            let keep = !spelled(&format!("{stem}{word_r}")) && spelled(&format!("{stem}-{word_r}"));
            if !keep {
                out.truncate(out.len() - hy);
            }
            out.push_str(&right);
            skip = lead + right.chars().count();
        }
    }
    out
}

/// The document model as plain text.
pub(crate) fn write(blocks: &[Block], opts: &Options) -> String {
    let mut out = String::new();
    let mut first_page = true;
    let sep = |out: &mut String| {
        if !out.is_empty() && !out.ends_with("\n\n") && !out.ends_with('\x0c') {
            out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
        }
    };
    for b in blocks {
        match b {
            Block::Page { .. } => {
                if opts.page_breaks && !first_page {
                    while out.ends_with('\n') {
                        out.pop();
                    }
                    out.push_str("\n\x0c");
                }
                first_page = false;
                continue;
            }
            Block::Figure { .. } => continue,
            _ => sep(&mut out),
        }
        match b {
            Block::Title(t) | Block::Heading { text: t, .. } | Block::Para(t) | Block::Caption(t) => out.push_str(plain(t).trim()),
            Block::List { ordered, items } => {
                for (k, (depth, n, t)) in items.iter().enumerate() {
                    if k > 0 {
                        out.push('\n');
                    }
                    out.push_str(&"  ".repeat(*depth as usize));
                    match (ordered, n) {
                        (true, Some(n)) => out.push_str(&format!("{n}. ")),
                        _ => out.push_str("- "),
                    }
                    out.push_str(plain(t).trim());
                }
            }
            Block::Code(lines) => out.push_str(&lines.join("\n")),
            Block::Table { rows, .. } => out.push_str(&rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n")),
            Block::Footnote { mark, text, .. } => {
                if !mark.is_empty() {
                    out.push_str(mark);
                    out.push(' ');
                }
                out.push_str(plain(text).trim());
            }
            Block::Figure { .. } | Block::Page { .. } => {}
        }
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}
