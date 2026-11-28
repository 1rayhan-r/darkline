//! Fonts a PDF names but doesn't embed, for the scripts the standard 14 can't draw: a CID font
//! of the Adobe-Japan1, GB1, CNS1 or Korea1 collection gets the system's font for that language
//! (CoreText, DirectWrite, fontconfig, Android's list, through fontique), picked by the font's
//! flags (serif, bold, italic) as Poppler and PDFium do. hayro maps the CIDs to the substitute's
//! glyphs through Unicode (the collection's UCS2 CMap). The system's font list is read on the
//! first such font and never otherwise; everything else goes to hayro's own resolver.

use fontique::{
    Attributes, Collection, CollectionOptions, FallbackKey, FontStyle, FontWeight, FontWidth,
    Language, QueryFamily, QueryStatus, Script, SourceCache,
};
use hayro_interpret::FontResolverFn;
use hayro_interpret::font::{FallbackFontQuery, FontData, FontQuery};
use hayro_interpret::hayro_cmap::CidFamily;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// What a substitute is chosen by: the language, and serif, bold, italic.
type Key = (&'static str, bool, bool, bool);

struct System {
    collection: Collection,
    sources: SourceCache,
    chosen: HashMap<Key, Option<(FontData, u32)>>,
}

static SYSTEM: OnceLock<Mutex<System>> = OnceLock::new();

/// `base`, with the system's fonts for non-embedded Chinese, Japanese and Korean fonts.
pub(crate) fn resolver(base: FontResolverFn) -> FontResolverFn {
    Arc::new(move |query| {
        if let FontQuery::Fallback(f) = query
            && let Some(found) = cjk(f)
        {
            return Some(found);
        }
        base(query)
    })
}

/// The language a CID collection is written in, and a character its fonts must have.
fn language(f: &FallbackFontQuery) -> Option<(&'static str, char)> {
    Some(match f.character_collection.as_ref()?.family {
        CidFamily::AdobeJapan1 => ("ja", 'あ'),
        CidFamily::AdobeGB1 => ("zh-CN", '中'),
        CidFamily::AdobeCNS1 => ("zh-TW", '體'),
        CidFamily::AdobeKorea1 => ("ko", '한'),
        _ => return None,
    })
}

/// Names of CJK serif designs (Mincho, Song, Ming, Myeongjo, Batang), as against Gothic and Hei,
/// in a family's or a PDF font's name (KozMinPr6N, Ryumin, STSong, MSung), as Poppler reads them.
fn serif_name(name: &str) -> bool {
    let f = name.to_ascii_lowercase();
    ["serif", "mincho", "minpr", "heiseimin", "ryumin", "song", "ming", "sung", "myeong", "myungjo", "batang", "明朝"].iter().any(|n| f.contains(n)) && !f.contains("sans")
}

fn cjk(f: &FallbackFontQuery) -> Option<(FontData, u32)> {
    let (lang, probe) = language(f)?;
    let bold = f.is_bold || f.font_weight >= 600;
    let serif = f.is_serif || [&f.post_script_name, &f.font_name, &f.font_family].iter().any(|n| n.as_deref().is_some_and(serif_name));
    let key = (lang, serif, bold, f.is_italic);
    let system = SYSTEM.get_or_init(|| {
        Mutex::new(System { collection: Collection::new(CollectionOptions { shared: false, system_fonts: true }), sources: SourceCache::default(), chosen: HashMap::new() })
    });
    let mut s = system.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = s.chosen.get(&key) {
        return found.clone();
    }
    let System { collection, sources, chosen } = &mut *s;
    let fallback = FallbackKey::new(Script::from_bytes(*b"Hani"), Language::parse(lang).ok().as_ref());
    let mut families: Vec<_> = collection.fallback_families(fallback).collect();
    // The flags' design first: serif families for a serif font, the others otherwise.
    families.sort_by_key(|id| collection.family_name(*id).is_some_and(serif_name) != serif);
    let mut query = collection.query(sources);
    query.set_families(families.into_iter().map(QueryFamily::Id));
    let style = if f.is_italic { FontStyle::Italic } else { FontStyle::Normal };
    query.set_attributes(Attributes::new(FontWidth::NORMAL, style, if bold { FontWeight::BOLD } else { FontWeight::NORMAL }));
    let mut found = None;
    query.matches_with(|font| {
        if font.charmap().is_some_and(|c| c.map(probe).is_some()) {
            found = Some((Arc::new(font.blob.clone()) as FontData, font.index));
            QueryStatus::Stop
        } else {
            QueryStatus::Continue
        }
    });
    chosen.insert(key, found.clone());
    found
}

#[cfg(test)]
mod tests {
    use crate::{CancelToken, Document, RenderRequest};

    /// A page of Japanese in KozMinPr6N, not embedded, encoded UniJIS-UCS2-H: にばい偞を.
    fn japanese() -> Vec<u8> {
        let content = "BT /F1 40 Tf 10 20 Td <306B30703044505E3092> Tj ET";
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 80] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type0 /BaseFont /KozMinPr6N-Regular /Encoding /UniJIS-UCS2-H /DescendantFonts [6 0 R] >>".to_string(),
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /KozMinPr6N-Regular /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >> /FontDescriptor 7 0 R >>".to_string(),
            "<< /Type /FontDescriptor /FontName /KozMinPr6N-Regular /Flags 4 /FontBBox [0 -120 1000 880] /ItalicAngle 0 /Ascent 880 /Descent -120 /CapHeight 700 /StemV 80 >>".to_string(),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = vec![];
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF", objs.len() + 1).as_bytes());
        out
    }

    #[test]
    fn a_non_embedded_japanese_font_draws_with_the_systems() {
        let doc = Document::from_bytes(japanese(), None).unwrap();
        assert_eq!(doc.text_page(0).unwrap().text().replace(' ', ""), "にばい偞を");
        let query = hayro_interpret::font::FallbackFontQuery {
            character_collection: Some(hayro_interpret::hayro_cmap::CharacterCollection { family: hayro_interpret::hayro_cmap::CidFamily::AdobeJapan1, supplement: 6 }),
            ..Default::default()
        };
        if super::cjk(&query).is_none() {
            eprintln!("no Japanese system font: only the text is checked");
            return;
        }
        let bm = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
        // Ink in each of the five 40 pt cells along the baseline.
        for cell in 0..5u32 {
            let ink = (10 + cell * 40..10 + cell * 40 + 40).flat_map(|x| (20..60u32).map(move |y| (x, y))).filter(|&(x, y)| bm.data[((y * bm.width + x) * 4) as usize] < 128).count();
            assert!(ink > 20, "cell {cell}: {ink} dark pixels");
        }
    }
}
