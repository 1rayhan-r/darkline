use crate::Common;
use crate::out::{Fail, par_map, print_json, r2, schema};
use clap::Args;
use reader_core::{DocInfo, OutlineItem, PageKind};
use serde::Serialize;

#[derive(Args)]
pub struct InfoArgs {
    #[command(flatten)]
    pub common: Common,
    /// Skip the per-page analysis (text or image-only), which interprets every page.
    #[arg(long)]
    pub no_analysis: bool,
}

#[derive(Serialize)]
struct Page {
    page: usize,
    width: f32,
    height: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<PageKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    has_text: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chars: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image_coverage: Option<f32>,
}

#[derive(Serialize)]
struct Outline {
    title: String,
    page: Option<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<Outline>,
}

fn outline(items: &[OutlineItem]) -> Vec<Outline> {
    items
        .iter()
        .map(|i| Outline { title: i.title.clone(), page: i.page.map(|p| p + 1), children: outline(&i.children) })
        .collect()
}

#[derive(Serialize)]
struct Info {
    schema: String,
    file: String,
    engine: &'static str,
    page_count: usize,
    #[serde(flatten)]
    meta: DocInfo,
    outline: Vec<Outline>,
    pages: Vec<Page>,
}

pub fn run(a: &InfoArgs) -> Result<(), Fail> {
    let doc = a.common.open()?;
    let pages = a.common.pages(&doc)?;
    let rows = par_map(&pages, a.common.threads, |&p| -> Result<Page, Fail> {
        let s = doc.page_size(p)?;
        let mut row = Page { page: p + 1, width: r2(s.w), height: r2(s.h), kind: None, has_text: None, chars: None, images: None, image_coverage: None };
        if !a.no_analysis {
            let an = doc.analyze(p)?;
            row.kind = Some(an.kind);
            row.has_text = Some(an.kind == PageKind::Text);
            row.chars = Some(an.chars);
            row.images = Some(an.images);
            row.image_coverage = Some(r2(an.image_coverage));
        }
        Ok(row)
    })
    .into_iter()
    .collect::<Result<Vec<_>, _>>()?;
    let info = Info {
        schema: schema("info"),
        file: a.common.file.clone(),
        engine: doc.engine(),
        page_count: doc.page_count(),
        meta: doc.info(),
        outline: outline(&doc.outline()),
        pages: rows,
    };
    if a.common.json {
        return print_json(&info);
    }
    println!("file:      {}", info.file);
    println!("pages:     {}", info.page_count);
    println!("version:   PDF {}{}", info.meta.pdf_version, if info.meta.encrypted { " (encrypted)" } else { "" });
    for (k, v) in [("title", &info.meta.title), ("author", &info.meta.author), ("creator", &info.meta.creator), ("producer", &info.meta.producer)] {
        if let Some(v) = v {
            println!("{k:<10} {v}");
        }
    }
    if !info.outline.is_empty() {
        println!("outline:   {} top-level entries", info.outline.len());
    }
    for p in &info.pages {
        let kind = p.kind.map(|k| format!("{k:?}")).unwrap_or_default();
        println!("page {:>5}  {:>7.1} x {:<7.1}  {:<10} chars {:<6} images {}", p.page, p.width, p.height, kind, p.chars.unwrap_or(0), p.images.unwrap_or(0));
    }
    Ok(())
}
