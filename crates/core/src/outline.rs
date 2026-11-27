//! The document outline (bookmarks).

/// One outline entry. `page` is a 0-based page index when the destination resolves.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct OutlineItem {
    pub title: String,
    pub page: Option<usize>,
    /// The destination's top in page space, when it names one.
    pub top: Option<f32>,
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Vec::is_empty"))]
    pub children: Vec<OutlineItem>,
}

/// A link on a page: to a place in the document (a `GoTo` action or a destination) or to a URI
/// (a `URI` action). Launch, `GoToR` and JavaScript actions aren't read.
#[derive(Clone, Debug, PartialEq)]
pub struct PageLink {
    /// The clickable area, `[x0, y0, x1, y1]` in page space.
    pub rect: [f32; 4],
    pub target: LinkTarget,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LinkTarget {
    /// A 0-based page, and the destination's top in page space when it names one.
    Page { page: usize, top: Option<f32> },
    /// The URI as the file gives it (callers decide what they open).
    Uri(String),
}

impl OutlineItem {
    /// Depth-first walk with each item's depth.
    pub fn walk<'a>(items: &'a [OutlineItem], out: &mut Vec<(usize, &'a OutlineItem)>, depth: usize) {
        for item in items {
            out.push((depth, item));
            Self::walk(&item.children, out, depth + 1);
        }
    }
}


// ---- Generating an outline for a document that has none ----

/// Where a generated outline came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum OutlineSource {
    /// The tagged structure's headings (\`H1\`-\`H6\`).
    Tagged,
    /// Lines that look like headings: larger or bolder than the body text, numbered.
    Text,
}

/// A generated outline, to show as a preview before it replaces the document's.
#[derive(Clone, Debug)]
pub struct Generated {
    pub items: Vec<OutlineItem>,
    pub source: OutlineSource,
}

/// One line of text on a page, with the style it is set in.
#[derive(Clone, Debug, Default)]
struct Line {
    page: usize,
    text: String,
    size: f32,
    /// Mean ink of its letters (see \`RawGlyph::ink\`), 0 when unmeasured.
    ink: f32,
    weight: u16,
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
    chars: usize,
    /// Characters set in a font that says it is bold.
    heavy: usize,
}

impl Line {
    fn bold(&self, body_ink: f32) -> bool {
        self.weight >= 600 || (self.weight == 0 && self.ink > 0.0 && body_ink > 0.0 && self.ink > body_ink * 1.18)
    }
}

/// A page's lines: glyphs in drawing order, a new line where the baseline moves, the size
/// changes a lot, or the text jumps back or far ahead (another column).
fn lines_of(page: usize, glyphs: &[crate::backend::RawGlyph]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut cur: Option<(Line, f32, f32, usize)> = None; // line, baseline, ink sum, letters
    let finish = |c: Option<(Line, f32, f32, usize)>, out: &mut Vec<Line>| {
        if let Some((mut l, _, ink, n)) = c {
            l.ink = if n > 0 { ink / n as f32 } else { 0.0 };
            l.text = l.text.split_whitespace().collect::<Vec<_>>().join(" ");
            // Bold when most of it is (a bold lead-in doesn't make a paragraph a heading).
            l.weight = if l.heavy * 2 > l.chars { 700 } else if l.weight >= 600 { 400 } else { l.weight };
            if !l.text.is_empty() {
                out.push(l);
            }
        }
    };
    for g in glyphs {
        if g.invisible || g.text.is_empty() || g.size < 1.0 {
            continue;
        }
        let [tl, tr, _, bl] = g.quad.points;
        if (tr.y - tl.y).abs() > 0.2 * g.size || tr.x < tl.x {
            continue; // rotated or mirrored text: not a heading
        }
        let base = bl.y;
        let split = match &cur {
            None => true,
            Some((l, b, ..)) => {
                let s = l.size.max(g.size);
                (base - b).abs() > 0.4 * s || tl.x < l.right - 2.0 * s || tl.x > l.right + 2.5 * s || (g.size / l.size.max(0.1) - 1.0).abs() > 0.3
            }
        };
        if split {
            finish(cur.take(), &mut out);
            cur = Some((Line { page, size: g.size, top: tl.y, bottom: bl.y, left: tl.x, right: tl.x, weight: g.weight, ..Default::default() }, base, 0.0, 0));
        }
        let (l, _, ink, n) = cur.as_mut().unwrap();
        if tl.x > l.right + 0.2 * g.size && !l.text.ends_with(' ') && !l.text.is_empty() {
            l.text.push(' ');
        }
        l.text.push_str(&g.text);
        let k = g.text.chars().count();
        l.size = (l.size * l.chars as f32 + g.size * k as f32) / (l.chars + k) as f32;
        l.chars += k;
        l.right = l.right.max(tr.x);
        l.top = l.top.min(tl.y);
        l.bottom = l.bottom.max(bl.y);
        if g.weight >= 600 {
            l.heavy += k;
        }
        if g.ink > 0.0 {
            *ink += g.ink;
            *n += 1;
        }
    }
    finish(cur, &mut out);
    out
}

