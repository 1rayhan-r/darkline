use crate::OcrError;

/// A borrowed RGBA8 image (straight alpha; transparent pixels count as white).
#[derive(Clone, Copy, Debug)]
pub struct ImageRef<'a> {
    data: &'a [u8],
    width: u32,
    height: u32,
    stride: usize,
}

/// Integer pixel rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl<'a> ImageRef<'a> {
    /// `stride` is bytes per row (at least `width * 4`).
    pub fn new(data: &'a [u8], width: u32, height: u32, stride: usize) -> Result<Self, OcrError> {
        if width == 0 || height == 0 {
            return Err(OcrError::InvalidImage("empty image".into()));
        }
        if stride < width as usize * 4 {
            return Err(OcrError::InvalidImage(format!("stride {stride} < width*4")));
        }
        let need = (height as usize - 1) * stride + width as usize * 4;
        if data.len() < need {
            return Err(OcrError::InvalidImage(format!("buffer is {} bytes, need {need}", data.len())));
        }
        Ok(ImageRef { data, width, height, stride })
    }

    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn stride(&self) -> usize {
        self.stride
    }
    /// Raw bytes, starting at the first pixel. Rows are `stride` apart.
    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    #[inline]
    pub fn row(&self, y: u32) -> &'a [u8] {
        let o = y as usize * self.stride;
        &self.data[o..o + self.width as usize * 4]
    }

    /// Zero-copy sub-image. The rectangle is clamped to the image.
    pub fn crop(&self, r: PixelRect) -> ImageRef<'a> {
        let x = r.x.min(self.width - 1);
        let y = r.y.min(self.height - 1);
        let w = r.width.min(self.width - x).max(1);
        let h = r.height.min(self.height - y).max(1);
        let o = y as usize * self.stride + x as usize * 4;
        let end = o + (h as usize - 1) * self.stride + w as usize * 4;
        ImageRef { data: &self.data[o..end], width: w, height: h, stride: self.stride }
    }

    /// Opaque RGB of a pixel, alpha composited over white.
    #[inline]
    pub fn rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let o = y as usize * self.stride + x as usize * 4;
        let p = &self.data[o..o + 4];
        if p[3] == 255 {
            [p[0], p[1], p[2]]
        } else {
            let a = p[3] as u32;
            let f = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
            [f(p[0]), f(p[1]), f(p[2])]
        }
    }

    /// Bilinear sample of RGB at a fractional position (pixel centres at +0.5).
    #[inline]
    pub(crate) fn sample(&self, x: f32, y: f32) -> [f32; 3] {
        let fx = (x - 0.5).clamp(0.0, (self.width - 1) as f32);
        let fy = (y - 0.5).clamp(0.0, (self.height - 1) as f32);
        let x0 = fx.floor() as u32;
        let y0 = fy.floor() as u32;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let p00 = self.rgb(x0, y0);
        let p10 = self.rgb(x1, y0);
        let p01 = self.rgb(x0, y1);
        let p11 = self.rgb(x1, y1);
        let mut out = [0f32; 3];
        for c in 0..3 {
            let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
            let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
            out[c] = top * (1.0 - ty) + bot * ty;
        }
        out
    }

    /// Resize to `w` x `h` RGB (area average when shrinking, bilinear when growing).
    pub(crate) fn resize_rgb(&self, w: u32, h: u32) -> Vec<[u8; 3]> {
        use rayon::prelude::*;
        let sx = self.width as f32 / w as f32;
        let sy = self.height as f32 / h as f32;
        let mut out = vec![[0u8; 3]; w as usize * h as usize];
        out.par_chunks_mut(w as usize).enumerate().for_each(|(oy, row)| {
            for (ox, px) in row.iter_mut().enumerate() {
                if sx > 1.0 || sy > 1.0 {
                    let x0 = (ox as f32 * sx) as u32;
                    let x1 = (((ox + 1) as f32 * sx).ceil() as u32).clamp(x0 + 1, self.width);
                    let y0 = (oy as f32 * sy) as u32;
                    let y1 = (((oy + 1) as f32 * sy).ceil() as u32).clamp(y0 + 1, self.height);
                    let mut acc = [0u32; 3];
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let p = self.rgb(x, y);
                            acc[0] += p[0] as u32;
                            acc[1] += p[1] as u32;
                            acc[2] += p[2] as u32;
                        }
                    }
                    let n = (x1 - x0) * (y1 - y0);
                    *px = [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8];
                } else {
                    let s = self.sample((ox as f32 + 0.5) * sx, (oy as f32 + 0.5) * sy);
                    *px = [s[0] as u8, s[1] as u8, s[2] as u8];
                }
            }
        });
        out
    }

    pub fn to_owned(&self) -> OwnedImage {
        let mut data = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        for y in 0..self.height {
            data.extend_from_slice(self.row(y));
        }
        OwnedImage { data, width: self.width, height: self.height }
    }

    /// 8-bit luminance.
    pub fn to_gray(&self) -> GrayImage {
        use rayon::prelude::*;
        let mut data = vec![0u8; self.width as usize * self.height as usize];
        data.par_chunks_mut(self.width as usize).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let [r, g, b] = self.rgb(x as u32, y as u32);
                *v = ((r as u32 * 77 + g as u32 * 150 + b as u32 * 29) >> 8) as u8;
            }
        });
        GrayImage { width: self.width, height: self.height, data }
    }
}

