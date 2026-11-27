//! Writing commands: split, merge, pages, rotate, crop, compress, optimize, decrypt, encrypt,
//! metadata, images-to-pdf. PDF work lives in reader-ops; this is arguments, safety (never over
//! an input without --in-place, atomic writes, --dry-run) and reports.

use crate::Global;
use crate::input::{Input, expand, parse_pages};
use crate::out::{Fail, line, par_map, print_json, schema};
use crate::write::{WriteOpts, WriteReport, Written, check_not_input, report, verify, write_file};
use clap::{Args, ValueEnum};
use reader_ops::lopdf::{self, Document};
use reader_ops::edit::{self, AssembleOptions, OutlineMode, Pick, SaveOptions};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// Flags of commands that rewrite their inputs one by one.
#[derive(Args, Clone, Debug)]
pub struct EditFiles {
    /// PDF files (several need --in-place or {stem} in -o).
    #[arg(required = true, num_args = 1.., value_name = "FILE")]
    pub files: Vec<String>,
    /// Password of encrypted inputs (the output is not encrypted).
    #[arg(long, env = "READER_PDF_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,
    #[command(flatten)]
    pub write: WriteOpts,
}

pub fn stem(name: &str) -> String {
    if name == "-" {
        return "stdin".into();
    }
    std::path::Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "doc".into())
}

pub fn load(input: &Input, password: Option<&str>) -> Result<Document, Fail> {
    edit::load(input.bytes.as_ref().as_ref(), password).map_err(|e| Fail::from(e).file(&input.name))
}

pub fn save(doc: &mut Document, object_streams: bool) -> Result<Vec<u8>, Fail> {
    edit::save(doc, SaveOptions { object_streams, compress_streams: false, best: false }).map_err(Fail::from)
}

/// Where one input's result goes.
fn target(w: &WriteOpts, name: &str, all: &[String], many: bool) -> Result<String, Fail> {
    if w.in_place {
        return w.target(name, all);
    }
    let out = w.output.clone().ok_or_else(|| Fail::usage("say where to write: -o OUT.pdf (or -o - for stdout, or --in-place)"))?;
    if many && !out.contains("{stem}") {
        return Err(Fail::usage("several inputs need {stem} in -o (e.g. -o 'out/{stem}.pdf') or --in-place"));
    }
    let out = out.replace("{stem}", &stem(name));
    check_not_input(&out, all)?;
    Ok(out)
}

/// Rewrite each input with `f`, which edits the loaded document and returns details and warnings.
pub fn edit_each(
    command: &str,
    e: &EditFiles,
    g: &Global,
    object_streams: bool,
    mut f: impl FnMut(&Input, &mut Document) -> Result<(serde_json::Value, Vec<String>), Fail>,
) -> Result<(), Fail> {
    let files = expand(&e.files)?;
    let many = files.len() > 1;
    let mut fails = crate::out::Failures::default();
    for name in &files {
        let r = (|| -> Result<(), Fail> {
            let input = Input::open(name, e.password.as_deref())?;
            let mut doc = load(&input, e.password.as_deref())?;
            let was_encrypted = doc.encryption_state.is_some();
            let (details, mut warnings) = f(&input, &mut doc)?;
            let encrypted_now = doc.is_encrypted();
            let bytes = save(&mut doc, object_streams && !encrypted_now)?;
            let pages = verify(&bytes, Some(doc.get_pages().len()), None).or_else(|e| if encrypted_now { Ok(doc.get_pages().len()) } else { Err(e) })?;
            if was_encrypted && command != "decrypt" && !encrypted_now {
                warnings.push("the input was encrypted; the output is not (use `encrypt` to protect it again)".into());
            }
            let out = target(&e.write, name, &files, many)?;
            if !e.write.dry_run {
                write_file(&out, &bytes)?;
            }
            let mut rep = WriteReport::new(command, vec![name.clone()], e.write.dry_run);
            rep.outputs.push(Written { path: out, bytes: bytes.len() as u64, pages, source_pages: None });
            rep.details = details;
            rep.warnings = warnings;
            report(rep, g.json)
        })();
        if let Err(err) = r {
            if !many {
                return Err(err);
            }
            fails.add(err.file(name), g.json);
        }
    }
    fails.finish()
}

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq)]
pub enum OutlineArg {
    /// Keep outline entries that point at kept pages.
    Keep,
    /// One entry per input file holding its outline (merge).
    Files,
    /// No outline.
    None,
}

fn outline_mode(o: OutlineArg, names: Vec<String>) -> OutlineMode {
    match o {
        OutlineArg::Keep => OutlineMode::Keep,
        OutlineArg::Files => OutlineMode::Files(names),
        OutlineArg::None => OutlineMode::None,
    }
}

/// Assemble, save, check and write one output.
fn write_assembled(sources: &[&Document], picks: &[Pick], o: &AssembleOptions, out: &str, dry: bool) -> Result<(Written, Vec<String>), Fail> {
    let (mut doc, warnings) = edit::assemble(sources, picks, o).map_err(Fail::from)?;
    let bytes = save(&mut doc, true)?;
    let pages = verify(&bytes, Some(picks.len()), None)?;
    if !dry {
        write_file(out, &bytes)?;
    }
    Ok((Written { path: out.to_string(), bytes: bytes.len() as u64, pages, source_pages: Some(picks.iter().map(|p| p.page + 1).collect()) }, warnings))
}

