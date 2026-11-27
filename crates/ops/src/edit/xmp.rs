//! Keeping a document's XMP packet in step with its info dictionary: readers that find XMP
//! (Acrobat, macOS) show its title, author, subject and keywords rather than the info
//! dictionary's, so changing only one would show the old values there. Only the properties
//! changed are touched; everything else in the packet (PDF/A identification, custom schemas)
//! stays as it was.

/// The XMP property each info key maps to: namespace prefix, its URI, the name, and how the
/// value is held (`Alt` a language alternative, `Seq` an ordered list, `Text` plain).
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Alt,
    Seq,
    Text,
}

fn property(info_key: &str) -> Option<(&'static str, &'static str, &'static str, Shape)> {
    const DC: &str = "http://purl.org/dc/elements/1.1/";
    const PDF: &str = "http://ns.adobe.com/pdf/1.3/";
    const XMP: &str = "http://ns.adobe.com/xap/1.0/";
    Some(match info_key {
        "Title" => ("dc", DC, "title", Shape::Alt),
        "Author" => ("dc", DC, "creator", Shape::Seq),
        "Subject" => ("dc", DC, "description", Shape::Alt),
        "Keywords" => ("pdf", PDF, "Keywords", Shape::Text),
        "Producer" => ("pdf", PDF, "Producer", Shape::Text),
        "Creator" => ("xmp", XMP, "CreatorTool", Shape::Text),
        "CreationDate" => ("xmp", XMP, "CreateDate", Shape::Text),
        "ModDate" => ("xmp", XMP, "ModifyDate", Shape::Text),
        _ => return None,
    })
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The packet with the info keys in `changes` set (dates as ISO 8601) or removed. `None` when the
/// packet has no `rdf:Description` to hold them (it's left alone then).
pub fn update(packet: &str, changes: &[(&str, Option<&str>)]) -> Option<String> {
    let mut out = packet.to_string();
    for (key, value) in changes {
        let Some((prefix, uri, name, shape)) = property(key) else { continue };
        out = set(&out, prefix, uri, name, shape, *value)?;
    }
    Some(out)
}

fn set(x: &str, prefix: &str, uri: &str, name: &str, shape: Shape, value: Option<&str>) -> Option<String> {
    let q = format!("{prefix}:{name}");
    let mut x = remove(x, &q);
    let Some(v) = value else { return Some(x) };
    let v = escape(v);
    let inner = match shape {
        Shape::Alt => format!("<rdf:Alt><rdf:li xml:lang=\"x-default\">{v}</rdf:li></rdf:Alt>"),
        Shape::Seq => format!("<rdf:Seq><rdf:li>{v}</rdf:li></rdf:Seq>"),
        Shape::Text => v,
    };
    let element = format!("<{q}>{inner}</{q}>");
    // Into the first description, declaring the namespace there when the packet doesn't.
    let open = x.find("<rdf:Description")?;
    let end = open + x[open..].find('>')?;
    let self_closing = x[..end].ends_with('/');
    let declared = x.contains(&format!("xmlns:{prefix}="));
    let tag_end = if self_closing { end - 1 } else { end };
    let mut tag = x[open..tag_end].to_string();
    if !declared {
        tag.push_str(&format!(" xmlns:{prefix}=\"{uri}\""));
    }
    if self_closing {
        x.replace_range(open..=end, &format!("{tag}>{element}</rdf:Description>"));
    } else {
        x.replace_range(open..=end, &format!("{tag}>{element}"));
    }
    Some(x)
}

/// Every occurrence of property `q` taken out: as an element (`<q>…</q>` or `<q/>`) or as
/// an attribute of a description (`q="…"`).
fn remove(x: &str, q: &str) -> String {
    let mut x = x.to_string();
    let open = format!("<{q}");
    let close = format!("</{q}>");
    while let Some(a) = find_tag(&x, &open) {
        let Some(gt) = x[a..].find('>').map(|i| a + i) else { break };
        let b = if x[..gt].ends_with('/') { gt + 1 } else { x[gt..].find(&close).map_or(gt + 1, |i| gt + i + close.len()) };
        x.replace_range(a..b, "");
    }
    for quote in ['"', '\''] {
        let attr = format!(" {q}={quote}");
        while let Some(a) = x.find(&attr) {
            let Some(b) = x[a + attr.len()..].find(quote).map(|i| a + attr.len() + i + 1) else { break };
            x.replace_range(a..b, "");
        }
    }
    x
}

/// `<q` followed by the end of the name (not `<dc:titleFoo`).
fn find_tag(x: &str, open: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(i) = x[from..].find(open) {
        let at = from + i;
        match x[at + open.len()..].chars().next() {
            Some('>' | '/' | ' ' | '\t' | '\n' | '\r') => return Some(at),
            _ => from = at + open.len(),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::update;

    const PACKET: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:pdf="http://ns.adobe.com/pdf/1.3/" pdf:Keywords="old, words" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" pdfaid:part="2"><dc:title><rdf:Alt><rdf:li xml:lang="x-default">Old title</rdf:li></rdf:Alt></dc:title><dc:format>application/pdf</dc:format></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#;

    #[test]
    fn changes_only_what_it_is_told() {
        let x = update(PACKET, &[("Title", Some("New & <better>")), ("Keywords", Some("a, b")), ("Author", Some("Ada"))]).unwrap();
        assert!(x.contains(r#"<dc:title><rdf:Alt><rdf:li xml:lang="x-default">New &amp; &lt;better&gt;</rdf:li></rdf:Alt></dc:title>"#));
        assert!(!x.contains("Old title") && !x.contains("old, words"));
        assert!(x.contains("<pdf:Keywords>a, b</pdf:Keywords>"));
        assert!(x.contains("<dc:creator><rdf:Seq><rdf:li>Ada</rdf:li></rdf:Seq></dc:creator>"));
        // Untouched: the format, the PDF/A part, the packet's wrapper.
        assert!(x.contains("<dc:format>application/pdf</dc:format>") && x.contains(r#"pdfaid:part="2""#) && x.ends_with(r#"<?xpacket end="w"?>"#));
    }

    #[test]
    fn removes_and_declares() {
        let x = update(PACKET, &[("Title", None), ("Creator", Some("Tool"))]).unwrap();
        assert!(!x.contains("dc:title"));
        assert!(x.contains(r#"xmlns:xmp="http://ns.adobe.com/xap/1.0/""#) && x.contains("<xmp:CreatorTool>Tool</xmp:CreatorTool>"));
        let bare = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""/></rdf:RDF></x:xmpmeta>"#;
        let y = update(bare, &[("Subject", Some("S"))]).unwrap();
        assert!(y.contains(r#"<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:description>"#) && y.contains("</dc:description></rdf:Description>"));
        assert!(update("<x:xmpmeta/>", &[("Title", Some("T"))]).is_none());
    }
}
