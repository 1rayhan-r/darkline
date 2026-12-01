//! Page text being edited ([`Editing`]): the page walked once when editing starts, so each
//! keystroke's preview sets only the edited text, as the edit will (the same setting, drawn
//! straight from it: no copy of the document, nothing written, nothing walked again).

use super::block::Prep;
use super::*;

/// A run or a block of page text being edited, worked out once.
pub struct Editing {
    doc: EditDoc,
    page: usize,
    scale: f64,
    what: What,
}

enum What {
    /// A run (as the walk found it), its font's resource entry and dictionary.
    Run { show: Box<Show>, entry: Obj, dict: Option<Dict> },
    Block(Box<Prep>),
}

impl Editing {
    /// Run `index` of page `page` of `d`, its previews drawn for a screen at `scale` device pixels
    /// per point. Refused, with the reason, where the run can't be edited.
    pub fn run(d: &EditDoc, page: usize, index: usize, scale: f64) -> Result<Editing> {
        let cache = FontCache::new();
        let mut faces = HashMap::new();
        let w = walk(d, page, &cache, &mut faces)?;
        let s = w.shows.get(index).ok_or_else(|| invalid("there's no such text on the page"))?;
        if let Some(b) = &s.blocked {
            return Err(invalid(b.clone()));
        }
        if !w.complete {
            return Err(invalid("This page's content can't be read to its end, so its text can't be changed without losing what follows."));
        }
        let entry = w.fonts.get(&s.font).cloned().unwrap_or(Obj::Null);
        let dict = d.resolve(&entry).as_dict().cloned();
        Ok(Editing { doc: d.clone(), page, scale, what: What::Run { show: Box::new(s.clone()), entry, dict } })
    }

    /// Block `lines` (its lines' boxes, [`super::blocks`]) of page `page` of `d` as a paragraph,
    /// its previews drawn for a screen at `scale`. Refused, with the reason, where it can't be
    /// edited as one.
    pub fn block(d: &EditDoc, page: usize, lines: &[[f64; 4]], scale: f64) -> Result<Editing> {
        Ok(Editing { doc: d.clone(), page, scale, what: What::Block(Box::new(Prep::open(d, page, lines)?)) })
    }

    /// The text editing starts from (a paragraph's as [`super::block_text`] gives it).
    pub fn text(&self) -> String {
        match &self.what {
            What::Run { show, .. } => show.pieces.iter().map(|p| p.ch.as_str()).collect(),
            What::Block(p) => p.text().to_string(),
        }
    }

    /// The edited text drawn as an edit to `text` would draw it (looking as far as `search` goes for
    /// what its font lacks); refused, with the reason, as the edit would be.
    pub fn preview(&mut self, text: &str, search: Search) -> Result<Preview> {
        let (d, page, scale) = (&self.doc, self.page, self.scale);
        match &mut self.what {
            What::Block(p) => super::block::preview(p, d, page, text, scale, search),
            What::Run { show, entry, dict } => {
                let s: &Show = show;
                let cache = FontCache::new();
                let f = Face::load(d, &cache, entry);
                let kept = ends(s, text);
                let mut sources = Sources::new(d, page, &cache, dict.clone(), word_gap(s), &f, text, &text[kept.1..kept.3], search);
                let segs = run_segs(d, &f, &mut sources, s, text, kept)?;
                let y = (s.line * Point::new(0.0, s.rise)).y;
                let pen = Pen::of(s, s.start, y);
                let hinting = hayro_font::HintingCache::new();
                let (mut glyphs, mut at) = (Vec::new(), Vec::new());
                let end = place(&pen, &segs, &f, &mut sources, scale, &hinting, &mut glyphs, &mut at)?;
                let drawn: Vec<(char, f64, f64)> = at.into_iter().map(|(c, x)| (c, x, y)).collect();
                let (carets, baselines) = carets(text, &drawn, (end, y));
                let em = s.page_size;
                let rect = [s.start.min(end), y - f.info.ascent * em, s.start.max(end), y - f.info.descent * em];
                Ok(Preview { glyphs, colors: Vec::new(), carets, baselines, rect, color: s.color, setting: sources.setting })
            }
        }
    }
}
