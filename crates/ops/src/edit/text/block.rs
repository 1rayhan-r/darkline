//! Paragraph edits: a block of page text ([`super::blocks`]) set anew from its new text, one line
//! at a time. Each line is drawn where the block's line of that number was drawn (at its first run's
//! operator, in its state and its marked content), the line's other runs taken out; lines the
//! paragraph grows by go after its last, into blank space below it. A line comes out as it was
//! (and isn't touched) when its text is: the edit's lines stop being set at the first one that does.
//!
//! Lines are broken one at a time, first-fit: each line keeps where it broke while its text still
//! fits there spaced as the block's lines are spaced, else takes as many words as fit. No line
//! is set looking at the lines after it: a paragraph-wide optimiser of breaks (Knuth-Plass, or
//! Adobe's multi-line composer, US 7,949,951) is deliberately not used.

use super::*;
use std::ops::Range;

/// A soft hyphen: where a word broken at a line's end was joined again (drawn as a hyphen where a
/// line breaks there, else not at all).
const SOFT: char = '\u{AD}';

/// A line of the block as it was.
struct Old {
    /// Its runs (in content order); the first is where its new line is drawn.
    runs: Vec<usize>,
    baseline: f64,
    left: f64,
    right: f64,
    text: String,
}

/// A piece of the new text between two places a line may break, as it's set: its glyphs (and
/// what they're set in), the spaces after it, and where it ends in the text.
struct Seg {
    glyphs: Vec<(Set, Piece)>,
    /// Its glyphs' advances (text space, character spacing left out: lines set their own), and
    /// how many glyphs it has (for that spacing).
    width: f64,
    count: usize,
    /// It ends at a soft hyphen: a hyphen's glyphs and width where a line breaks after it.
    hyphen: Option<(Vec<(Set, Piece)>, f64)>,
    spaces: usize,
    end: usize,
    /// Its text as drawn mid-line (no soft hyphen), and how far past a margin it may end: some of
    /// its last glyph, when that's punctuation (TeX's microtype hangs it out into the margin).
    text: String,
    hang: f64,
}

/// A word as an old line drew it: its glyphs, its advance (text space, its line's character
/// spacing taken out), and how many glyphs it has.
type Drawn = (Vec<Piece>, f64, usize);

/// What [`edit_block_with`] did: what it set, each new line's baseline and text as it reads, and
/// the area it drew in.
struct Done {
    setting: Setting,
    expect: Vec<(f64, String)>,
    area: [f64; 4],
}

/// A line as it's set: its segments, where it starts, the space between its words, and the
/// character and word spacing it's set with.
struct New {
    segs: Range<usize>,
    x: f64,
    space: f64,
    tc: f64,
    tw: f64,
}

/// How a justified block's lines reach the margin, as its producer had them: word spacing (`Tw`),
/// character spacing (`Tc`), or adjustments between words in the text itself (TeX's way).
#[derive(Clone, Copy, PartialEq)]
enum Fill {
    Adjust,
    Words,
    Chars,
}

/// The paragraph's text as an edit of block `lines` (its lines' boxes: [`super::blocks`]) on page
/// `page` starts from: its lines' text joined by spaces, a word a line's end broke with a hyphen
/// joined again by a soft hyphen.
pub fn block_text(d: &EditDoc, page: usize, lines: &[[f64; 4]]) -> Result<String> {
    let cache = FontCache::new();
    let mut faces = HashMap::new();
    let w = walk(d, page, &cache, &mut faces)?;
    let b = gate(d, page, lines)?;
    Ok(joined(&old_lines(&w, &b)).0)
}

/// Block `lines` on page `page` checked for editing as a paragraph: why not, as the error.
fn gate(d: &EditDoc, page: usize, lines: &[[f64; 4]]) -> Result<Block> {
    let b = blocks(d, page, &[lines.to_vec()])?.pop().ok_or_else(|| invalid("there's no such block of text on the page"))?;
    match (&b.line_only, b.align) {
        (Some(why), _) => Err(invalid(why.clone())),
        (None, None) => Err(invalid("It can't be told how its lines are set.")),
        _ => Ok(b),
    }
}

fn old_lines(w: &Walk, b: &Block) -> Vec<Old> {
    b.lines
        .iter()
        .map(|l| {
            let mut runs = l.runs.clone();
            let text: String = line_pieces(w, &runs).iter().map(|p| p.0.ch.as_str()).collect();
            runs.sort_by_key(|&i| w.shows[i].op);
            Old { runs, baseline: l.baseline, left: l.left, right: l.right, text: spaced(text.trim()) }
        })
        .collect()
}

