//! Words cut short: reads `--tree` files (`scripts/fit-check.sh` writes them, one per language and
//! scene) and measures every text in its own style with Rune's text layout, wrapped at its box's
//! width, as the runtime lays it out. A text that needs more width or more lines than its box gave
//! it is cut (a label truncated, a button's words clipped). Texts whose key starts with one of
//! `--skip`'s prefixes are the document's own (titles, outline entries, paths) and may be cut.
//!   cargo run --release --example fit_check -- [--skip PREFIX,...] TREE.json...
//! Prints each cut text; exits 1 if there are any.

use rune::{Family, TextStyle};
use serde_json::Value;

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    let mut skip: Vec<String> = Vec::new();
    if args.peek().map(String::as_str) == Some("--skip") {
        args.next();
        skip = args.next().unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(String::from).collect();
    }
    let mut cut = 0;
    for file in args {
        let tree: Value = match std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()) {
            Some(v) => v,
            None => {
                eprintln!("{file}: not a tree");
                cut += 1;
                continue;
            }
        };
        let mut found = Vec::new();
        walk(&tree, &mut found);
        for (key, text, style, rect) in found {
            if skip.iter().any(|p| key.starts_with(p.as_str())) {
                continue;
            }
            // The tree rounds boxes to a hundredth, so a text that hugs its words gets a little
            // slack before it counts as wrapping; a cut costs at least an ellipsis, more than
            // this. Chinese, Japanese and Korean get more: the window picks their face by the
            // language, which neither the tree nor `measure` knows, so theirs measure a few
            // points apart.
            let slack = if text.chars().any(cjk) { 6.0 } else { 2.0 };
            let (w, h) = rune::text::measure(&text, &[], style, Some(rect[2].max(1.0) + slack));
            let unbroken = rune::text::measure(&text, &[], style, Some(0.0)).0;
            // A wrapped text needs its lines' height; an unbreakable word its own width.
            if unbroken > rect[2] + slack || h > rect[3] + 1.0 {
                cut += 1;
                println!("{file}: {key}: {text:?} needs {:.1}x{:.1} in {:.1}x{:.1}", w.max(unbroken), h, rect[2], rect[3]);
            }
        }
    }
    std::process::exit(if cut > 0 { 1 } else { 0 });
}

/// Han, kana, hangul and their punctuation and full-width forms.
fn cjk(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{3000}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}')
}

/// Every visible text element: its key, text, style and box.
fn walk(v: &Value, out: &mut Vec<(String, String, TextStyle, [f32; 4])>) {
    match v {
        Value::Object(o) => {
            if let (Some(text), Some(st), Some(r)) = (o.get("text").and_then(Value::as_str), o.get("textStyle"), o.get("rect").and_then(Value::as_array))
                && !text.trim().is_empty()
                && o.get("opacity").and_then(Value::as_f64).unwrap_or(1.0) > 0.01
                && o.get("role").and_then(Value::as_str) != Some("textbox")
            {
                let f = |k: &str| st.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let family = match st.get("family").and_then(Value::as_str) {
                    None => Family::Sans,
                    Some(name) => Family::Named(Box::leak(name.to_string().into_boxed_str())),
                };
                let style = TextStyle { family, tracking: f("tracking"), ..TextStyle::new(f("size"), f("weight")).lh(f("lineHeight")) };
                let rect = [0, 1, 2, 3].map(|i| r.get(i).and_then(Value::as_f64).unwrap_or(0.0) as f32);
                let key = o.get("path").and_then(Value::as_str).unwrap_or("").to_string();
                out.push((key, text.to_string(), style, rect));
            }
            for x in o.values() {
                walk(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
        _ => {}
    }
}
