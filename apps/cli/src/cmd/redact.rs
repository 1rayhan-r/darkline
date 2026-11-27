//! `redact` (experimental): remove text, image pixels and annotations under areas or search
//! matches, draw boxes over them, then prove it by extracting the text again.

use crate::Global;
use crate::cmd::edit::{open, save_doc};
use crate::cmd::search::{build_regex, page_string};
use crate::input::{Input, parse_pages};
use crate::out::{Fail, par_map};
use crate::write::{WriteOpts, WriteReport, report};
use clap::Args;
use reader_core::{Rect, SearchOptions};
use reader_ops::edit::{self, RedactImage};
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

#[derive(Args, Debug)]
pub struct RedactArgs {
    /// The PDF.
    pub file: String,
    /// An area to redact: `PAGE:x,y,w,h` in points from the displayed top-left; repeat.
    #[arg(long, value_name = "PAGE:X,Y,W,H")]
    pub area: Vec<String>,
    /// Redact every occurrence of this text (case-insensitive, whitespace-flexible); repeat.
    #[arg(long, value_name = "TEXT")]
    pub text: Vec<String>,
    /// Redact every match of this regular expression (e.g. `\d{3}-\d{2}-\d{4}`); repeat.
    #[arg(long, value_name = "REGEX")]
    pub regex: Vec<String>,
    /// Pages to search for --text and --regex (default all).
    #[arg(short, long, default_value = "all")]
    pub pages: String,
    /// Box colour drawn over each area: a name, #rrggbb, or `none`.
    #[arg(long, default_value = "black")]
    pub fill: String,
    /// Write the result even when re-extraction still finds text in an area.
    #[arg(long)]
    pub allow_incomplete: bool,
    #[arg(long, env = "READER_PDF_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,
    #[command(flatten)]
    pub write: WriteOpts,
}

fn parse_area(s: &str, n: usize) -> Result<(usize, [f64; 4]), Fail> {
    let bad = || Fail::usage(format!("--area `{s}` is not PAGE:x,y,w,h"));
    let (p, r) = s.split_once(':').ok_or_else(bad)?;
    let page = parse_pages(p, n, false)?;
    let v: Vec<f64> = r.split(',').map(|x| x.trim().parse::<f64>()).collect::<Result<_, _>>().map_err(|_| bad())?;
    match (&page[..], &v[..]) {
        (&[p], &[x, y, w, h]) if w > 0.0 && h > 0.0 => Ok((p, [x, y, x + w, y + h])),
        _ => Err(bad()),
    }
}

fn inside(areas: &[[f64; 4]], r: &Rect) -> bool {
    let c = r.center();
    areas.iter().any(|a| (c.x as f64) >= a[0] && (c.x as f64) <= a[2] && (c.y as f64) >= a[1] && (c.y as f64) <= a[3])
}

