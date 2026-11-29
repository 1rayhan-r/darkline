//! JPEGs drawn in their own colours: ones with a scan per component (Y, then Cb, then Cr), as
//! jpeg-encoder writes when its Huffman tables are optimised (the scanner's colour pages), at
//! quality 90 (4:4:4) and 70 (4:2:0: the luma sampled 2 x 2, the chroma an odd width). zune-jpeg
//! decoded half a 4:2:0 image's luma rows, and switched scans at the marker it read ahead to while
//! a scan's last rows were still to decode: green stripes.

use reader_core::{CancelToken, Document, RenderRequest};

fn pdf_with_jpeg(jpeg: &[u8], w: u32, h: u32) -> Vec<u8> {
    let draw = format!("q {w} 0 0 {h} 0 0 cm /I Do Q");
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents 4 0 R /Resources << /XObject << /I 5 0 R >> >> >>").into_bytes(),
        format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).into_bytes(),
    ];
    let mut im = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n", jpeg.len()).into_bytes();
    im.extend_from_slice(jpeg);
    im.extend_from_slice(b"\nendstream");
    objs.push(im);
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

#[test]
fn jpegs_with_a_scan_per_component_draw_their_colours() {
    // A warm paper colour above, a blue band below: 70 x 54 pixels (chroma 35 wide).
    let (w, h) = (70u32, 54u32);
    let colour = |y: u32| if y < 30 { [236u8, 230, 214] } else { [40u8, 60, 170] };
    let rgb: Vec<u8> = (0..w * h).flat_map(|i| colour(i / w)).collect();
    for quality in [90, 70] {
    let mut jpeg = Vec::new();
    let mut e = jpeg_encoder::Encoder::new(&mut jpeg, quality);
    e.set_optimized_huffman_tables(true);
    e.encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    // One component in its first scan: the layout that broke.
    let sos = jpeg.windows(2).position(|m| m == [0xff, 0xda]).unwrap();
    assert_eq!(jpeg[sos + 4], 1, "jpeg-encoder no longer writes a scan per component: this test no longer tests it");
    let doc = Document::from_bytes(pdf_with_jpeg(&jpeg, w, h), None).unwrap();
    for scale in [1.0, 0.5] {
        let b = doc.render(&RenderRequest::page(0, scale), &CancelToken::new()).unwrap();
        for (y, want) in [(10u32, colour(10)), (20, colour(20)), (44, colour(44))] {
            let (px, py) = ((35.0 * scale) as u32, (y as f32 * scale) as u32);
            let p = &b.data[((py * b.width + px) * 4) as usize..][..3];
            assert!(p.iter().zip(want).all(|(a, b)| (*a as i32 - b as i32).abs() <= 12), "quality {quality} at {scale}x, row {y}: {p:?}, not {want:?}");
        }
    }
    }
}