/// "1", "1.2", "2.3.1", "A.1", "IV" at the start of a heading, and how deep it is.
fn numbering(text: &str) -> Option<(usize, usize)> {
    let first = text.split_whitespace().next()?;
    let rest = text[first.len()..].trim_start();
    for word in ["chapter", "part", "appendix", "section", "book"] {
        if first.eq_ignore_ascii_case(word) && !rest.is_empty() {
            return Some((1, first.len()));
        }
    }
    let t = first.trim_end_matches(['.', ':', ')']);
    if t.is_empty() || rest.is_empty() || !rest.chars().next().is_some_and(|c| c.is_alphabetic() || c == '“' || c == '"') {
        return None;
    }
    let parts: Vec<&str> = t.split('.').collect();
    let ok = parts.iter().enumerate().all(|(i, p)| {
        !p.is_empty() && p.len() <= 3 && (p.chars().all(|c| c.is_ascii_digit()) || (i == 0 && p.len() == 1 && p.chars().all(|c| c.is_ascii_uppercase())))
    });
    if ok && parts.iter().any(|p| p.chars().all(|c| c.is_ascii_digit())) {
        return Some((parts.len(), first.len()));
    }
    let roman = t.len() <= 5 && t.chars().all(|c| "IVXLC".contains(c)) && first.ends_with('.');
    roman.then_some((1, first.len()))
}

