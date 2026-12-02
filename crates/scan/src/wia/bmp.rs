//! The BMP files WIA hands over (every WIA 2.0 driver writes them) as raw pixels, lossless:
//! 1-bit as black and white (its palette says which bit is black), 8-bit as grey (a grey
//! palette) or colour, 24- and 32-bit as colour; bottom-up or top-down. A page cut short (a
//! driver stopped) keeps the rows it has.

use crate::{Format, Image, Pixels};

/// Pixels a page may have: past this it's refused rather than allocated.
const MAX_PIXELS: u64 = 1 << 28;

pub fn decode(b: &[u8]) -> Option<Image> {
    let u16at = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
    let u32at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    if b.get(..2)? != b"BM" {
        return None;
    }
    let (offset, header) = (u32at(10)? as usize, u32at(14)? as usize);
    let (w, h) = (u32at(18)? as i32, u32at(22)? as i32);
    let (bpp, compression, colours) = (u16at(28)?, u32at(30)?, u32at(46)?);
    // Uncompressed; 32-bit with bitfields is BGRX as well.
    if !(compression == 0 || (compression == 3 && bpp == 32)) || w <= 0 {
        return None;
    }
    let width = w as u32;
    let stride = (width as usize * bpp as usize).div_ceil(32) * 4;
    let rows = b.len().saturating_sub(offset) / stride.max(1);
    // Height 0: a feeder page of a length the driver didn't know when it began.
    let height = if h == 0 { rows } else { (h.unsigned_abs() as usize).min(rows) } as u32;
    if height == 0 || width as u64 * height as u64 > MAX_PIXELS {
        return None;
    }
    let top_down = h < 0;
    let palette: Vec<[u8; 3]> = if bpp <= 8 {
        let n = if colours == 0 { 1usize << bpp } else { colours as usize };
        (0..n).map_while(|i| b.get(14 + header + 4 * i..14 + header + 4 * i + 3).map(|c| [c[2], c[1], c[0]])).collect()
    } else {
        Vec::new()
    };
    let row = |y: u32| {
        let at = offset + stride * if top_down { y } else { height - 1 - y } as usize;
        &b[at..at + stride]
    };
    let luma = |c: [u8; 3]| (c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114) / 1000;
    let (pixels, data) = match bpp {
        1 => {
            // Ours has 1 black: flip the bits when index 1 is the lighter colour.
            let flip = palette.len() >= 2 && luma(palette[1]) > luma(palette[0]);
            let n = Pixels::Bilevel.row_bytes(width);
            (Pixels::Bilevel, (0..height).flat_map(|y| row(y)[..n].iter().map(move |&v| if flip { !v } else { v })).collect())
        }
        8 if palette.iter().all(|c| c[0] == c[1] && c[1] == c[2]) => {
            let grey = |i: u8| palette.get(i as usize).map_or(i, |c| c[0]);
            (Pixels::Grey8, (0..height).flat_map(|y| row(y)[..width as usize].iter().map(move |&i| grey(i))).collect())
        }
        8 => {
            let colour = |i: u8| palette.get(i as usize).copied().unwrap_or([i; 3]);
            (Pixels::Rgb8, (0..height).flat_map(|y| row(y)[..width as usize].iter().flat_map(move |&i| colour(i))).collect())
        }
        24 | 32 => {
            let step = bpp as usize / 8;
            (Pixels::Rgb8, (0..height).flat_map(|y| row(y)[..step * width as usize].chunks_exact(step).flat_map(|p| [p[2], p[1], p[0]])).collect())
        }
        _ => return None,
    };
    Some(Image { format: Format::Raw(pixels), width, height, data })
}
