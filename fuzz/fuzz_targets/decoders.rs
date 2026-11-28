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
    if data.len() < 8 || data.len() > 512 * 1024 {
        return;
    }
    // Use a tighter per-stream cap inside the raw decoder fuzzer to prevent trivial
    // 512 MiB allocations from masking real logic bugs/panics/OOM bypasses.
    hayro_syntax::set_max_decoded_len(16 << 20);

    let filter_idx = (data[0] as usize) % FILTERS.len();
    let filter = FILTERS[filter_idx];
    let w = (u16::from_le_bytes([data[1], data[2]]) as u32).max(1);
    let h = (u16::from_le_bytes([data[3], data[4]]) as u32).max(1);
    let bpc_choices: [u8; 4] = [1, 2, 4, 8];
    let bpc = bpc_choices[(data[5] as usize) % bpc_choices.len()];
    let pred_choices: [u8; 7] = [1, 2, 10, 11, 12, 13, 15];
    let predictor = pred_choices[(data[6] as usize) % pred_choices.len()];
    let k_val = (data[7] as i8) as i32;
    let payload = &data[8..];

    let dp = match filter {
        "/FlateDecode" | "/LZWDecode" => format!(
            "/DecodeParms <</Predictor {} /Columns {} /Colors 1 /BitsPerComponent {}>>",
            predictor,
            (w.min(4096)),
            bpc
        ),
        "/CCITTFaxDecode" => format!(
            "/DecodeParms <</K {} /Columns {} /Rows {}>>",
            k_val.clamp(-1, 4),
            w.min(8192),
            h.min(8192)
        ),
        _ => String::new(),
    };

    let header = format!(
        "%PDF-1.7
1 0 obj
<</Filter {} {} /Length {}>>
stream
",
        filter,
        dp,
        payload.len()
    );
    let footer = b"
endstream
endobj
2 0 obj
<</Type /Catalog /Pages 3 0 R>>
endobj
3 0 obj
<</Type /Pages /Kids [] /Count 0>>
endobj
xref
0 4
0000000000 65535 f 
";
    let mut pdf_bytes = Vec::with_capacity(header.len() + payload.len() + footer.len() + 128);
    pdf_bytes.extend_from_slice(header.as_bytes());
    pdf_bytes.extend_from_slice(payload);
    let obj1_off = 9usize;
    let obj2_off = header.len() + payload.len() + 18;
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
{:010} 00000 n 
{:010} 00000 n 
{:010} 00000 n 
trailer
<</Size 4 /Root 2 0 R>>
startxref
{}
%%EOF
",
        obj1_off, obj2_real, obj3_real, xref_off
    );
    pdf_bytes.extend_from_slice(xref.as_bytes());
    let _ = obj2_off;

    if let Ok(pdf) = Pdf::new(Arc::new(pdf_bytes)) {
        if let Some(stream) = pdf.xref().get::<Stream<'_>>(hayro_syntax::object::ObjectIdentifier::new(1, 0)) {
            let params = ImageDecodeParams {
                is_indexed: false,
                bpc: Some(bpc),
                num_components: Some(1),
                target_dimension: None,
                width: w,
                height: h,
            };
            let _ = stream.decoded_image(&params);
        }
    }
});
