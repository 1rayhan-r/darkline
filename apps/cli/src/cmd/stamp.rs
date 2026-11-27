//! `stamp` (watermarks, headers, footers) and `number` (page and Bates numbers).

use crate::Global;
use crate::cmd::edit::{EditFiles, edit_each};
use crate::input::parse_pages;
use crate::out::Fail;
use clap::{Args, ValueEnum};
use reader_ops::edit::{self, Anchor, StampFont, StampSpec};

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq)]
pub enum FontArg {
    Helvetica,
    HelveticaBold,
    Courier,
    CourierBold,
}

/// Placement and look, shared by `stamp` and `number`.
#[derive(Args, Clone, Debug)]
pub struct Look {
    /// Where: top-left, top, top-right, left, center, right, bottom-left, bottom, bottom-right.
    #[arg(long, value_name = "WHERE")]
    pub position: Option<String>,
    /// Font size in points.
    #[arg(long)]
    pub size: Option<f64>,
    #[arg(long, value_enum, default_value_t = FontArg::Helvetica)]
    pub font: FontArg,
    /// Colour: a name (black, red, gray...) or #rrggbb.
    #[arg(long)]
    pub color: Option<String>,
    /// 0 (invisible) to 1 (opaque).
    #[arg(long)]
    pub opacity: Option<f64>,
    /// Degrees, counter-clockwise.
    #[arg(long, allow_hyphen_values = true)]
    pub rotate: Option<f64>,
    /// Distance from the page edge, points.
    #[arg(long, default_value_t = 28.0)]
    pub margin: f64,
    /// Nudge in points, `dx,dy` (x right, y down).
    #[arg(long, allow_hyphen_values = true, value_name = "DX,DY")]
    pub offset: Option<String>,
    /// Draw beneath the page content (hidden where the page paints an opaque background).
    #[arg(long)]
    pub under: bool,
    /// Pages to stamp (default all).
    #[arg(short, long, default_value = "all")]
    pub pages: String,
}

impl Look {
    fn spec(&self, position: Anchor, size: f64, color: &str, opacity: f64, rotate: f64) -> Result<StampSpec, Fail> {
        let anchor = match &self.position {
            Some(p) => Anchor::parse(p).ok_or_else(|| Fail::usage(format!("--position `{p}` is not one of top-left, top, top-right, left, center, right, bottom-left, bottom, bottom-right")))?,
            None => position,
        };
        let c = crate::cmd::render::parse_color(self.color.as_deref().unwrap_or(color))?;
        let offset = match &self.offset {
            Some(o) => {
                let v: Vec<f64> = o.split(',').map(|x| x.trim().parse::<f64>()).collect::<Result<_, _>>().map_err(|_| Fail::usage("--offset takes dx,dy"))?;
                match v[..] {
                    [dx, dy] => (dx, dy),
                    _ => return Err(Fail::usage("--offset takes dx,dy")),
                }
            }
            None => (0.0, 0.0),
        };
        Ok(StampSpec {
            font: match self.font {
                FontArg::Helvetica => StampFont::Helvetica,
                FontArg::HelveticaBold => StampFont::HelveticaBold,
                FontArg::Courier => StampFont::Courier,
                FontArg::CourierBold => StampFont::CourierBold,
            },
            size: self.size.unwrap_or(size),
            color: [c[0] as f64 / 255.0, c[1] as f64 / 255.0, c[2] as f64 / 255.0],
            opacity: self.opacity.unwrap_or(opacity).clamp(0.0, 1.0),
            rotate: self.rotate.unwrap_or(rotate),
            anchor,
            margin: self.margin,
            offset,
            under: self.under,
        })
    }
}

#[derive(Args, Debug)]
pub struct StampArgs {
    #[command(flatten)]
    pub files: EditFiles,
    /// The text; `{page}`, `{pages}` and `{file}` are filled in.
    #[arg(long, short = 't', required = true)]
    pub text: String,
    /// A diagonal watermark across the page centre (large, light, 45 degrees).
    #[arg(long)]
    pub diagonal: bool,
    #[command(flatten)]
    pub look: Look,
}

fn report_boxes(boxes: &[[f64; 4]], items: &[(usize, String)]) -> serde_json::Value {
    serde_json::json!({ "stamps": items.iter().zip(boxes).map(|((p, t), b)| serde_json::json!({"page": p + 1, "text": t, "bbox": b.map(|v| (v * 100.0).round() / 100.0)})).collect::<Vec<_>>() })
}

pub fn stamp(a: &StampArgs, g: &Global) -> Result<(), Fail> {
    let spec = if a.diagonal { a.look.spec(Anchor::Center, 72.0, "gray", 0.25, 45.0)? } else { a.look.spec(Anchor::Center, 36.0, "red", 0.5, 0.0)? };
    edit_each("stamp", &a.files, g, |input, doc| {
        let n = doc.page_count();
        let pages = parse_pages(&a.look.pages, n, false)?;
        let items: Vec<(usize, String)> = pages.iter().map(|&p| (p, a.text.replace("{page}", &(p + 1).to_string()).replace("{pages}", &n.to_string()).replace("{file}", &crate::cmd::edit::stem(&input.name)))).collect();
        let boxes = match doc.apply(edit::Op::Stamp { items: items.clone(), spec: spec.clone() }).map_err(Fail::from)? {
            edit::OpResult::Boxes(b) => b,
            _ => vec![],
        };
        Ok((edit::SaveOptions::default(), report_boxes(&boxes, &items), vec![]))
    })
}

#[derive(Args, Debug)]
pub struct NumberArgs {
    #[command(flatten)]
    pub files: EditFiles,
    /// The label: `{n}` the number, `{pages}` the page count, `{page}` the physical page.
    #[arg(long, default_value = "{n}")]
    pub format: String,
    /// The first number.
    #[arg(long, default_value_t = 1)]
    pub start: u64,
    /// Bates numbering: this prefix and a zero-padded number (`ACME-000001`), counting on
    /// across all the input files.
    #[arg(long, value_name = "PREFIX")]
    pub bates: Option<String>,
    /// Digits of a Bates number.
    #[arg(long, default_value_t = 6)]
    pub digits: usize,
    #[command(flatten)]
    pub look: Look,
}

pub fn number(a: &NumberArgs, g: &Global) -> Result<(), Fail> {
    let spec = if a.bates.is_some() { a.look.spec(Anchor::BottomRight, 10.0, "black", 1.0, 0.0)? } else { a.look.spec(Anchor::Bottom, 10.0, "black", 1.0, 0.0)? };
    let mut next = a.start;
    edit_each("number", &a.files, g, |_, doc| {
        let n = doc.page_count();
        let pages = parse_pages(&a.look.pages, n, false)?;
        let items: Vec<(usize, String)> = pages
            .iter()
            .map(|&p| {
                let num = match &a.bates {
                    Some(prefix) => format!("{prefix}{:0width$}", next, width = a.digits),
                    None => next.to_string(),
                };
                next += 1;
                (p, a.format.replace("{n}", &num).replace("{pages}", &n.to_string()).replace("{page}", &(p + 1).to_string()))
            })
            .collect();
        if a.bates.is_none() {
            next = a.start;
        }
        let boxes = match doc.apply(edit::Op::Stamp { items: items.clone(), spec: spec.clone() }).map_err(Fail::from)? {
            edit::OpResult::Boxes(b) => b,
            _ => vec![],
        };
        Ok((edit::SaveOptions::default(), report_boxes(&boxes, &items), vec![]))
    })
}