// ---- split ----

#[derive(Args, Debug)]
pub struct SplitArgs {
    /// The PDF to split.
    pub file: String,
    /// A new file every N pages (default 1: one file per page).
    #[arg(long, conflicts_with_all = ["at", "ranges"])]
    pub every: Option<usize>,
    /// Start a new file at each of these pages (`5,10` gives 1-4, 5-9, 10-end).
    #[arg(long, value_name = "PAGES", conflicts_with = "ranges")]
    pub at: Option<String>,
    /// One file per range, separated by `;` (`1-3;4,6;7-`); pages not named are left out.
    #[arg(long, value_name = "RANGES")]
    pub ranges: Option<String>,
    /// Output path pattern: `{n}` part number (zero-padded), `{start}`, `{end}`, `{stem}`.
    #[arg(short, long, default_value = "{stem}-{n}.pdf")]
    pub output: String,
    /// What happens to the outline in each part.
    #[arg(long, value_enum, default_value_t = OutlineArg::Keep)]
    pub outline: OutlineArg,
    #[arg(long, env = "READER_PDF_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,
    /// Report the parts without writing them.
    #[arg(long)]
    pub dry_run: bool,
}

pub fn split(a: &SplitArgs, g: &Global) -> Result<(), Fail> {
    let input = Input::open(&a.file, a.password.as_deref())?;
    let doc = load(&input, a.password.as_deref())?;
    let n = doc.get_pages().len();
    let parts: Vec<Vec<usize>> = if let Some(r) = &a.ranges {
        r.split(';').map(str::trim).filter(|s| !s.is_empty()).map(|s| parse_pages(s, n, true)).collect::<Result<_, _>>()?
    } else if let Some(at) = &a.at {
        let mut cuts = parse_pages(at, n, false)?;
        cuts.retain(|&c| c > 0);
        cuts.sort();
        cuts.dedup();
        let mut bounds = vec![0];
        bounds.extend(cuts);
        bounds.push(n);
        bounds.windows(2).map(|w| (w[0]..w[1]).collect()).collect()
    } else {
        let every = a.every.unwrap_or(1).max(1);
        (0..n).collect::<Vec<_>>().chunks(every).map(|c| c.to_vec()).collect()
    };
    if parts.len() > 1 && !a.output.contains("{n}") && !a.output.contains("{start}") {
        return Err(Fail::usage("several parts need {n} or {start} in -o"));
    }
    let width = parts.len().to_string().len();
    let o = AssembleOptions { outline: outline_mode(a.outline, vec![]), ..Default::default() };
    let jobs: Vec<(usize, &Vec<usize>)> = parts.iter().enumerate().collect();
    let outs: Vec<String> = jobs
        .iter()
        .map(|(i, p)| {
            a.output
                .replace("{n}", &format!("{:0width$}", i + 1))
                .replace("{start}", &(p.first().map_or(0, |x| x + 1)).to_string())
                .replace("{end}", &(p.last().map_or(0, |x| x + 1)).to_string())
                .replace("{stem}", &stem(&a.file))
        })
        .collect();
    for o in &outs {
        check_not_input(o, std::slice::from_ref(&a.file))?;
    }
    let results = par_map(&jobs, g.threads, |(i, p)| {
        let picks: Vec<Pick> = p.iter().map(|&page| Pick { source: 0, page, rotate: 0 }).collect();
        write_assembled(&[&doc], &picks, &o, &outs[*i], a.dry_run)
    });
    let mut rep = WriteReport::new("split", vec![a.file.clone()], a.dry_run);
    let mut warn = HashSet::new();
    for r in results {
        let (w, ws) = r?;
        rep.outputs.push(w);
        warn.extend(ws);
    }
    rep.warnings = warn.into_iter().collect();
    rep.warnings.sort();
    report(rep, g.json)
}

// ---- merge ----

#[derive(Args, Debug)]
pub struct MergeArgs {
    /// Inputs in order; `file.pdf:RANGE` takes only those pages (`a.pdf:1-3`, `b.pdf:last`).
    #[arg(required = true, num_args = 1.., value_name = "FILE[:PAGES]")]
    pub inputs: Vec<String>,
    /// The merged PDF.
    #[arg(short, long, required = true)]
    pub output: String,
    /// Outline of the result: each input's own (`keep`), one entry per input (`files`), or none.
    #[arg(long, value_enum, default_value_t = OutlineArg::Keep)]
    pub outline: OutlineArg,
    /// Leave out form fields.
    #[arg(long)]
    pub no_forms: bool,
    /// Leave out the inputs' attachment lists.
    #[arg(long)]
    pub no_attachments: bool,
    #[arg(long, env = "READER_PDF_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,
    #[arg(long)]
    pub dry_run: bool,
}