/// An owned, tightly packed RGBA8 image.
#[derive(Clone, Debug)]
pub struct OwnedImage {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl OwnedImage {
    pub fn new(data: Vec<u8>, width: u32, height: u32) -> Result<Self, OcrError> {
        ImageRef::new(&data, width, height, width as usize * 4)?;
        Ok(OwnedImage { data, width, height })
    }

    /// Convert from BGRA8 (as many PDF renderers produce), optionally with
    /// premultiplied alpha.
    pub fn from_bgra(data: &[u8], width: u32, height: u32, stride: usize, premultiplied: bool) -> Result<Self, OcrError> {
        let src = ImageRef::new(data, width, height, stride)?;
        let mut out = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for p in src.row(y).chunks_exact(4) {
                let (b, g, r, a) = (p[0], p[1], p[2], p[3]);
                let un = |c: u8| if premultiplied && a > 0 && a < 255 { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 } else { c };
                out.extend_from_slice(&[un(r), un(g), un(b), a]);
            }
        }
        Ok(OwnedImage { data: out, width, height })
    }

    pub fn as_ref(&self) -> ImageRef<'_> {
        ImageRef { data: &self.data, width: self.width, height: self.height, stride: self.width as usize * 4 }
    }

    /// Rotate clockwise by `quarter_turns` * 90 degrees.
    pub fn rotate(&self, quarter_turns: u32) -> OwnedImage {
        let (w, h) = (self.width as usize, self.height as usize);
        let q = quarter_turns % 4;
        if q == 0 {
            return self.clone();
        }
        let (nw, nh) = if q % 2 == 1 { (h, w) } else { (w, h) };
        let mut out = vec![0u8; nw * nh * 4];
        for y in 0..h {
            for x in 0..w {
                let (nx, ny) = match q {
                    1 => (h - 1 - y, x),
                    2 => (w - 1 - x, h - 1 - y),
                    _ => (y, w - 1 - x),
                };
                let s = (y * w + x) * 4;
                let d = (ny * nw + nx) * 4;
                out[d..d + 4].copy_from_slice(&self.data[s..s + 4]);
            }
        }
        OwnedImage { data: out, width: nw as u32, height: nh as u32 }
    }
}

/// 8-bit grayscale image.
#[derive(Clone, Debug)]
pub struct GrayImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl GrayImage {
    #[inline]
    pub fn get(&self, x: u32, y: u32) -> u8 {
        self.data[y as usize * self.width as usize + x as usize]
    }

    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let fx = (x - 0.5).clamp(0.0, (self.width - 1) as f32);
        let fy = (y - 0.5).clamp(0.0, (self.height - 1) as f32);
        let x0 = fx.floor() as u32;
        let y0 = fy.floor() as u32;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let top = self.get(x0, y0) as f32 * (1.0 - tx) + self.get(x1, y0) as f32 * tx;
        let bot = self.get(x0, y1) as f32 * (1.0 - tx) + self.get(x1, y1) as f32 * tx;
        top * (1.0 - ty) + bot * ty
    }
}