/// Text normalised for telling repeated headers and footers: digits as \`#\`, lower case.
fn furniture_key(t: &str) -> String {
    t.chars().map(|c| if c.is_ascii_digit() { '#' } else { c.to_ascii_lowercase() }).filter(|c| !c.is_whitespace()).collect()
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// An outline from lines that look like headings.
fn from_text(pages: &[(usize, f32, Vec<Line>)]) -> Vec<OutlineItem> {
    let all: Vec<&Line> = pages.iter().flat_map(|(_, _, l)| l.iter()).collect();
    if all.is_empty() {
        return Vec::new();
    }
    // The body: the size most characters are set in, and its ink.
    let mut by_size: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
    for l in &all {
        *by_size.entry((l.size * 2.0).round() as i32).or_default() += l.chars;
    }
    let body_size = by_size.iter().max_by_key(|(_, n)| **n).map(|(s, _)| *s as f32 / 2.0).unwrap_or(10.0);
    let body_ink = median(all.iter().filter(|l| (l.size - body_size).abs() < 0.6 && l.ink > 0.0 && l.weight < 600).map(|l| l.ink).collect());
    let body_bold = all.iter().filter(|l| (l.size - body_size).abs() < 0.6).filter(|l| l.bold(body_ink)).map(|l| l.chars).sum::<usize>() * 2
        > all.iter().filter(|l| (l.size - body_size).abs() < 0.6).map(|l| l.chars).sum::<usize>();
    // Headers and footers: the same line (numbers aside) near the top or bottom of many pages.
    let mut furniture: std::collections::HashMap<String, std::collections::HashSet<usize>> = std::collections::HashMap::new();
    for (p, h, ls) in pages {
        for l in ls {
            if l.top < 0.1 * h || l.bottom > 0.9 * h {
                furniture.entry(furniture_key(&l.text)).or_default().insert(*p);
            }
        }
    }
    let repeated = |l: &Line, h: f32| (l.top < 0.1 * h || l.bottom > 0.9 * h) && furniture.get(&furniture_key(&l.text)).is_some_and(|s| s.len() >= 3);

    struct Cand {
        page: usize,
        text: String,
        top: f32,
        size: f32,
        bold: bool,
        number: Option<usize>,
        bottom: f32,
        ratio: f32,
    }
    let mut cands: Vec<Cand> = Vec::new();
    for (_, h, ls) in pages {
        for (i, l) in ls.iter().enumerate() {
            let t = l.text.trim();
            let words = t.split_whitespace().count();
            if !(2..=160).contains(&t.chars().count()) || words > 24 || !t.chars().any(|c| c.is_alphabetic()) || repeated(l, *h) {
                continue;
            }
            // A sentence (or a clause of one), not a title.
            if t.ends_with([',', ';']) || (t.ends_with('.') && !t.ends_with("..")) || t.starts_with(|c: char| c.is_lowercase() || c == '(' || c == '•') {
                continue;
            }
            // Table-of-contents lines: a title and a page number, often with leaders.
            if t.ends_with(|c: char| c.is_ascii_digit()) && (t.contains("..") || t.contains(". .") || t.contains("…")) {
                continue;
            }
            let letters = t.chars().filter(|c| c.is_alphabetic()).count();
            if letters * 10 < t.chars().count() * 4 {
                continue; // mostly figures: a table row
            }
            // A table cell: another line on the same baseline beside it.
            if ls.iter().any(|o| !std::ptr::eq(o, l) && (o.top - l.top).abs() < 0.3 * l.size && (o.right < l.left - 0.5 * l.size || o.left > l.right + 0.5 * l.size)) {
                continue;
            }
            let lead = t.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
            if ["figure", "fig.", "table", "listing", "example", "algorithm"].contains(&lead.as_str()) {
                continue;
            }
            let ratio = l.size / body_size.max(1.0);
            let bold = l.bold(body_ink) && !body_bold;
            let number = numbering(t).map(|(d, _)| d);
            // Alone on its line: no line just before or after it in the same size within a line.
            let alone = |j: Option<&Line>| j.is_none_or(|o| (o.size - l.size).abs() > 0.5 || (o.top - l.top).abs() > 1.8 * l.size);
            let isolated = alone(i.checked_sub(1).and_then(|j| ls.get(j))) || alone(ls.get(i + 1));
            let heading = ratio >= 1.15 || (bold && ratio >= 0.9 && (number.is_some() || (isolated && words <= 12)));
            if heading {
                cands.push(Cand { page: l.page, text: t.to_string(), top: l.top, size: l.size, bold, number, bottom: l.bottom, ratio });
            }
        }
    }
    // A contents page: many lines ending in a page number.
    let mut numbered_end: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let ends_in_number = |t: &str| t.rsplit_once(' ').is_some_and(|(_, n)| !n.is_empty() && n.len() <= 4 && n.chars().all(|c| c.is_ascii_digit() || "ivxlc".contains(c)));
    for c in &cands {
        if ends_in_number(&c.text) {
            *numbered_end.entry(c.page).or_default() += 1;
        }
    }
    cands.retain(|c| !(ends_in_number(&c.text) && numbered_end[&c.page] >= 4));
    // The same words twice on one page: labels in a figure, not headings.
    let mut seen: std::collections::HashMap<(usize, String), usize> = std::collections::HashMap::new();
    for c in &cands {
        *seen.entry((c.page, c.text.clone())).or_default() += 1;
    }
    cands.retain(|c| seen[&(c.page, c.text.clone())] == 1);
    // Body-size labels on many pages (a table's header row, "Example"): not headings.
    let mut pages_of: std::collections::HashMap<String, std::collections::HashSet<usize>> = std::collections::HashMap::new();
    for c in cands.iter().filter(|c| c.number.is_none()) {
        pages_of.entry(c.text.to_lowercase()).or_default().insert(c.page);
    }
    cands.retain(|c| c.number.is_some() || c.ratio >= 1.15 || pages_of[&c.text.to_lowercase()].len() < 3);
    // When most headings are numbered, unnumbered ones before the first numbered one are a
    // title page (title, authors, a notice).
    let numbered = cands.iter().filter(|c| c.number.is_some()).count();
    if numbered * 2 >= cands.len() && numbered > 0 {
        let first = cands.iter().position(|c| c.number.is_some()).unwrap_or(0);
        cands.drain(..first);
    }
    // Lines of one heading set over two or more lines: one heading.
    let mut merged: Vec<Cand> = Vec::new();
    for c in cands {
        if let Some(p) = merged.last_mut()
            && p.page == c.page
            && (p.size - c.size).abs() < 0.5
            && p.bold == c.bold
            && c.top - p.bottom < 0.9 * c.size
            && c.top > p.top
            && c.number.is_none()
        {
            p.text = format!("{} {}", p.text, c.text);
            p.bottom = c.bottom;
            continue;
        }
        merged.push(c);
    }
    // Styles: what is set in one too often, on most pages, is emphasis, not headings.
    let key = |c: &Cand| ((c.size * 2.0).round() as i32, c.bold);
    let mut styles: std::collections::HashMap<(i32, bool), (usize, std::collections::HashSet<usize>)> = std::collections::HashMap::new();
    for c in &merged {
        let e = styles.entry(key(c)).or_default();
        e.0 += 1;
        e.1.insert(c.page);
    }
    let n_pages = pages.len().max(1);
    styles.retain(|_, (n, ps)| !(*n > 3 * n_pages || (ps.len() * 10 > n_pages * 8 && n_pages > 4 && *n > 2 * n_pages)));
    merged.retain(|c| styles.contains_key(&key(c)));
    // A document title: the largest style, used once, on the first page it appears on. It
    // stands over everything rather than beside the first chapter, so it is left out.
    if let Some((&top_style, _)) = styles.iter().max_by(|a, b| a.0.0.cmp(&b.0.0)) {
        let uses: Vec<usize> = merged.iter().enumerate().filter(|(_, c)| key(c) == top_style).map(|(i, _)| i).collect();
        if uses.len() == 1 && merged.len() > 3 && merged[uses[0]].page <= 1 {
            merged.remove(uses[0]);
            styles.remove(&top_style);
        }
    }
    // Levels: larger first, then bold; at most four.
    let mut order: Vec<(i32, bool)> = styles.keys().copied().collect();
    order.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let rank = |c: &Cand| order.iter().position(|s| *s == key(c)).unwrap_or(0);
    // Numbered headings say their own depth. Others go under the last heading set larger, or
    // beside one set alike; under a numbered one set alike when more of its numbered siblings
    // follow ("Line Width" between "4.3.2" and "4.3.3"), beside it when none do ("References"
    // after the last chapter).
    let ranks: Vec<usize> = merged.iter().map(rank).collect();
    let numbered_follows = |i: usize| {
        let r = ranks[i];
        merged[i + 1..].iter().zip(&ranks[i + 1..]).take_while(|(_, rj)| **rj >= r).any(|(c, rj)| *rj == r && c.number.is_some())
    };
    let mut flat: Vec<(usize, OutlineItem)> = Vec::new();
    let mut open: Vec<(usize, usize, bool)> = Vec::new(); // (style rank, level, numbered) above
    for (i, c) in merged.iter().enumerate() {
        let r = ranks[i];
        let level = match c.number {
            Some(d) => d,
            None => {
                while open.last().is_some_and(|(sr, ..)| *sr > r) {
                    open.pop();
                }
                match open.last() {
                    Some((sr, l, numbered)) if *sr == r => l + (*numbered && numbered_follows(i)) as usize,
                    Some((_, l, _)) => l + 1,
                    None => 1,
                }
            }
        }
        .clamp(1, 6);
        while open.last().is_some_and(|(_, l, _)| *l >= level) {
            open.pop();
        }
        open.push((r, level, c.number.is_some()));
        flat.push((level, OutlineItem { title: c.text.clone(), page: Some(c.page), top: Some((c.top - 0.2 * c.size).max(0.0)), children: Vec::new() }));
    }
    nest(flat)
}

/// A tree from (level, item) pairs in order.
fn nest(flat: Vec<(usize, OutlineItem)>) -> Vec<OutlineItem> {
    let mut root: Vec<OutlineItem> = Vec::new();
    let mut stack: Vec<(usize, OutlineItem)> = Vec::new();
    let pop = |stack: &mut Vec<(usize, OutlineItem)>, root: &mut Vec<OutlineItem>| {
        let (_, item) = stack.pop().unwrap();
        match stack.last_mut() {
            Some((_, parent)) => parent.children.push(item),
            None => root.push(item),
        }
    };
    for (level, item) in flat {
        while stack.last().is_some_and(|(l, _)| *l >= level) {
            pop(&mut stack, &mut root);
        }
        stack.push((level, item));
    }
    while !stack.is_empty() {
        pop(&mut stack, &mut root);
    }
    root
}

/// A title for a bookmark of the view from `top` of page `page` (page space), `height` tall:
/// the first line in it set larger or bolder than the page's text, as a heading is.
pub fn heading_near(doc: &crate::Document, page: usize, top: f32, height: f32) -> Option<String> {
    let glyphs = doc.backend().content_styled(page).ok()?.glyphs;
    let lines = lines_of(page, &glyphs);
    let mut by_size: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
    for l in &lines {
        *by_size.entry((l.size * 2.0).round() as i32).or_default() += l.chars;
    }
    let body = by_size.iter().max_by_key(|(_, n)| **n).map(|(s, _)| *s as f32 / 2.0)?;
    let body_ink = median(lines.iter().filter(|l| (l.size - body).abs() < 0.6 && l.ink > 0.0 && l.weight < 600).map(|l| l.ink).collect());
    lines
        .iter()
        .filter(|l| l.bottom >= top - 2.0 && l.top <= top + height)
        .filter(|l| {
            let t = l.text.trim();
            let n = t.chars().count();
            (2..=120).contains(&n) && t.split_whitespace().count() <= 16 && t.chars().any(|c| c.is_alphabetic()) && !t.ends_with(['.', ',', ';'])
        })
        .filter(|l| l.size >= body * 1.15 || (l.bold(body_ink) && (l.size - body).abs() < 0.6 && numbering(l.text.trim()).is_some()) || (l.bold(body_ink) && l.size > body))
        .min_by(|a, b| a.top.total_cmp(&b.top))
        .map(|l| l.text.trim().to_string())
}

/// The text of a heading's marked content on its page, and where it starts.
fn heading_text(glyphs: &[crate::backend::RawGlyph], mcids: &[i32]) -> Option<(String, f32)> {
    let mine: Vec<&crate::backend::RawGlyph> = glyphs.iter().filter(|g| g.mcid.is_some_and(|m| mcids.contains(&m)) && !g.invisible).collect();
    let top = mine.iter().map(|g| g.quad.points[0].y).fold(f32::MAX, f32::min);
    let mut text = String::new();
    let mut right = f32::MIN;
    let mut base = f32::MIN;
    for g in &mine {
        let [tl, tr, _, bl] = g.quad.points;
        if !text.is_empty() && !text.ends_with(' ') && (tl.x > right + 0.2 * g.size || (bl.y - base).abs() > 0.5 * g.size) {
            text.push(' ');
        }
        text.push_str(&g.text);
        right = tr.x;
        base = bl.y;
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some((text, top))
}

/// Generate an outline: from the structure tree's headings when the document is tagged, else
/// from lines that look like headings (larger or bolder than the body, numbered like "2.1",
/// not repeated as a header or footer). Reads every page; \`cancel\` stops it.
pub fn generate(doc: &crate::Document, cancel: &crate::CancelToken) -> crate::Result<Generated> {
    let n = doc.page_count();
    let styled = |p: usize| doc.backend().content_styled(p);
    let tagged = doc.backend().structure_headings();
    if tagged.iter().filter(|h| h.page.is_some()).count() >= 2 {
        let mut cache: std::collections::HashMap<usize, Vec<crate::backend::RawGlyph>> = std::collections::HashMap::new();
        let mut flat = Vec::new();
        for h in &tagged {
            if cancel.is_cancelled() {
                return Err(crate::Error::cancelled());
            }
            let Some(p) = h.page.filter(|p| *p < n) else { continue };
            let glyphs = cache.entry(p).or_insert_with(|| styled(p).map(|c| c.glyphs).unwrap_or_default());
            let found = heading_text(glyphs, &h.mcids);
            let Some((title, top)) = found.or_else(|| h.text.clone().map(|t| (t, f32::MAX))) else { continue };
            flat.push((h.level as usize, OutlineItem { title, page: Some(p), top: (top < f32::MAX).then_some(top), children: Vec::new() }));
        }
        if flat.len() >= 2 {
            return Ok(Generated { items: nest(flat), source: OutlineSource::Tagged });
        }
    }
    // Every page's lines, on all cores.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 16);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<(usize, f32, Vec<Line>)> = std::thread::scope(|sc| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                sc.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let p = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if p >= n || cancel.is_cancelled() {
                            break;
                        }
                        let h = doc.page_size(p).map(|s| s.h).unwrap_or(792.0);
                        let lines = styled(p).map(|c| lines_of(p, &c.glyphs)).unwrap_or_default();
                        mine.push((p, h, lines));
                    }
                    mine
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    });
    if cancel.is_cancelled() {
        return Err(crate::Error::cancelled());
    }
    let mut pages = results;
    pages.sort_by_key(|(p, ..)| *p);
    Ok(Generated { items: from_text(&pages), source: OutlineSource::Text })
}