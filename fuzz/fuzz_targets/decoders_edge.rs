#![no_main]
use hayro_syntax::object::stream::ImageDecodeParams;
use hayro_syntax::object::Stream;
use hayro_syntax::Pdf;
use libfuzzer_sys::fuzz_target;
use std::sync::Arc;

const FILTERS: &[&str] = &[
    "/FlateDecode",
    "/LZWDecode",
    "/RunLengthDecode",
    "/ASCIIHexDecode",
    "/ASCII85Decode",
    "/CCITTFaxDecode",
    "/JBIG2Decode",
    "/DCTDecode",
    "/JPXDecode",
];

fuzz_target!(|data: &[u8]| {
    if data.len() < 14 || data.len() > 65536 {
        return;
    }
    hayro_syntax::set_max_decoded_len(16 << 20);

    let f1 = FILTERS[(data[0] as usize) % FILTERS.len()];
    let chain_len = ((data[1] as usize) % 3) + 1; // 1..=3 chained filters
    let f2 = FILTERS[(data[2] as usize) % FILTERS.len()];
    let f3 = FILTERS[(data[3] as usize) % FILTERS.len()];
    let w = u16::from_le_bytes([data[4], data[5]]) as u32; // includes 0!
    let h = u16::from_le_bytes([data[6], data[7]]) as u32; // includes 0!
    let bpc = data[8] % 40; // includes 0, 1, 2, 4, 8, 16, 32!
    let colors = data[9]; // 0..=255!
    let predictor = data[10] % 20;
    let k_val = (data[11] as i8) as i32;
    let flags = data[12];
    let is_indexed = (flags & 1) != 0;
    let black_is_1 = (flags & 2) != 0;
    let num_comp = if (flags & 4) != 0 { Some(data[13] % 8) } else { None };
    let payload = &data[14..];

    let mk_dp = |f: &str| -> String {
        match f {
            "/FlateDecode" | "/LZWDecode" => format!(
                "<</Predictor {} /Columns {} /Colors {} /BitsPerComponent {}>>",
                predictor, w, colors, bpc
            ),
            "/CCITTFaxDecode" => format!(
                "<</K {} /Columns {} /Rows {} /BlackIs1 {}>>",
                k_val,
                w,
                h,
                if black_is_1 { "true" } else { "false" }
            ),
            _ => "<<>>".to_string(),
        }
    };

    let (filter_str, dp_str) = if chain_len == 1 {
        (f1.to_string(), mk_dp(f1))
    } else if chain_len == 2 {
        (format!("[{} {}]", f1, f2), format!("[{} {}]", mk_dp(f1), mk_dp(f2)))
    } else {
        (
            format!("[{} {} {}]", f1, f2, f3),
            format!("[{} {} {}]", mk_dp(f1), mk_dp(f2), mk_dp(f3)),
        )
    };

    let header = format!(
        "%PDF-1.7
1 0 obj
<</Filter {} /DecodeParms {} /Length {}>>
stream
",
        filter_str,
        dp_str,
        payload.len()
    );
    let mut pdf_bytes = Vec::with_capacity(header.len() + payload.len() + 256);
    pdf_bytes.extend_from_slice(header.as_bytes());
    pdf_bytes.extend_from_slice(payload);
    pdf_bytes.extend_from_slice(b"
endstream
endobj
");
    let obj2_real = pdf_bytes.len();
    pdf_bytes.extend_from_slice(b"2 0 obj
<</Type /Catalog /Pages 3 0 R>>
endobj
");
    let obj3_real = pdf_bytes.len();
    pdf_bytes.extend_from_slice(b"3 0 obj
<</Type /Pages /Kids [] /Count 0>>
endobj
");
    let xref_off = pdf_bytes.len();
    let xref = format!(
        "xref
0 4
0000000000 65535 f 
0000000009 00000 n 
{:010} 00000 n 
{:010} 00000 n 
trailer
<</Size 4 /Root 2 0 R>>
startxref
{}
%%EOF
",
        obj2_real, obj3_real, xref_off
    );
    pdf_bytes.extend_from_slice(xref.as_bytes());

    if let Ok(pdf) = Pdf::new(Arc::new(pdf_bytes)) {
        if let Some(stream) = pdf.xref().get::<Stream<'_>>(hayro_syntax::object::ObjectIdentifier::new(1, 0)) {
            let params = ImageDecodeParams {
                is_indexed,
                bpc: Some(bpc),
                num_components: num_comp,
                target_dimension: None,
                width: w,
                height: h,
            };
            let _ = stream.decoded_image(&params);
        }
    }
});
