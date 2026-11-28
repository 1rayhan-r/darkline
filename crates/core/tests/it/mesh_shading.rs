//! Mesh shadings (types 4 to 7) are drawn straight into the area being painted: a mesh of
//! many patches over a page renders in bounded memory and colours its area.

use reader_core::{CancelToken, Document, RenderRequest};

/// A page filled with an `n` x `n` grid of Coons patches (shading type 6), red to blue.
fn coons_pdf(n: usize) -> Vec<u8> {
    let mut data = Vec::new();
    let s = 600.0 / n as f32;
    for i in 0..n {
        for j in 0..n {
            let (x, y) = (i as f32 * s, j as f32 * s);
            // Flag 0, then 12 points (clockwise from the bottom left), then 4 colours.
            data.push(0u8);
            let pts = [
                (x, y), (x, y + s / 3.0), (x, y + 2.0 * s / 3.0), (x, y + s),
                (x + s / 3.0, y + s), (x + 2.0 * s / 3.0, y + s), (x + s, y + s),
                (x + s, y + 2.0 * s / 3.0), (x + s, y + s / 3.0), (x + s, y),
                (x + 2.0 * s / 3.0, y), (x + s / 3.0, y),
            ];
            for (px, py) in pts {
                data.extend(((px / 1000.0 * 65535.0) as u16).to_be_bytes());
                data.extend(((py / 1000.0 * 65535.0) as u16).to_be_bytes());
            }
            let t = (i + j) as f32 / (2 * n) as f32;
            for _ in 0..4 {
                data.extend([((1.0 - t) * 255.0) as u8, 0, (t * 255.0) as u8]);
            }
        }
    }
    let shading = format!("<< /ShadingType 6 /ColorSpace /DeviceRGB /BitsPerCoordinate 16 /BitsPerComponent 8 /BitsPerFlag 8 /Decode [0 1000 0 1000 0 1 0 1 0 1] /Length {} >>", data.len());
    let content = b"/Sh0 sh";
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 600] /Resources << /Shading << /Sh0 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        [format!("<< /Length {} >>\nstream\n", content.len()).into_bytes(), content.to_vec(), b"\nendstream".to_vec()].concat(),
        [format!("{shading}\nstream\n").into_bytes(), data, b"\nendstream".to_vec()].concat(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter_mut().enumerate() {
        offs.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.append(o);
        out.extend(b"\nendobj\n");
    }
    let x = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1).bytes());
    for o in offs {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

#[test]
fn a_coons_mesh_fills_the_page() {
    let doc = Document::from_bytes(coons_pdf(40), None).unwrap();
    let bm = doc.render(&RenderRequest::page(0, 1.0), &CancelToken::new()).unwrap();
    let at = |x: u32, y: u32| {
        let i = ((y * bm.width + x) * 4) as usize;
        [bm.data[i], bm.data[i + 1], bm.data[i + 2]]
    };
    // Bottom left (page y up) is red, top right blue; nothing left white.
    let bl = at(5, bm.height - 5);
    let tr = at(bm.width - 5, 5);
    assert!(bl[0] > 200 && bl[2] < 60, "bottom left {bl:?}");
    assert!(tr[2] > 200 && tr[0] < 60, "top right {tr:?}");
    let white = bm.data.as_chunks::<4>().0.iter().filter(|p| p[0] > 250 && p[1] > 250 && p[2] > 250).count();
    assert!(white < (bm.width * bm.height / 100) as usize, "{white} white pixels");
}