/// `a.pdf:1-3` -> (`a.pdf`, Some(`1-3`)), when `a.pdf:1-3` itself isn't a file.
pub fn split_range(s: &str) -> (String, Option<String>) {
    if std::path::Path::new(s).exists() {
        return (s.to_string(), None);
    }
    if let Some((f, r)) = s.rsplit_once(':')
        && !r.is_empty()
        && r.split(',').all(|p| {
            let p = p.trim().to_ascii_lowercase();
            p == "last" || p == "odd" || p == "even" || p == "all" || (!p.is_empty() && p.chars().all(|c| c.is_ascii_digit() || c == '-' || c == ' ') || p.split('-').all(|x| x.trim() == "last" || x.trim().chars().all(|c| c.is_ascii_digit())))
        })
    {
        return (f.to_string(), Some(r.to_string()));
    }
    (s.to_string(), None)
}

pub fn merge(a: &MergeArgs, g: &Global) -> Result<(), Fail> {
    let mut specs = Vec::new();
    for i in &a.inputs {
        let (f, r) = split_range(i);
        for e in expand(&[f])? {
            specs.push((e, r.clone()));
        }
    }
    let names: Vec<String> = specs.iter().map(|(f, _)| f.clone()).collect();
    check_not_input(&a.output, &names)?;
    let docs: Vec<Document> = par_map(&specs, g.threads, |(f, _)| -> Result<Document, Fail> {
        let input = Input::open(f, a.password.as_deref())?;
        load(&input, a.password.as_deref())
    })
    .into_iter()
    .collect::<Result<_, _>>()?;
    let mut picks = Vec::new();
    for (i, ((_, r), d)) in specs.iter().zip(&docs).enumerate() {
        let n = d.get_pages().len();
        let pages = match r {
            Some(r) => parse_pages(r, n, true).map_err(|e| e.file(&specs[i].0))?,
            None => (0..n).collect(),
        };
        picks.extend(pages.into_iter().map(|page| Pick { source: i, page, rotate: 0 }));
    }
    let o = AssembleOptions { outline: outline_mode(a.outline, specs.iter().map(|(f, _)| stem(f)).collect()), forms: !a.no_forms, attachments: !a.no_attachments, metadata_from: 0 };
    let refs: Vec<&Document> = docs.iter().collect();
    let (mut w, warnings) = write_assembled(&refs, &picks, &o, &a.output, a.dry_run)?;
    w.source_pages = None;
    let mut rep = WriteReport::new("merge", names, a.dry_run);
    rep.outputs.push(w);
    rep.warnings = warnings;
    report(rep, g.json)
}

// ---- pages ----

#[derive(Args, Debug)]
pub struct PagesArgs {
    /// The PDF.
    pub file: String,
    /// Pages to keep, in this order; repeats duplicate (`3,1,2`, `1,1,2-`, `odd`, `last-1`... default all).
    #[arg(short, long, default_value = "all")]
    pub pages: String,
    /// Leave these pages out.
    #[arg(long, value_name = "PAGES")]
    pub delete: Option<String>,
    /// Reverse the order.
    #[arg(long)]
    pub reverse: bool,
    /// Rotate by this many degrees (multiple of 90; negative is counter-clockwise).
    #[arg(long, allow_hyphen_values = true)]
    pub rotate: Option<i32>,
    /// Which source pages --rotate applies to (default: all kept pages).
    #[arg(long, value_name = "PAGES")]
    pub rotate_pages: Option<String>,
    #[arg(long, value_enum, default_value_t = OutlineArg::Keep)]
    pub outline: OutlineArg,
    #[arg(long, env = "READER_PDF_PASSWORD", hide_env_values = true)]
    pub password: Option<String>,
    #[command(flatten)]
    pub write: WriteOpts,
}

pub fn pages(a: &PagesArgs, g: &Global) -> Result<(), Fail> {
    let input = Input::open(&a.file, a.password.as_deref())?;
    let doc = load(&input, a.password.as_deref())?;
    let n = doc.get_pages().len();
    let mut sel = parse_pages(&a.pages, n, true)?;
    if let Some(d) = &a.delete {
        let del: HashSet<usize> = parse_pages(d, n, false)?.into_iter().collect();
        sel.retain(|p| !del.contains(p));
    }
    if a.reverse {
        sel.reverse();
    }
    if sel.is_empty() {
        return Err(Fail::usage("that leaves no pages"));
    }
    let rot = a.rotate.unwrap_or(0);
    if rot % 90 != 0 {
        return Err(Fail::usage("--rotate takes a multiple of 90"));
    }
    let rot_set: Option<HashSet<usize>> = a.rotate_pages.as_deref().map(|s| parse_pages(s, n, false)).transpose()?.map(|v| v.into_iter().collect());
    let picks: Vec<Pick> = sel.iter().map(|&page| Pick { source: 0, page, rotate: if rot_set.as_ref().is_none_or(|s| s.contains(&page)) { rot } else { 0 } }).collect();
    let out = a.write.target(&a.file, std::slice::from_ref(&a.file))?;
    let o = AssembleOptions { outline: outline_mode(a.outline, vec![]), ..Default::default() };
    let (w, warnings) = write_assembled(&[&doc], &picks, &o, &out, a.write.dry_run)?;
    let mut rep = WriteReport::new("pages", vec![a.file.clone()], a.write.dry_run);
    rep.outputs.push(w);
    rep.warnings = warnings;
    report(rep, g.json)
}