/// A line's pieces (its `runs`'), in order along it, with where each ends (page space); a space
/// put between two where they're apart by more than 0.15 em with none (runs set apart by moving
/// to where the next starts: a citation's numbers, each a run of its own).
fn line_pieces(w: &Walk, runs: &[usize]) -> Vec<(Piece, f64)> {
    let mut all: Vec<(Piece, f64, f64)> = runs
        .iter()
        .flat_map(|&i| {
            let s = &w.shows[i];
            (0..s.pieces.len()).map(move |k| (s.pieces[k].clone(), s.pieces.get(k + 1).map_or(s.end, |n| n.x), s.page_size))
        })
        .collect();
    all.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
    // A piece ends where the next along the line starts, at the latest (a run's end can take in
    // an adjustment after its last glyph that the next run, placed where it is, undoes).
    for k in 1..all.len() {
        let next = all[k].0.x;
        if next > all[k - 1].0.x {
            all[k - 1].1 = all[k - 1].1.min(next);
        }
    }
    let mut out: Vec<(Piece, f64)> = Vec::new();
    let mut end: Option<f64> = None;
    for (p, e, em) in all {
        let blank = p.ch.trim().is_empty();
        if let Some(prev) = end
            && !blank
            && out.last().is_some_and(|q| !q.0.ch.trim().is_empty())
            && p.x - prev > 0.15 * em
        {
            out.push((Piece { ch: " ".into(), kind: Kind::Gap(0.0), pre: 0.0, x: prev }, p.x));
        }
        end = Some(e);
        out.push((p, e));
    }
    out
}

/// The lines' text joined (see [`block_text`]), and where each line starts in it.
fn joined(old: &[Old]) -> (String, Vec<usize>) {
    let mut s = String::new();
    let mut starts = Vec::new();
    for (k, l) in old.iter().enumerate() {
        if k > 0 {
            let next = l.text.chars().next().unwrap_or(' ');
            let mut tail = s.chars().rev();
            let broken = matches!(tail.next(), Some('-' | '\u{2010}')) && tail.next().is_some_and(char::is_alphabetic) && next.is_lowercase();
            if broken {
                s.pop();
                s.push(SOFT);
            } else {
                s.push(' ');
            }
        }
        starts.push(s.len());
        s.push_str(&l.text);
    }
    (s, starts)
}

/// Set block `lines` (its lines' boxes, [`super::blocks`]) on page `page` to `text` as a paragraph,
/// checked as a line's edit is ([`super::verify`]): undone, and the error says why, when it
/// doesn't read back as typed, draws a glyph its font hasn't, or changes the page outside it.
pub fn edit_block(d: &mut EditDoc, page: usize, lines: &[[f64; 4]], text: &str) -> Result<Setting> {
    let before = d.clone();
    let Done { setting, expect, area } = edit_block_with(d, page, lines, text, Search::Full)?;
    if let Err(e) = check_block(&before, d, page, &expect, area) {
        *d = before;
        return Err(e);
    }
    Ok(setting)
}