pub fn run(a: &RedactArgs, g: &Global) -> Result<(), Fail> {
    if a.area.is_empty() && a.text.is_empty() && a.regex.is_empty() {
        return Err(Fail::usage("say what to redact: --area PAGE:x,y,w,h, --text TEXT or --regex PATTERN"));
    }
    let input = Input::open(&a.file, a.password.as_deref())?;
    let doc = input.doc()?;
    let n = doc.page_count();
    let mut areas: BTreeMap<usize, Vec<[f64; 4]>> = BTreeMap::new();
    for s in &a.area {
        let (p, r) = parse_area(s, n)?;
        areas.entry(p).or_default().push(r);
    }
    let regexes = a.regex.iter().map(|r| build_regex(r, false, false, false)).collect::<Result<Vec<_>, _>>()?;
    let mut matches = 0usize;
    if !a.text.is_empty() || !regexes.is_empty() {
        let pages = parse_pages(&a.pages, n, false)?;
        let found = par_map(&pages, g.threads, |&p| -> Result<Vec<Rect>, Fail> {
            let tp = doc.text_page(p)?;
            let mut rects = Vec::new();
            for t in &a.text {
                for h in tp.find(t, SearchOptions::default()) {
                    rects.extend(tp.range_rects(h.start..h.end));
                }
            }
            if !regexes.is_empty() {
                let (s, map) = page_string(&tp);
                for re in &regexes {
                    for m in re.find_iter(&s).filter(|m| !m.is_empty()) {
                        rects.extend(tp.range_rects(map[m.start()]..map[m.end() - 1] + 1));
                    }
                }
            }
            Ok(rects)
        });
        for (&p, r) in pages.iter().zip(found) {
            let r = r?;
            matches += r.len();
            for x in r {
                areas.entry(p).or_default().push([x.x0 as f64 - 0.5, x.y0 as f64 - 0.5, x.x1 as f64 + 0.5, x.y1 as f64 + 0.5]);
            }
        }
    }
    let areas: Vec<(usize, Vec<[f64; 4]>)> = areas.into_iter().collect();
    // Images drawn under an area: their pixels get painted over.
    let mut images = Vec::new();
    if !areas.is_empty() {
        let insp = input.inspector()?;
        let none = Mutex::new(HashSet::new());
        let mut wanted: BTreeMap<String, [[f64; 2]; 4]> = BTreeMap::new();
        for (p, rects) in &areas {
            for pl in insp.page_images(*p, None, &none)?.placements {
                let b = pl.bbox.map(|v| v as f64);
                if rects.iter().any(|r| b[0] < r[2] && b[2] > r[0] && b[1] < r[3] && b[3] > r[1]) && !pl.image.starts_with("inline") {
                    wanted.insert(pl.image.clone(), pl.quad.map(|q| [q[0] as f64, q[1] as f64]));
                }
            }
        }
        if !wanted.is_empty() {
            let all: Vec<usize> = areas.iter().map(|(p, _)| *p).collect();
            let skip_set: HashSet<String> = HashSet::new();
            let skip = Mutex::new(skip_set);
            for p in all {
                let r = insp.page_images(p, Some(reader_ops::inspect::ExtractMode::Decoded), &skip)?;
                for (id, px) in r.pixels {
                    let (Some(quad), reader_ops::inspect::PixelData::Raw { width, height, channels, data }) = (wanted.get(&id), px) else { continue };
                    let Some((on, og)) = id.split_once(' ') else { continue };
                    let (Ok(on), Ok(og)) = (on.parse::<u32>(), og.parse::<u16>()) else { continue };
                    images.push(RedactImage { image: reader_ops::pdf::Ref { src: 0, num: on, gn: og }, width, height, channels, data, quad: *quad });
                }
            }
        }
    }
    let mut doc = open(&input, a.password.as_deref())?;
    let fill = if a.fill.eq_ignore_ascii_case("none") {
        None
    } else {
        let c = crate::cmd::render::parse_color(&a.fill)?;
        Some([c[0] as f64 / 255.0, c[1] as f64 / 255.0, c[2] as f64 / 255.0])
    };
    let rep = match doc.apply(edit::Op::Redact { areas: areas.clone(), images, fill }).map_err(Fail::from)? {
        edit::OpResult::Redacted(r) => r,
        _ => Default::default(),
    };
    // Written to a temporary file beside the target, checked, then moved into place.
    let out = a.write.target(&a.file, std::slice::from_ref(&a.file))?;
    let dir = if out == "-" { std::env::temp_dir() } else { std::path::Path::new(&out).parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf()).unwrap_or_else(|| ".".into()) };
    let tmp = dir.join(format!(".redact-{}-{}.pdf", std::process::id(), n));
    let tmp_s = tmp.to_string_lossy().into_owned();
    let _cleanup = TmpFile(tmp.clone());
    let mut w = a.write.clone();
    w.dry_run = false;
    w.in_place = false;
    let mut written = save_doc(&doc, &tmp_s, false, &w, edit::SaveOptions::default(), n)?;
    let pages = written.pages;
    // Proof: no character of the result has its centre in an area, and the searches find nothing.
    let check = reader_core::Document::open(&tmp).map_err(Fail::from)?;
    let mut leftover = 0usize;
    let mut left_text = String::new();
    for (p, rects) in &areas {
        let tp = check.text_page(*p)?;
        for c in tp.chars.iter().filter(|c| !c.synthetic && !c.c.is_whitespace()) {
            if inside(rects, &c.quad.bbox()) {
                leftover += 1;
                if left_text.len() < 80 {
                    left_text.push(c.c);
                }
            }
        }
    }
    let mut remaining = 0usize;
    let searched = if a.text.is_empty() && regexes.is_empty() { vec![] } else { parse_pages(&a.pages, check.page_count(), false)? };
    for p in searched {
        let tp = check.text_page(p)?;
        for t in &a.text {
            remaining += tp.find(t, SearchOptions::default()).len();
        }
        let (s, _) = page_string(&tp);
        for re in &regexes {
            remaining += re.find_iter(&s).filter(|m| !m.is_empty()).count();
        }
    }
    let verified = leftover == 0 && remaining == 0;
    if !verified && !a.allow_incomplete {
        return Err(Fail::new("redaction_incomplete", 6, format!("after redaction, {leftover} characters remain in the areas ({left_text:?}) and {remaining} matches remain; nothing was written")).hint("the text may be drawn in a way the redactor can't rewrite yet; --allow-incomplete writes the result anyway (boxes drawn), or rasterise those pages"));
    }
    drop(check);
    if !a.write.dry_run {
        if out == "-" {
            crate::out::emit(&std::fs::read(&tmp).map_err(|e| Fail::io(e.to_string()))?)?;
        } else {
            if let Ok(meta) = std::fs::metadata(&out) {
                let _ = std::fs::set_permissions(&tmp, meta.permissions());
            }
            std::fs::rename(&tmp, &out).map_err(|e| Fail::io(format!("{out}: {e}")))?;
        }
    }
    written.path = out;
    written.pages = pages;
    let mut wr = WriteReport::new("redact", vec![a.file.clone()], a.write.dry_run);
    wr.outputs.push(written);
    wr.details = serde_json::json!({
        "experimental": true,
        "matches": matches,
        "areas": areas.iter().map(|(p, r)| serde_json::json!({"page": p + 1, "rects": r.iter().map(|x| x.map(|v| (v * 100.0).round() / 100.0)).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        "removed": rep,
        "verification": {"verified": verified, "characters_left_in_areas": leftover, "matches_left": remaining},
    });
    wr.warnings.push("redact is experimental: check the result before sharing it; vector graphics under the boxes are covered, not removed".into());
    if !verified {
        wr.warnings.push(format!("{leftover} characters remain in the areas and {remaining} matches remain"));
    }
    report(wr, g.json)
}

/// Removes a temporary file when dropped (if it is still there).
struct TmpFile(std::path::PathBuf);
impl Drop for TmpFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