// ---- rotate ----

#[derive(Args, Debug)]
pub struct RotateArgs {
    #[command(flatten)]
    pub files: EditFiles,
    /// Degrees, a multiple of 90; negative is counter-clockwise.
    #[arg(long, short = 'd', allow_hyphen_values = true, default_value_t = 90)]
    pub degrees: i32,
    /// Set the rotation to --degrees instead of adding to it.
    #[arg(long)]
    pub absolute: bool,
    /// Pages to rotate (default all).
    #[arg(short, long, default_value = "all")]
    pub pages: String,
}

pub fn rotate(a: &RotateArgs, g: &Global) -> Result<(), Fail> {
    edit_each("rotate", &a.files, g, false, |_, doc| {
        let pages = parse_pages(&a.pages, doc.get_pages().len(), false)?;
        edit::rotate(doc, &pages, a.degrees, a.absolute).map_err(Fail::from)?;
        Ok((serde_json::json!({"pages": pages.iter().map(|p| p + 1).collect::<Vec<_>>(), "degrees": a.degrees, "absolute": a.absolute}), vec![]))
    })
}

// ---- crop ----

#[derive(Args, Debug)]
pub struct CropArgs {
    #[command(flatten)]
    pub files: EditFiles,
    /// The visible area in page points from the displayed top-left: `x,y,w,h`.
    #[arg(long = "box", value_name = "X,Y,W,H", conflicts_with_all = ["margins", "auto"])]
    pub rect: Option<String>,
    /// Trim from the edges: `all`, `vertical,horizontal` or `top,right,bottom,left` (points).
    #[arg(long, value_name = "T,R,B,L", conflicts_with = "auto")]
    pub margins: Option<String>,
    /// Crop to what each page draws (found by rendering), plus --padding.
    #[arg(long)]
    pub auto: bool,
    /// Space kept around the content with --auto, in points.
    #[arg(long, default_value_t = 12.0)]
    pub padding: f64,
    /// Pages to crop (default all).
    #[arg(short, long, default_value = "all")]
    pub pages: String,
}

fn nums(s: &str, what: &str) -> Result<Vec<f64>, Fail> {
    s.split(',').map(|p| p.trim().parse::<f64>()).collect::<Result<_, _>>().map_err(|_| Fail::usage(format!("{what} `{s}` is not a list of numbers")))
}

