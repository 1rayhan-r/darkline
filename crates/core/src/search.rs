//! Find text on a page: case- and whitespace-insensitive by default, across line breaks.

use crate::geom::Rect;
use crate::text::TextPage;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SearchHit {
    pub page: usize,
    /// Caret range of the match on the page.
    pub start: usize,
    pub end: usize,
    /// Highlight rectangles in page space, one per line.
    pub rects: Vec<Rect>,
}

fn fold(c: char, case_sensitive: bool) -> char {
    if case_sensitive { c } else { c.to_lowercase().next().unwrap_or(c) }
}

impl TextPage {
    /// All matches of `query` on this page, in reading order.
    pub fn find(&self, query: &str, opts: SearchOptions) -> Vec<SearchHit> {
        let needle: Vec<char> = {
            let mut v = Vec::new();
            for w in query.split_whitespace() {
                if !v.is_empty() {
                    v.push(' ');
                }
                v.extend(w.chars().map(|c| fold(c, opts.case_sensitive)));
            }
            v
        };
        if needle.is_empty() {
            return Vec::new();
        }
        // The page as one string: whitespace collapsed, lines joined by a space; `map` holds
        // the caret index each folded character came from.
        let mut hay: Vec<char> = Vec::with_capacity(self.chars.len() + self.lines.len());
        let mut map: Vec<usize> = Vec::with_capacity(hay.capacity());
        let mut join = false;
        for line in &self.lines {
            if join {
                // The previous line's word continues here: drop its hyphen, add no space.
                if hay.last() == Some(&'-') {
                    hay.pop();
                    map.pop();
                }
            } else if !hay.is_empty() && hay.last() != Some(&' ') {
                hay.push(' ');
                map.push(line.chars.start);
            }
            join = line.hyphenated;
            for i in line.chars.clone() {
                let c = self.chars[i].c;
                if c.is_whitespace() {
                    if hay.last() != Some(&' ') {
                        hay.push(' ');
                        map.push(i);
                    }
                } else {
                    hay.push(fold(c, opts.case_sensitive));
                    map.push(i);
                }
            }
        }
        let mut hits = Vec::new();
        let n = needle.len();
        let mut i = 0;
        while i + n <= hay.len() {
            if hay[i..i + n] == needle[..] {
                let word_ok = !opts.whole_word
                    || ((i == 0 || !hay[i - 1].is_alphanumeric()) && (i + n == hay.len() || !hay[i + n].is_alphanumeric()));
                if word_ok {
                    let (start, end) = (map[i], map[i + n - 1] + 1);
                    hits.push(SearchHit { page: self.page, start, end, rects: self.range_rects(start..end) });
                    i += n;
                    continue;
                }
            }
            i += 1;
        }
        hits
    }
}
