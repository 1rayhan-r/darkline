//! reader_flow_copy: reading mode's copy rules, the same on every platform. Paragraphs a blank line
//! apart, a list's markers, a table as tab-separated rows whose empty and covered cells keep their
//! columns; places by block, piece and UTF-16 offset; the whole document with page count 0.

use super::*;

/// Two paragraphs (the first with an é: UTF-16 offsets aren't bytes), a bullet list, and a ruled
/// table: Name | Q1 | Q2, then A | (empty) | 2, then B | both (over Q1 and Q2: no rule between).
fn doc() -> Vec<u8> {
    let mut c = vec!["0.5 w".to_string()];
    for y in [600, 580, 560, 540] {
        c.push(format!("72 {y} m 372 {y} l S"));
    }
    for x in [72, 172, 372] {
        c.push(format!("{x} 540 m {x} 600 l S"));
    }
    c.push("272 560 m 272 600 l S".into());
    for (x, y, s) in [(72, 720, "Caf\\351 first paragraph."), (72, 690, "Second paragraph here."), (72, 660, "\\225 first item"), (72, 645, "\\225 second item"), (76, 586, "Name"), (176, 586, "Q1"), (276, 586, "Q2"), (76, 566, "A"), (276, 566, "2"), (76, 546, "B"), (176, 546, "both")] {
        c.push(format!("BT /F1 11 Tf {x} {y} Td ({s}) Tj ET"));
    }
    let content = c.join("\n");
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
    ])
}

fn place(page_count: u32, block: u32, piece: u32, offset: u32) -> ReaderFlowPlace {
    ReaderFlowPlace { first_page: 0, page_count, block, piece, offset }
}

unsafe fn copy(d: *const ReaderDocument, from: ReaderFlowPlace, to: ReaderFlowPlace) -> String {
    let mut t = ptr::null_mut();
    assert_eq!(unsafe { reader_flow_copy(d, from, to, ptr::null(), &mut t, ptr::null_mut()) }, ReaderStatus::Ok);
    string(t)
}

unsafe fn copy_html(d: *const ReaderDocument, from: ReaderFlowPlace, to: ReaderFlowPlace) -> String {
    let (mut t, mut h) = (ptr::null_mut(), ptr::null_mut());
    assert_eq!(unsafe { reader_flow_copy(d, from, to, ptr::null(), &mut t, &mut h) }, ReaderStatus::Ok);
    string(t);
    string(h)
}

#[test]
fn copying_reading_text_joins_paragraphs_lists_and_tables_as_every_platform_does() {
    let (s, d) = open(&doc());
    assert_eq!(s, ReaderStatus::Ok);
    unsafe {
        // The blocks the places below name: the page's start, two paragraphs, the list, the table.
        let mut t = ptr::null_mut();
        assert_eq!(reader_flow(d, 0, 1, ptr::null(), &mut t), ReaderStatus::Ok);
        let flow: serde_json::Value = serde_json::from_str(&string(t)).unwrap();
        let kinds: Vec<&str> = flow["blocks"].as_array().unwrap().iter().map(|b| b["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["page", "para", "para", "list", "table"]);
        // The table's grid as a reading view sets it: every column kept; the empty cell a cell;
        // "both" over the last two columns, the cell it covers not one.
        let table = &flow["blocks"][4];
        assert_eq!(table["kept"], serde_json::json!([0, 1, 2]));
        let cells: Vec<(u64, u64, u64, u64, &str)> = table["cells"].as_array().unwrap().iter().map(|c| (c["row"].as_u64().unwrap(), c["rows"].as_u64().unwrap(), c["at"].as_u64().unwrap(), c["cols"].as_u64().unwrap(), c["text"].as_str().unwrap())).collect();
        assert_eq!(cells, [(0, 1, 0, 1, "Name"), (0, 1, 1, 1, "Q1"), (0, 1, 2, 1, "Q2"), (1, 1, 0, 1, "A"), (1, 1, 1, 1, ""), (1, 1, 2, 1, "2"), (2, 1, 0, 1, "B"), (2, 1, 1, 2, "both")]);

        // Everything: a blank line between blocks, the markers, the table's rows with an empty
        // cell's tab kept and the merged cell's text where it starts.
        let all = "Café first paragraph.\n\nSecond paragraph here.\n\n- first item\n- second item\n\nName\tQ1\tQ2\nA\t\t2\nB\tboth";
        assert_eq!(copy(d, place(0, 0, 0, 0), place(0, 0, 0, 0)), all);
        // The same window named at both ends, block to block.
        assert_eq!(copy(d, place(1, 0, 0, 0), place(1, u32::MAX, u32::MAX, u32::MAX)), all);

        // From after "Café " (5 UTF-16 units, 6 bytes) to the end of the table's "2" (its fifth
        // cell that holds something: Name, Q1, Q2, A, 2).
        assert_eq!(copy(d, place(1, 1, 0, 5), place(1, 4, 4, u32::MAX)), "first paragraph.\n\nSecond paragraph here.\n\n- first item\n- second item\n\nName\tQ1\tQ2\nA\t\t2");
        // Part of one list item: no marker; the item whole: its marker.
        assert_eq!(copy(d, place(1, 3, 1, 2), place(1, 3, 1, 6)), "cond");
        assert_eq!(copy(d, place(1, 3, 1, 0), place(1, 3, 1, u32::MAX)), "- second item");
        // Two cells of one row: their columns between them.
        assert_eq!(copy(d, place(1, 4, 3, 0), place(1, 4, 4, u32::MAX)), "A\t\t2");

        // The same as HTML: paragraphs, the list, the table with its header row's cells, the empty
        // cell and the merged one's colspan; part of a table keeps its grid.
        assert_eq!(
            copy_html(d, place(0, 0, 0, 0), place(0, 0, 0, 0)),
            concat!(
                "<p>Café first paragraph.</p><p>Second paragraph here.</p>",
                "<ul><li>first item</li><li>second item</li></ul>",
                "<table><tr><th>Name</th><th>Q1</th><th>Q2</th></tr><tr><td>A</td><td></td><td>2</td></tr><tr><td>B</td><td colspan=\"2\">both</td></tr></table>",
            )
        );
        assert_eq!(copy_html(d, place(1, 4, 3, 0), place(1, 4, 4, u32::MAX)), "<table><tr><td>A</td><td></td><td>2</td></tr></table>");

        // A window past the document.
        let mut t = ptr::null_mut();
        let far = ReaderFlowPlace { first_page: 3, page_count: 1, block: 0, piece: 0, offset: 0 };
        assert_eq!(reader_flow_copy(d, far, place(0, 0, 0, 0), ptr::null(), &mut t, ptr::null_mut()), ReaderStatus::PageOutOfRange);
        reader_close(d);
    }
}