/// The page-space box of what a page draws (non-white pixels at 72 dpi), if anything.
fn content_box(doc: &reader_core::Document, p: usize) -> Result<Option<[f64; 4]>, Fail> {
    let scale = 1.0;
    let (bm, _) = crate::cmd::render::render_page(doc, p, scale, None, true, 0, [255, 255, 255, 255])?;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..bm.height {
        let row = &bm.data[(y * bm.width * 4) as usize..((y + 1) * bm.width * 4) as usize];
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            if px[0].min(px[1]).min(px[2]) < 245 {
                let x = x as u32;
                x0 = x0.min(x);
                x1 = x1.max(x + 1);
                y0 = y0.min(y);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x0 == u32::MAX {
        return Ok(None);
    }
    Ok(Some([x0 as f64 / scale as f64, y0 as f64 / scale as f64, x1 as f64 / scale as f64, y1 as f64 / scale as f64]))
}

pub fn crop(a: &CropArgs, g: &Global) -> Result<(), Fail> {
    if a.rect.is_none() && a.margins.is_none() && !a.auto {
        return Err(Fail::usage("say how to crop: --box x,y,w,h, --margins, or --auto"));
    }
    edit_each("crop", &a.files, g, false, |input, doc| {
        let pages = parse_pages(&a.pages, doc.get_pages().len(), false)?;
        let ids = edit::page_ids(doc);
        let mut boxes = Vec::new();
        let mut warnings = Vec::new();
        let core = if a.auto { Some(input.doc()?) } else { None };
        for &p in &pages {
            let (w, h) = edit::PageGeom::of(doc, ids[p]).size();
            let r = if let Some(s) = &a.rect {
                match nums(s, "--box")?[..] {
                    [x, y, bw, bh] if bw > 0.0 && bh > 0.0 => [x, y, x + bw, y + bh],
                    _ => return Err(Fail::usage("--box takes x,y,w,h with a positive size")),
                }
            } else if let Some(m) = &a.margins {
                let (t, r, b, l) = match nums(m, "--margins")?[..] {
                    [a] => (a, a, a, a),
                    [v, hz] => (v, hz, v, hz),
                    [t, r, b, l] => (t, r, b, l),
                    _ => return Err(Fail::usage("--margins takes 1, 2 or 4 numbers")),
                };
                [l, t, w - r, h - b]
            } else {
                match content_box(core.expect("auto"), p)? {
                    Some(c) => [(c[0] - a.padding).max(0.0), (c[1] - a.padding).max(0.0), (c[2] + a.padding).min(w), (c[3] + a.padding).min(h)],
                    None => {
                        warnings.push(format!("page {} draws nothing; left as it was", p + 1));
                        continue;
                    }
                }
            };
            boxes.push((p, r));
        }
        let user = edit::crop(doc, &boxes).map_err(Fail::from)?;
        let details: Vec<serde_json::Value> = boxes.iter().zip(user).map(|((p, r), u)| serde_json::json!({"page": p + 1, "box": r.map(|v| (v * 100.0).round() / 100.0), "crop_box": u.map(|v| (v * 100.0).round() / 100.0)})).collect();
        Ok((serde_json::json!({ "pages": details }), warnings))
    })
}

// ---- compress / optimize ----

#[derive(Args, Debug)]
pub struct CompressArgs {
    #[command(flatten)]
    pub files: EditFiles,
    /// Also re-encode images (lossy): downsample above --max-dpi, JPEG at --quality; kept only when smaller.
    #[arg(long)]
    pub images: bool,
    /// With --images: the highest resolution images keep, as drawn.
    #[arg(long, default_value_t = 150.0)]
    pub max_dpi: f32,
    /// With --images: JPEG quality, 1-100.
    #[arg(long, default_value_t = 75)]
    pub quality: u8,
    /// Write the result even when it is larger than the input.
    #[arg(long)]
    pub force: bool,
}

/// Downsample `channels`-sample pixels by a box filter to `nw` x `nh`.
fn downsample(data: &[u8], w: u32, h: u32, ch: usize, nw: u32, nh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (nw * nh) as usize * ch];
    for y in 0..nh {
        let (sy0, sy1) = ((y as u64 * h as u64 / nh as u64) as u32, (((y + 1) as u64 * h as u64).div_ceil(nh as u64) as u32).min(h).max(1));
        for x in 0..nw {
            let (sx0, sx1) = ((x as u64 * w as u64 / nw as u64) as u32, (((x + 1) as u64 * w as u64).div_ceil(nw as u64) as u32).min(w).max(1));
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for sy in sy0..sy1.max(sy0 + 1) {
                for sx in sx0..sx1.max(sx0 + 1) {
                    let i = ((sy.min(h - 1) * w + sx.min(w - 1)) as usize) * ch;
                    for c in 0..ch {
                        acc[c] += data[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let o = ((y * nw + x) as usize) * ch;
            for c in 0..ch {
                out[o + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    out
}

/// Re-encode images drawn above `max_dpi` or stored without lossy compression. Returns
/// (images replaced, bytes saved).
fn recompress_images(input: &Input, doc: &mut Document, max_dpi: f32, quality: u8, threads: usize) -> Result<(usize, i64), Fail> {
    use reader_ops::inspect::{ExtractMode, PixelData};
    let insp = input.inspector()?;
    let pages: Vec<usize> = (0..insp.page_count()).collect();
    // Pass 1: placements, for the resolution each image is drawn at.
    let none = Mutex::new(HashSet::new());
    let mut dpi: HashMap<String, f32> = HashMap::new();
    let mut infos = HashMap::new();
    for r in par_map(&pages, threads, |&p| insp.page_images(p, None, &none)) {
        let r = r?;
        for pl in r.placements {
            let d = dpi.entry(pl.image.clone()).or_insert(0.0);
            *d = d.max(pl.dpi[0].max(pl.dpi[1]));
        }
        for i in r.images {
            infos.insert(i.id.clone(), i);
        }
    }
    let target = |id: &str| -> Option<f32> {
        let i = infos.get(id)?;
        if i.inline || i.stencil || i.width.max(i.height) < 64 || i.bits_per_component.is_some_and(|b| b != 8) && !i.filters.iter().any(|f| f == "JPXDecode") {
            return None;
        }
        let d = *dpi.get(id)?;
        let lossy = i.filters.iter().any(|f| f == "DCTDecode" || f == "JPXDecode");
        if d > max_dpi * 1.1 || !lossy { Some(d) } else { None }
    };
    let wanted: HashSet<String> = infos.keys().filter(|id| target(id).is_some()).cloned().collect();
    // Pass 2: decode only those (everything else counts as done already).
    let skip = Mutex::new(infos.keys().filter(|id| !wanted.contains(*id)).cloned().collect::<HashSet<_>>());
    let decoded: Vec<(String, PixelData)> = par_map(&pages, threads, |&p| insp.page_images(p, Some(ExtractMode::Decoded), &skip).map(|r| r.pixels))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect();
    // (object, width, height, gray, JPEG bytes)
    type Jpeg = (lopdf::ObjectId, u32, u32, bool, Vec<u8>);
    let encoded: Vec<Option<Jpeg>> = par_map(&decoded, threads, |(id, px)| {
        let PixelData::Raw { width, height, channels, data } = px else { return None };
        let d = target(id)?;
        let k = if d > max_dpi { max_dpi / d } else { 1.0 };
        let (nw, nh) = (((*width as f32 * k).round() as u32).max(1), ((*height as f32 * k).round() as u32).max(1));
        let ch = *channels as usize;
        let gray = ch <= 2;
        // Alpha lives in the image's soft mask; keep colour only.
        let color: Vec<u8> = match ch {
            2 => data.as_chunks::<2>().0.iter().map(|c| c[0]).collect(),
            4 => data.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect(),
            _ => data.clone(),
        };
        let cc = if gray { 1 } else { 3 };
        let small = if (nw, nh) != (*width, *height) { downsample(&color, *width, *height, cc, nw, nh) } else { color };
        let mut jpeg = Vec::new();
        let enc = jpeg_encoder::Encoder::new(&mut jpeg, quality.clamp(1, 100));
        enc.encode(&small, nw.min(65535) as u16, nh.min(65535) as u16, if gray { jpeg_encoder::ColorType::Luma } else { jpeg_encoder::ColorType::Rgb }).ok()?;
        let (n, g) = id.split_once(' ')?;
        Some(((n.parse().ok()?, g.parse().ok()?), nw, nh, gray, jpeg))
    });
    let (mut count, mut saved) = (0, 0i64);
    for (oid, w, h, gray, jpeg) in encoded.into_iter().flatten() {
        let old = match doc.get_object(oid) {
            Ok(lopdf::Object::Stream(s)) => s.content.len() as i64,
            _ => continue,
        };
        if (jpeg.len() as i64) < old * 9 / 10 && edit::replace_image(doc, oid, w, h, gray, jpeg.clone()) {
            count += 1;
            saved += old - jpeg.len() as i64;
        }
    }
    Ok((count, saved))
}

fn compress_run(command: &str, e: &EditFiles, g: &Global, images: Option<(f32, u8)>, force: bool) -> Result<(), Fail> {
    let files = expand(&e.files)?;
    let many = files.len() > 1;
    let mut fails = crate::out::Failures::default();
    for name in &files {
        let r = (|| -> Result<(), Fail> {
            let input = Input::open(name, e.password.as_deref())?;
            let mut doc = load(&input, e.password.as_deref())?;
            let in_bytes = input.bytes.as_ref().as_ref().len() as u64;
            let mut rep = edit::compress(&mut doc, &edit::CompressOptions::default());
            if let Some((dpi, q)) = images {
                let (n, s) = recompress_images(&input, &mut doc, dpi, q, g.threads)?;
                rep.images_recompressed = n;
                rep.image_bytes_saved = s;
            }
            let mut bytes = edit::save(&mut doc, SaveOptions { object_streams: true, compress_streams: false, best: true }).map_err(Fail::from)?;
            let pages = verify(&bytes, Some(doc.get_pages().len()), None)?;
            let mut warnings = Vec::new();
            if doc.encryption_state.is_some() {
                warnings.push("the input was encrypted; the output is not".into());
            }
            if bytes.len() as u64 >= in_bytes && !force && doc.encryption_state.is_none() {
                warnings.push("the rewritten file wasn't smaller; the input is written unchanged (--force keeps the rewrite)".into());
                bytes = input.bytes.as_ref().as_ref().to_vec();
            }
            rep.input_bytes = in_bytes;
            rep.output_bytes = bytes.len() as u64;
            rep.saved_bytes = in_bytes as i64 - bytes.len() as i64;
            rep.saved_percent = if in_bytes > 0 { ((rep.saved_bytes as f64 / in_bytes as f64) * 1000.0).round() / 10.0 } else { 0.0 };
            let out = target(&e.write, name, &files, many)?;
            if !e.write.dry_run && !(e.write.in_place && rep.saved_bytes == 0) {
                write_file(&out, &bytes)?;
            }
            let mut wr = WriteReport::new(command, vec![name.clone()], e.write.dry_run);
            wr.outputs.push(Written { path: out, bytes: bytes.len() as u64, pages, source_pages: None });
            wr.details = serde_json::to_value(&rep).unwrap_or_default();
            wr.warnings = warnings;
            if !g.json {
                line(format!("{name}: {} -> {} bytes ({}% smaller)", rep.input_bytes, rep.output_bytes, rep.saved_percent))?;
            }
            report(wr, g.json)
        })();
        if let Err(err) = r {
            if !many {
                return Err(err);
            }
            fails.add(err.file(name), g.json);
        }
    }
    fails.finish()
}

pub fn compress(a: &CompressArgs, g: &Global) -> Result<(), Fail> {
    compress_run("compress", &a.files, g, a.images.then_some((a.max_dpi, a.quality)), a.force)
}

#[derive(Args, Debug)]
pub struct OptimizeArgs {
    #[command(flatten)]
    pub files: EditFiles,
    /// Linearize for fast web view (not supported yet: the writer can't produce hint tables).
    #[arg(long)]
    pub linearize: bool,
}

pub fn optimize(a: &OptimizeArgs, g: &Global) -> Result<(), Fail> {
    if a.linearize {
        return Err(Fail::unsupported("linearization isn't supported: the PDF writer (lopdf) doesn't produce hint tables").hint("`optimize` without --linearize compresses losslessly; qpdf --linearize can linearize the result"));
    }
    compress_run("optimize", &a.files, g, None, false)
}

// ---- decrypt / encrypt ----

#[derive(Args, Debug)]
pub struct DecryptArgs {
    #[command(flatten)]
    pub files: EditFiles,
}

pub fn decrypt(a: &DecryptArgs, g: &Global) -> Result<(), Fail> {
    edit_each("decrypt", &a.files, g, false, |input, doc| {
        if doc.encryption_state.is_none() {
            return Ok((serde_json::json!({"was_encrypted": false}), vec![format!("{} wasn't encrypted", input.name)]));
        }
        Ok((serde_json::json!({"was_encrypted": true}), vec![]))
    })
}

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq)]
pub enum MethodArg {
    Aes256,
    Aes128,
    Rc4,
}

#[derive(Args, Debug)]
pub struct EncryptArgs {
    #[command(flatten)]
    pub files: EditFiles,
    /// Password needed to open the document (empty: anyone can open it, permissions still apply).
    #[arg(long, default_value = "", env = "READER_USER_PASSWORD", hide_env_values = true)]
    pub user_password: String,
    /// Password that lifts the restrictions (default: the user password).
    #[arg(long, env = "READER_OWNER_PASSWORD", hide_env_values = true)]
    pub owner_password: Option<String>,
    #[arg(long, value_enum, default_value_t = MethodArg::Aes256)]
    pub method: MethodArg,
    /// What readers may do: `all`, `none`, or a list of print, print-hq, modify, copy, annotate, fill, accessibility, assemble.
    #[arg(long, value_delimiter = ',', default_value = "all")]
    pub allow: Vec<String>,
    /// Leave the XMP metadata readable.
    #[arg(long)]
    pub plain_metadata: bool,
}

pub fn encrypt(a: &EncryptArgs, g: &Global) -> Result<(), Fail> {
    let all = a.allow.iter().any(|s| s == "all");
    let has = |k: &str| all || a.allow.iter().any(|s| s == k);
    for s in &a.allow {
        if !["all", "none", "print", "print-hq", "modify", "copy", "annotate", "fill", "accessibility", "assemble"].contains(&s.as_str()) {
            return Err(Fail::usage(format!("unknown permission `{s}`")));
        }
    }
    let o = edit::EncryptOptions {
        user_password: a.user_password.clone(),
        owner_password: a.owner_password.clone().unwrap_or_else(|| a.user_password.clone()),
        method: match a.method {
            MethodArg::Aes256 => reader_ops::edit::Method::Aes256,
            MethodArg::Aes128 => reader_ops::edit::Method::Aes128,
            MethodArg::Rc4 => reader_ops::edit::Method::Rc4,
        },
        print: has("print"),
        print_high_quality: has("print-hq"),
        modify: has("modify"),
        copy: has("copy"),
        annotate: has("annotate"),
        fill_forms: has("fill"),
        accessibility: has("accessibility"),
        assemble: has("assemble"),
        encrypt_metadata: !a.plain_metadata,
    };
    edit_each("encrypt", &a.files, g, false, |_, doc| {
        edit::encrypt(doc, &o).map_err(Fail::from)?;
        Ok((serde_json::json!({"method": format!("{:?}", a.method).to_lowercase(), "user_password": !o.user_password.is_empty(), "allow": a.allow}), vec![]))
    })
}

// ---- metadata ----

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq)]
pub enum MetaAction {
    /// Print the metadata.
    Get,
    /// Change it (needs -o or --in-place).
    Set,
}

#[derive(Args, Debug)]
pub struct MetadataArgs {
    pub action: MetaAction,
    #[command(flatten)]
    pub files: EditFiles,
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long)]
    pub author: Option<String>,
    #[arg(long)]
    pub subject: Option<String>,
    #[arg(long)]
    pub keywords: Option<String>,
    #[arg(long)]
    pub creator: Option<String>,
    #[arg(long)]
    pub producer: Option<String>,
    /// ISO 8601 (`2024-05-01T12:00:00Z`) or `now`.
    #[arg(long)]
    pub creation_date: Option<String>,
    /// ISO 8601 or `now`.
    #[arg(long)]
    pub modification_date: Option<String>,
    /// Any info entry: `Key=Value`; repeat.
    #[arg(long = "set", value_name = "KEY=VALUE")]
    pub set: Vec<String>,
    /// Remove an entry (`title`, `Company`...); repeat.
    #[arg(long, value_name = "KEY")]
    pub unset: Vec<String>,
    /// Start from an empty info dictionary.
    #[arg(long)]
    pub clear: bool,
    /// Remove the XMP packet (readers may show it instead of the info dictionary).
    #[arg(long)]
    pub strip_xmp: bool,
    /// With get: include the XMP packet.
    #[arg(long)]
    pub xmp: bool,
}

/// `reader.metadata/1`
#[derive(Serialize, JsonSchema)]
pub struct MetadataDoc {
    schema: String,
    file: String,
    #[serde(flatten)]
    metadata: edit::Metadata,
}

pub fn metadata(a: &MetadataArgs, g: &Global) -> Result<(), Fail> {
    if a.action == MetaAction::Get {
        return crate::input::each_file(&a.files.files, a.files.password.as_deref(), g.json, |input| {
            let doc = load(input, a.files.password.as_deref())?;
            let m = edit::get_metadata(&doc, a.xmp);
            if g.json {
                return print_json(&MetadataDoc { schema: schema("metadata"), file: input.name.clone(), metadata: m });
            }
            for (k, v) in [("title", &m.title), ("author", &m.author), ("subject", &m.subject), ("keywords", &m.keywords), ("creator", &m.creator), ("producer", &m.producer), ("created", &m.creation_date), ("modified", &m.modification_date)] {
                if let Some(v) = v {
                    line(format!("{:<10} {v}", format!("{k}:")))?;
                }
            }
            for (k, v) in &m.custom {
                line(format!("{:<10} {v}", format!("{k}:")))?;
            }
            if let Some(x) = &m.xmp {
                line(x)?;
            }
            Ok(())
        });
    }
    let mut changes: Vec<(String, Option<String>)> = Vec::new();
    for (k, v) in [("title", &a.title), ("author", &a.author), ("subject", &a.subject), ("keywords", &a.keywords), ("creator", &a.creator), ("producer", &a.producer), ("creation_date", &a.creation_date), ("modification_date", &a.modification_date)] {
        if let Some(v) = v {
            changes.push((k.into(), Some(v.clone())));
        }
    }
    for s in &a.set {
        let (k, v) = s.split_once('=').ok_or_else(|| Fail::usage(format!("--set `{s}` is not KEY=VALUE")))?;
        changes.push((k.trim().into(), Some(v.into())));
    }
    for k in &a.unset {
        changes.push((k.clone(), None));
    }
    if changes.is_empty() && !a.clear && !a.strip_xmp {
        return Err(Fail::usage("nothing to set: give --title, --set KEY=VALUE, --unset KEY, --clear or --strip-xmp"));
    }
    edit_each("metadata", &a.files, g, false, |_, doc| {
        let had_xmp = edit::get_metadata(doc, false).has_xmp;
        edit::set_metadata(&mut *doc, &changes, a.clear, a.strip_xmp).map_err(Fail::from)?;
        let mut w = vec![];
        if had_xmp && !a.strip_xmp {
            w.push("the document also has XMP metadata, which some readers show instead; --strip-xmp removes it".into());
        }
        Ok((serde_json::to_value(edit::get_metadata(doc, false)).unwrap_or_default(), w))
    })
}

// ---- images-to-pdf ----

#[derive(Args, Debug)]
pub struct ImagesToPdfArgs {
    /// JPEG or PNG files (or quoted globs), one page each, in order.
    #[arg(required = true, num_args = 1.., value_name = "IMAGE")]
    pub images: Vec<String>,
    #[arg(short, long, required = true)]
    pub output: String,
    /// `fit` (page = image at its resolution), `a4`, `letter`, `legal`, `a3`, `a5`, or `WxH` in points.
    #[arg(long, default_value = "fit")]
    pub page_size: String,
    /// Resolution for `fit` when the image doesn't record one (and to override it).
    #[arg(long)]
    pub dpi: Option<f64>,
    /// Margin on fixed page sizes, in points.
    #[arg(long, default_value_t = 0.0)]
    pub margin: f64,
    /// Swap width and height of a fixed page size.
    #[arg(long)]
    pub landscape: bool,
    #[arg(long)]
    pub dry_run: bool,
}

pub fn images_to_pdf(a: &ImagesToPdfArgs, g: &Global) -> Result<(), Fail> {
    let mut files = Vec::new();
    for p in &a.images {
        if !std::path::Path::new(p).exists() && p.contains(['*', '?', '[']) {
            let mut v: Vec<String> = glob::glob(p).map_err(|e| Fail::usage(e.to_string()))?.filter_map(|r| r.ok()).map(|q| q.to_string_lossy().into_owned()).collect();
            v.sort();
            files.extend(v);
        } else {
            files.push(p.clone());
        }
    }
    check_not_input(&a.output, &files)?;
    let size = match a.page_size.to_ascii_lowercase().as_str() {
        "fit" => edit::PageSize::Fit { dpi: a.dpi },
        s => {
            let (w, h) = match s {
                "a4" => (595.28, 841.89),
                "letter" => (612.0, 792.0),
                "legal" => (612.0, 1008.0),
                "a3" => (841.89, 1190.55),
                "a5" => (419.53, 595.28),
                other => {
                    let v = other.split(['x', 'X']).map(|n| n.trim().parse::<f64>()).collect::<Result<Vec<_>, _>>().map_err(|_| Fail::usage(format!("--page-size `{other}` is not fit, a4, letter, legal, a3, a5 or WxH")))?;
                    match v[..] {
                        [w, h] if w > 0.0 && h > 0.0 => (w, h),
                        _ => return Err(Fail::usage("--page-size WxH needs two positive numbers")),
                    }
                }
            };
            let (w, h) = if a.landscape { (h, w) } else { (w, h) };
            edit::PageSize::Fixed { w, h, margin: a.margin }
        }
    };
    let inputs: Vec<edit::ImageInput> = files.iter().map(|f| std::fs::read(f).map(|bytes| edit::ImageInput { name: f.clone(), bytes }).map_err(|e| Fail::io(format!("{f}: {e}")))).collect::<Result<_, _>>()?;
    let mut doc = edit::images_to_pdf(&inputs, size).map_err(Fail::from)?;
    let bytes = save(&mut doc, true)?;
    let pages = verify(&bytes, Some(inputs.len()), None)?;
    if !a.dry_run {
        write_file(&a.output, &bytes)?;
    }
    let mut rep = WriteReport::new("images-to-pdf", files, a.dry_run);
    rep.outputs.push(Written { path: a.output.clone(), bytes: bytes.len() as u64, pages, source_pages: None });
    report(rep, g.json)
}