/// [`edit_block`] unchecked: what it set, each line's text as it now reads (and its baseline), and
/// the area it drew in.
fn edit_block_with(d: &mut EditDoc, page: usize, lines: &[[f64; 4]], text: &str, search: Search) -> Result<Done> {
    let b = gate(d, page, lines)?;
    let text: String = spaced(&text.replace(['\n', '\r', '\t'], " ")).trim().to_string();
    if text.is_empty() {
        return Err(invalid("A paragraph can't be emptied this way: delete its text instead."));
    }
    let (content, pid, taken, edits, expect, area) = {
        let cache = FontCache::new();
        let mut faces = HashMap::new();
        let w = walk(d, page, &cache, &mut faces)?;
        let old = old_lines(&w, &b);
        let slot = &w.shows[old[0].runs[0]];
        if old.iter().flat_map(|l| &l.runs).any(|&i| w.shows[i].font != slot.font) {
            return Err(invalid("Its lines are set in different copies of the font: edited a line at a time."));
        }
        let f = &faces[&slot.font];
        let (size, th) = (slot.size, slot.th);
        let em = slot.page_size;
        let tol = (0.12 * em).max(1.0);
        let mut sources = Sources::new(d, page, &cache, &w, slot, f, &text, &text, search);

        // Page space per text space unit along each line (pdfTeX's font expansion widens or narrows
        // each line by its own text matrix): the layout's in text space, each line's room in it.
        let along = |s: &Show| (s.line.as_coeffs()[0].powi(2) + s.line.as_coeffs()[1].powi(2)).sqrt().max(1e-9);
        let scales: Vec<f64> = old.iter().map(|l| along(&w.shows[l.runs[0]])).collect();
        let scale_of = |k: usize| scales[k.min(scales.len() - 1)];

        // Each word of the old lines, its glyphs (spaces and the hyphen ending a line apart), to set
        // again as they were (kerning and ligatures kept), with its advance as drawn (text space,
        // its line's character spacing taken out) and how many glyphs it has.
        let mut pool: HashMap<String, Drawn> = HashMap::new();
        // (In order, each word as it may read in the joined text: one a line's end broke by a
        // hyphen, with it or without.)
        let mut order: Vec<Vec<(String, Drawn)>> = Vec::new();
        for (k, l) in old.iter().enumerate() {
            let tc = w.shows[l.runs[0]].tc;
            let measured = |word: &[(Piece, f64)]| -> Drawn {
                let mut pieces: Vec<Piece> = word.iter().map(|p| p.0.clone()).collect();
                if let Some(first) = pieces.first_mut() {
                    first.pre = 0.0;
                }
                let count = pieces.iter().filter(|p| matches!(p.kind, Kind::Code(_))).count();
                let width = word.last().map_or(0.0, |e| e.1) - word.first().map_or(0.0, |s| s.0.x);
                (pieces, width / scale_of(k) - tc * th * count as f64, count)
            };
            let mut word: Vec<(Piece, f64)> = Vec::new();
            for (p, end) in line_pieces(&w, &l.runs).into_iter().chain([(Piece { ch: " ".into(), kind: Kind::Gap(0.0), pre: 0.0, x: 0.0 }, 0.0)]) {
                if p.ch.trim().is_empty() || matches!(p.kind, Kind::Gap(_)) {
                    if word.len() > 1 && word.last().is_some_and(|h| h.0.ch == "-") {
                        pool.entry("-".into()).or_insert_with(|| measured(&word[word.len() - 1..]));
                    }
                    let key: String = word.iter().map(|p| p.0.ch.as_str()).collect();
                    if !key.is_empty() {
                        // A word broken at the line's end: its part before the hyphen too.
                        let mut ways = vec![(key.clone(), measured(&word))];
                        if key.len() > 1 && key.ends_with('-') {
                            pool.entry(key[..key.len() - 1].to_string()).or_insert_with(|| measured(&word[..word.len() - 1]));
                            ways.push((key[..key.len() - 1].to_string(), measured(&word[..word.len() - 1])));
                        }
                        order.push(ways);
                        pool.entry(key).or_insert_with(|| measured(&word));
                    }
                    word.clear();
                } else {
                    word.push((p, end));
                }
            }
        }
        // A pair is kerned by what it's most often adjusted by, seen twice at least (a producer
        // spacing a line out between its letters adjusts pairs at random, and most not at all).
        let mut seen: HashMap<(Vec<u8>, Vec<u8>), HashMap<i64, usize>> = HashMap::new();
        for s in w.shows.iter().filter(|s| s.font == slot.font) {
            for p in s.pieces.windows(2) {
                if let (Kind::Code(a), Kind::Code(b)) = (&p[0].kind, &p[1].kind) {
                    *seen.entry((a.clone(), b.clone())).or_default().entry((p[1].pre * 100.0).round() as i64).or_default() += 1;
                }
            }
        }
        let kerns: HashMap<(Vec<u8>, Vec<u8>), f64> = seen
            .into_iter()
            .filter_map(|(pair, values)| {
                let (v, n) = values.into_iter().max_by_key(|&(v, n)| (n, -v.abs()))?;
                (v != 0 && n >= 2).then_some((pair, v as f64 / 100.0))
            })
            .collect();

        // A glyph's width in its font (thousandths of an em over a thousand).
        let code_of = |b: &[u8]| b.iter().fold(0u32, |a, &x| a << 8 | x as u32);
        let width_in = |info: &FontInfo, b: &[u8]| info.widths.get(&code_of(b)).copied().unwrap_or(info.default) * info.scale;
        let space_code = f.inverse().get(&' ').cloned();
        // Word spacing applies to a one-byte font's code 32 only.
        let tw_applies = space_code.as_ref().is_some_and(|b| !f.info.two_byte && b.as_slice() == [32]);
        // A space's advance (text space) set with character and word spacing `tc` and `tw`.
        let space_at = |tc: f64, tw: f64| space_code.as_ref().map(|b| (width_in(&f.info, b) * size + tc + if tw_applies { tw } else { 0.0 }) * th);
        // A word's glyphs (onto `glyphs`), its advance (text space, character spacing aside) and
        // how many glyphs it has.
        let set = |sources: &mut Sources, glyphs: &mut Vec<(Set, Piece)>, word: &str| -> std::result::Result<(f64, usize), char> {
            let mut width = 0.0;
            let mut count = 0;
            if let Some((pieces, w, c)) = pool.get(word) {
                glyphs.extend(pieces.iter().map(|p| (Set::Own, p.clone())));
                return Ok((*w, *c));
            }
            let mut chain = String::new();
            for ch in word.chars() {
                let cur = glyphs.last().map_or(Set::Own, |g| g.0);
                let (s, kind) = sources.glyph(d, f, ch, cur).ok_or(ch)?;
                let mut pre = 0.0;
                if let (Some((Set::Own, prev)), Set::Own, Kind::Code(b)) = (glyphs.last(), s, &kind)
                    && let Kind::Code(a) = &prev.kind
                {
                    pre = kerns.get(&(a.clone(), b.clone())).copied().unwrap_or(0.0);
                }
                count += 1;
                width += match (&s, &kind) {
                    (Set::Own, Kind::Code(b)) => width_in(&f.info, b) * size * th - pre / 1000.0 * size * th,
                    (Set::Sibling(k), Kind::Code(b)) => width_in(&sources.sibling_faces[*k].info, b) * size * th,
                    (Set::Full, Kind::Code(b)) => sources.full.get(&(code_of(b) as u16)).map_or(0.0, |g| g.1) / 1000.0 * size * th,
                    _ => {
                        chain.push(ch);
                        0.0
                    }
                };
                glyphs.push((s, Piece { ch: ch.to_string(), kind, pre, x: 0.0 }));
            }
            // The chain's glyphs, shaped together.
            for run in chain.split(|c: char| c.is_whitespace()).filter(|r| !r.is_empty()) {
                width += sources.setter.measure(run)? / 1000.0 * size * th;
            }
            Ok((width, count))
        };

        // The old line breaks, where the new text still has them: before the edit, as they were;
        // after it, moved by what it added.
        let (old_text, starts) = joined(&old);
        let prefix = old_text.bytes().zip(text.bytes()).take_while(|(a, b)| a == b).count();
        let suffix = old_text.bytes().rev().zip(text.bytes().rev()).take_while(|(a, b)| a == b).count().min(old_text.len().min(text.len()) - prefix);
        let shift = text.len() as isize - old_text.len() as isize;
        let to_old = |at: usize| -> Option<usize> {
            if at < prefix {
                Some(at)
            } else if at >= text.len() - suffix {
                Some((at as isize - shift) as usize)
            } else {
                None
            }
        };
        let breaks: Vec<usize> = starts[1..]
            .iter()
            .filter_map(|&s| {
                if s <= prefix {
                    Some(s)
                } else if s >= old_text.len() - suffix {
                    Some((s as isize + shift) as usize)
                } else {
                    None
                }
            })
            .collect();
        // Each old word where it was in the old text (the same word drawn on different lines can
        // differ, a producer adjusting its letters to fit each): text the edit kept sets its words as
        // they were there, each its own.
        let mut at_old: HashMap<usize, Drawn> = HashMap::new();
        let mut words_in = order.into_iter();
        let mut pos = 0;
        for token in old_text.split([' ', SOFT]) {
            if !token.is_empty() {
                match words_in.next().and_then(|ways| ways.into_iter().find(|(w, _)| w == token)) {
                    Some((_, m)) => {
                        at_old.insert(pos, m);
                    }
                    None => break,
                }
            }
            pos += token.len() + 1 + usize::from(old_text[pos + token.len()..].starts_with(SOFT));
        }

        // The new text's segments.
        let mut segs: Vec<Seg> = Vec::new();
        let mut impossible = Vec::new();
        let mut from = 0;
        for (at, _) in unicode_linebreak::linebreaks(&text) {
            let piece = &text[from..at];
            let body = piece.trim_end_matches(' ');
            let spaces = piece.len() - body.len();
            let soft = body.ends_with(SOFT);
            let drawn: String = body.chars().filter(|&c| c != SOFT).collect();
            let mut glyphs = Vec::new();
            let (mut width, mut count) = (0.0, 0);
            let mut part_at = from;
            for part in body.split(SOFT) {
                let here = part_at;
                part_at += part.len() + SOFT.len_utf8();
                if part.is_empty() {
                    continue;
                }
                // (Its whole extent kept by the edit: the old word there, as it was there.)
                let kept = to_old(here).zip(to_old(here + part.len() - 1)).filter(|(a, b)| b + 1 - a == part.len()).and_then(|(a, _)| at_old.get(&a)).filter(|m| m.0.iter().map(|p| p.ch.as_str()).collect::<String>() == part);
                if let Some((pieces, x, c)) = kept {
                    glyphs.extend(pieces.iter().map(|p| (Set::Own, p.clone())));
                    (width, count) = (width + x, count + c);
                    continue;
                }
                match set(&mut sources, &mut glyphs, part) {
                    Ok((x, c)) => (width, count) = (width + x, count + c),
                    Err(c) => impossible.push(c),
                }
            }
            let hyphen = if soft {
                let mut g = Vec::new();
                match set(&mut sources, &mut g, "-") {
                    Ok((x, _)) => Some((g, x)),
                    Err(c) => {
                        impossible.push(c);
                        None
                    }
                }
            } else {
                None
            };
            // Of the last glyph's advance (text space), what TeX's microtype hangs: 0.7 of it at most.
            let hang = match glyphs.last() {
                Some((Set::Own, p)) if p.ch.chars().all(|c| past(c, 0.0, 1.0) > 0.0) => match &p.kind {
                    Kind::Code(b) => 0.7 * width_in(&f.info, b) * size * th,
                    Kind::Gap(_) => 0.0,
                },
                _ => 0.0,
            };
            segs.push(Seg { glyphs, width, count, hyphen, spaces, end: at, text: drawn, hang });
            from = at;
        }
        if !impossible.is_empty() {
            return Err(unsettable(&mut impossible));
        }

        // Spacing: the natural word space (the font's space glyph, else the last line's own when
        // it ends short of the margin, else the tightest line's), and the least and most the block's
        // lines are spaced.
        let gaps_of = |k: usize| -> Vec<f64> {
            let l = &old[k];
            let mut g: Vec<(f64, f64)> = l.runs.iter().flat_map(|&i| {
                let s = &w.shows[i];
                (0..s.pieces.len()).filter(|&k| !s.pieces[k].ch.trim().is_empty()).map(move |k| (s.pieces[k].x, s.pieces.get(k + 1).map_or(s.end, |n| n.x)))
            }).collect();
            g.sort_by(|a, b| a.0.total_cmp(&b.0));
            g.windows(2).map(|p| p[1].0 - p[0].1).filter(|&x| x > 0.15 * em).map(|x| x / scale_of(k)).collect()
        };
        let n = old.len();
        let justified = b.align == Some(Align::Justified);
        let rights: Vec<f64> = old.iter().map(|l| l.right).collect();
        let tails: Vec<char> = old.iter().map(|l| l.text.chars().last().unwrap_or(' ')).collect();
        let edge = if justified { margin(&rights[..n - 1], &tails[..n - 1], tol, em).unwrap_or(rights[0]) } else { rights.iter().copied().fold(f64::MIN, f64::max) };
        let ends_short = (old[n - 1].right - edge).abs() > tol;
        // Each line's character and word spacing (its first run's), and how lines spaced out to the
        // margin did it: the spacing the lines but the last differ in.
        let tcs: Vec<f64> = old.iter().map(|l| w.shows[l.runs[0]].tc).collect();
        let tws: Vec<f64> = old.iter().map(|l| w.shows[l.runs[0]].tw).collect();
        let body = n.saturating_sub(1).max(1);
        let differ = |v: &[f64]| v[..body].iter().copied().fold(f64::MIN, f64::max) - v[..body].iter().copied().fold(f64::MAX, f64::min) > 1e-3 * size;
        let fill = if !justified {
            Fill::Adjust
        } else if tw_applies && differ(&tws) {
            Fill::Words
        } else if differ(&tcs) {
            Fill::Chars
        } else {
            Fill::Adjust
        };
        // Natural spacing: the last line's when it ends short (it wasn't spaced out), else the
        // lines' most usual.
        let (tc0, tw0) = if ends_short { (tcs[n - 1], tws[n - 1]) } else { (median(tcs.clone()).unwrap_or(0.0), median(tws.clone()).unwrap_or(0.0)) };
        let (tc_lo, tc_hi) = (tcs[..body].iter().copied().fold(f64::MAX, f64::min).min(tc0), tcs[..body].iter().copied().fold(f64::MIN, f64::max).max(tc0));
        let medians: Vec<f64> = (0..n).filter_map(|k| median(gaps_of(k))).collect();
        let natural = space_at(tc0, tw0).or_else(|| ends_short.then(|| median(gaps_of(n - 1))).flatten()).or_else(|| medians.iter().copied().reduce(f64::min)).unwrap_or(0.3 * size * th);
        let inner = &medians[..medians.len().saturating_sub(1).max(1).min(medians.len())];
        let least = inner.iter().copied().fold(natural, f64::min);
        let most = inner.iter().copied().fold(1.5 * natural, f64::max);

        // Where each line starts and how wide it may be.
        let body_left = old[n.min(2) - 1].left;
        let centre = (old.iter().map(|l| l.left).fold(f64::MAX, f64::min) + edge) / 2.0;
        // Where line `k` starts (page space) and how wide it may be (text space).
        let room = |k: usize| -> (f64, f64) {
            let left = if k < n { old[k].left } else { body_left };
            let width = match b.align {
                Some(Align::Right) | Some(Align::Center) => edge - old.iter().map(|l| l.left).fold(f64::MAX, f64::min),
                _ => edge - left,
            };
            (left, width / scale_of(k))
        };
        // A line's words' advance set with character spacing `tc`, how many glyphs and word spaces
        // it has, and whether it fits `width` with its spaces `space` wide.
        let glyphs_in = |r: &Range<usize>| -> usize { segs[r.clone()].iter().map(|s| s.count).sum::<usize>() + segs[r.end - 1].hyphen.as_ref().map_or(0, |h| h.0.len()) };
        let content = |r: &Range<usize>, tc: f64| -> f64 { segs[r.clone()].iter().map(|s| s.width).sum::<f64>() + segs[r.end - 1].hyphen.as_ref().map_or(0.0, |h| h.1) + tc * th * glyphs_in(r) as f64 };
        let gaps = |r: &Range<usize>| -> usize { segs[r.start..r.end - 1].iter().map(|s| s.spaces.min(1)).sum() };
        // (A line broken at a soft hyphen hangs the hyphen drawn there.)
        let hang = |s: &Seg| s.hyphen.as_ref().map_or(s.hang, |h| 0.7 * h.1);
        let fits_at = |r: &Range<usize>, tc: f64, space: f64, width: f64| content(r, tc) + gaps(r) as f64 * space <= width + tol / scale_of(0) + hang(&segs[r.end - 1]);
        // Fits spaced as tightly as the block's lines are: their least word space, or (spaced out
        // between letters) their least character spacing.
        // Line `k`'s own spacing, but what it was spread to the margin by (the old line's, where
        // there was one; else natural).
        let own = |k: usize| -> (f64, f64) {
            match (k < n, fill) {
                (false, _) => (tc0, tw0),
                (true, Fill::Words) => (tcs[k], tw0),
                (true, Fill::Chars) => (tc0, tws[k]),
                (true, Fill::Adjust) => (tcs[k], tws[k]),
            }
        };
        let natural_at = |k: usize| space_at(own(k).0, own(k).1).unwrap_or(natural);
        let fits = |r: &Range<usize>, k: usize, width: f64| match fill {
            Fill::Chars => fits_at(r, tc_lo, space_at(tc_lo, own(k).1).unwrap_or(natural), width),
            _ if justified => fits_at(r, own(k).0, least, width),
            _ => fits_at(r, own(k).0, natural_at(k), width),
        };
        // The character spacing that brings line `k` to `width` with natural word spaces.
        let tc_for = |r: &Range<usize>, k: usize, width: f64| (width - content(r, 0.0) - gaps(r) as f64 * space_at(0.0, own(k).1).unwrap_or(natural)) / (th * (glyphs_in(r) + gaps(r)) as f64);

        // One line at a time.
        let mut new: Vec<New> = Vec::new();
        let mut i = 0;
        while i < segs.len() {
            let k = new.len();
            let (left, width) = room(k);
            let mut j = i + 1;
            while j < segs.len() && fits(&(i..j + 1), k, width) {
                j += 1;
            }
            // Where this line broke, if the text still breaks there: kept while it fits, and (a
            // justified line) isn't spaced wider than the block's widest, or (ragged) the next word
            // still wouldn't fit.
            let start = if i == 0 { 0 } else { segs[i - 1].end };
            if let Some(o) = breaks.iter().find(|&&x| x > start).and_then(|&x| segs.iter().position(|s| s.end == x)).map(|o| o + 1)
                && o > i
                && fits(&(i..o), k, width)
            {
                let r = i..o;
                let keep = if o == segs.len() {
                    true
                } else if fill == Fill::Chars {
                    tc_for(&r, k, width) <= tc_hi + 0.02 * size
                } else if justified {
                    gaps(&r) > 0 && (width - content(&r, own(k).0)) / gaps(&r) as f64 <= most
                } else {
                    !fits(&(i..o + 1), k, width)
                };
                if keep {
                    j = o;
                }
            }
            let r = i..j;
            let last = j == segs.len();
            let spread = justified && (gaps(&r) > 0 || fill == Fill::Chars) && (!last || !ends_short);
            // The line's spacing: natural, or spread to the margin the producer's way.
            let (tc, tw) = own(k);
            let (tc, tw, space) = match fill {
                _ if !spread => (tc, tw, natural_at(k)),
                Fill::Chars => {
                    let tc = tc_for(&r, k, width).max(tc_lo);
                    (tc, tw, space_at(tc, tw).unwrap_or(natural))
                }
                Fill::Words => {
                    let space = ((width - content(&r, tc)) / gaps(&r) as f64).max(least);
                    (tc, space / th - space_at(tc, 0.0).unwrap_or(0.0) / th, space)
                }
                Fill::Adjust => (tc, tw, ((width - content(&r, tc)) / gaps(&r) as f64).max(least)),
            };
            let set_width = (content(&r, tc) + gaps(&r) as f64 * space) * scale_of(k);
            let x = match b.align {
                Some(Align::Right) => edge - set_width,
                Some(Align::Center) => centre - set_width / 2.0,
                _ => left,
            };
            new.push(New { segs: r, x, space, tc, tw });
            i = j;
        }
        if new.len() > n {
            // The lines it grows by go below its last, into blank space.
            let extra = (new.len() - n) as f64 * b.leading;
            let r = w.shows[old[n - 1].runs[0]].rect;
            let band = [body_left, r[3], edge, r[3] + extra];
            if !super::super::verify::blank(d, page, band)? {
                return Err(invalid("It doesn't fit: the paragraph would run into what's below it."));
            }
        }

        // Each new line's text as it reads, and whether it's the old line of its number.
        let drawn = |l: &New| -> String {
            let mut s = String::new();
            for (q, seg) in segs[l.segs.clone()].iter().enumerate() {
                s.push_str(&seg.text);
                if l.segs.start + q + 1 < l.segs.end && seg.spaces > 0 {
                    s.push(' ');
                }
            }
            if segs[l.segs.end - 1].hyphen.is_some() {
                s.push('-');
            }
            s
        };
        let last_new = new.len() - 1;
        let same = |k: usize| k < n && k < new.len() && drawn(&new[k]) == old[k].text && (k == last_new) == (k == n - 1) && (new[k].x - old[k].left).abs() <= 0.01;
        // Set from the first line that isn't the old one to the last; up to where the rest are.
        let total = n.max(new.len());
        let first = (0..total).find(|&k| !same(k)).unwrap_or(total);
        let stop = (first + 1..total).find(|&k| (k..total).all(same)).unwrap_or(total);

        let mut edits: Vec<(Range<usize>, Vec<Operation>)> = Vec::new();
        let mut expect = Vec::new();
        let mut area = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut grow = |r: [f64; 4]| area = [area[0].min(r[0]), area[1].min(r[1]), area[2].max(r[2]), area[3].max(r[3])];
        let ascent = f.info.ascent * em;
        let descent = f.info.descent * em;
        for k in first..stop {
            if k < n {
                for &ri in &old[k].runs {
                    grow(w.shows[ri].rect);
                }
            }
            let Some(l) = new.get(k) else {
                // The paragraph's shorter: the old line goes.
                expect.push((old[k].baseline, String::new()));
                for &ri in &old[k].runs {
                    let op = w.shows[ri].op;
                    edits.push((op..op + 1, Vec::new()));
                }
                continue;
            };
            let baseline = if k < n { old[k].baseline } else { old[n - 1].baseline + (k + 1 - n) as f64 * b.leading };
            let width = (content(&l.segs, l.tc) + gaps(&l.segs) as f64 * l.space) * scale_of(k);
            grow([l.x, baseline - ascent, l.x + width, baseline - descent]);
            expect.push((baseline, drawn(l)));
            // The line's glyphs: segment by segment, the space between words as wide as the line's
            // spacing wants (a TJ adjustment after the space glyph, or the word space itself).
            let mut pieces: Vec<(Set, Piece)> = Vec::new();
            for (q, seg) in segs[l.segs.clone()].iter().enumerate() {
                pieces.extend(seg.glyphs.iter().cloned());
                let at_end = l.segs.start + q + 1 == l.segs.end;
                if at_end {
                    if let Some((h, _)) = &seg.hyphen {
                        pieces.extend(h.iter().cloned());
                    }
                } else if seg.spaces > 0 {
                    let gap = l.space;
                    match &space_code {
                        Some(code) => {
                            let adv = space_at(l.tc, l.tw).unwrap_or(0.0);
                            pieces.push((Set::Own, Piece { ch: " ".into(), kind: Kind::Code(code.clone()), pre: 0.0, x: 0.0 }));
                            let extra = gap - adv;
                            if extra.abs() > 1e-6 {
                                pieces.push((Set::Own, Piece { ch: String::new(), kind: Kind::Gap(-extra * 1000.0 / (size * th)), pre: 0.0, x: 0.0 }));
                            }
                        }
                        None => pieces.push((Set::Own, Piece { ch: " ".into(), kind: Kind::Gap(-gap * 1000.0 / (size * th)), pre: 0.0, x: 0.0 })),
                    }
                }
            }
            let mut line_segs: Vec<(Set, Vec<Piece>)> = Vec::new();
            for (s, p) in pieces {
                match line_segs.last_mut() {
                    Some((x, v)) if *x == s => v.push(p),
                    _ => line_segs.push((s, vec![p])),
                }
            }
            let at = if k < n { &w.shows[old[k].runs[0]] } else { &w.shows[*old[n - 1].runs.iter().max_by_key(|&&i| w.shows[i].op).unwrap_or(&old[n - 1].runs[0])] };
            let mut ops = Vec::new();
            // Moved from where the operator would draw it: there and back, by its line's matrix.
            let origin = at.line * Point::ZERO;
            let (dx, dy) = (l.x - if k < n { at.start } else { origin.x }, if k < n { 0.0 } else { baseline - (origin.y) });
            let moved = dx.abs() > 0.01 || dy.abs() > 0.01;
            let back = |dx: f64, dy: f64| -> Option<(f64, f64)> {
                let m = at.line.as_coeffs();
                let det = m[0] * m[3] - m[1] * m[2];
                (det.abs() > 1e-12).then(|| ((m[3] * dx - m[2] * dy) / det, (m[0] * dy - m[1] * dx) / det))
            };
            let td = if moved {
                // From the line's own start (Td sets the text matrix to the line matrix moved).
                let (ox, oy) = if k < n { (l.x - origin.x, 0.0) } else { (dx, dy) };
                back(ox, oy)
            } else {
                None
            };
            if let Some((tx, ty)) = td {
                ops.push(Operation::new("Td", vec![super::super::real(tx), super::super::real(ty)]));
            }
            let op = if k < n { w.ops[at.op].clone() } else { Operation::new("TJ", vec![]) };
            // Set with the line's own character and word spacing, the operator's put back after.
            let (mut set, mut reset) = (Vec::new(), Vec::new());
            if (l.tc - at.tc).abs() > 1e-6 {
                set.push(Operation::new("Tc", vec![super::super::real(l.tc)]));
                reset.push(Operation::new("Tc", vec![super::super::real(at.tc)]));
            }
            if tw_applies && (l.tw - at.tw).abs() > 1e-6 {
                set.push(Operation::new("Tw", vec![super::super::real(l.tw)]));
                reset.push(Operation::new("Tw", vec![super::super::real(at.tw)]));
            }
            ops.extend(sources.emit(at, &op, &line_segs, 0.0, &set, &reset)?);
            if let Some((tx, ty)) = td {
                ops.push(Operation::new("Td", vec![super::super::real(-tx), super::super::real(-ty)]));
            }
            if k < n {
                edits.push((at.op..at.op + 1, ops));
                for &ri in &old[k].runs[1..] {
                    let op = w.shows[ri].op;
                    edits.push((op..op + 1, Vec::new()));
                }
            } else {
                let after = at.op + 1;
                match edits.iter_mut().find(|(r, o)| r.start == after && r.end == after && !o.is_empty()) {
                    Some((_, o)) => o.extend(ops),
                    None => edits.push((after..after, ops)),
                }
            }
        }
        edits.sort_by_key(|(r, _)| (r.start, r.end));
        ((w.content, w.spans, w.parts), w.pid, sources.taken(), edits, expect, area)
    };
    // Nothing to set (the text as it was): nothing written.
    if edits.is_empty() {
        return Ok(Done { setting: taken.setting, expect, area });
    }
    let setting = write_set(d, content, pid, taken, edits)?;
    Ok(Done { setting, expect, area })
}

/// [`edit_block`]'s check: the block's new lines read as `expect` says (each line's baseline and
/// text), in glyphs their fonts draw, the page's marked content as it was, and nothing changed
/// outside `area` (padded a quarter of a line up and down and half of one each side).
fn check_block(before: &EditDoc, after: &EditDoc, page: usize, expect: &[(f64, String)], area: [f64; 4]) -> Result<()> {
    let undone = |why: String| Error::new(ErrorKind::Unsupported, format!("the edit was undone: {why}"));
    let (ca, cb) = (FontCache::new(), FontCache::new());
    let (mut fa, mut fb) = (HashMap::new(), HashMap::new());
    let wa = walk(before, page, &ca, &mut fa)?;
    let wb = walk(after, page, &cb, &mut fb)?;
    let h = area[3] - area[1];
    let kept: HashSet<(Vec<u8>, Vec<u8>)> = wa.shows.iter().flat_map(|s| s.pieces.iter().filter_map(|p| if let Kind::Code(b) = &p.kind { Some((s.font.clone(), b.clone())) } else { None })).collect();
    for (baseline, line) in expect {
        let on: Vec<&Show> = wb
            .shows
            .iter()
            // (Runs of spaces alone draw nothing: a word processor's empty line where the
            // paragraph grows into.)
            .filter(|s| s.pieces.iter().any(|p| !p.ch.trim().is_empty()))
            .filter(|s| s.glyphs.first().is_some_and(|g| ((g.1 * Point::ZERO).y - baseline).abs() < 0.5) && s.rect[0] < area[2] && s.rect[2] > area[0])
            .collect();
        let mut pieces: Vec<&Piece> = on.iter().flat_map(|s| s.pieces.iter()).collect();
        pieces.sort_by(|a, b| a.x.total_cmp(&b.x));
        let read: String = pieces.iter().map(|p| p.ch.as_str()).collect();
        if spaced(read.trim()) != spaced(line) {
            return Err(undone(format!("a line would read “{}”, not “{line}”", read.trim())));
        }
        for s in &on {
            let f = &fb[&s.font];
            for p in &s.pieces {
                let Kind::Code(b) = &p.kind else { continue };
                let code = b.iter().fold(0u32, |a, &x| a << 8 | x as u32);
                if !kept.contains(&(s.font.clone(), b.clone())) && !f.draws(code, p.ch.chars().next().unwrap_or(' ')) {
                    return Err(undone(format!("“{}” would be drawn as nothing", p.ch)));
                }
            }
        }
    }
    if super::super::verify::structure(&wa.ops) != super::super::verify::structure(&wb.ops) {
        return Err(undone("the page's marked content (what its tags point at) would change".into()));
    }
    let lh = expect.windows(2).map(|p| p[1].0 - p[0].0).next().unwrap_or(h).abs().max(1.0);
    let pad = [area[0] - lh / 2.0, area[1] - lh / 4.0, area[2] + lh / 2.0, area[3] + lh / 4.0];
    if let Some(px) = super::super::verify::changed_outside(before, after, page, pad)?
        && px > 0
    {
        return Err(undone(format!("it would change the page outside the paragraph ({px} pixels)")));
    }
    Ok(())
}
