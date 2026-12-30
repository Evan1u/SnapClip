//! Tightly packed BGRA8 bitmap plus PNG coding and the pixel filters we need.

use crate::core::lang::tr;
use crate::trf;
use std::io::Write;
use std::sync::Arc;

#[derive(Clone, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub bgra: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({}x{})", self.w, self.h)
    }
}

impl Image {
    pub fn new(w: u32, h: u32) -> Image {
        Image::from_vec(w, h, vec![0; w as usize * h as usize * 4])
    }

    pub fn from_vec(w: u32, h: u32, bgra: Vec<u8>) -> Image {
        assert_eq!(bgra.len(), w as usize * h as usize * 4);
        Image { w, h, bgra: Arc::new(bgra) }
    }

    pub fn stride(&self) -> usize {
        self.w as usize * 4
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.w as usize + x as usize) * 4;
        self.bgra[i..i + 4].try_into().unwrap()
    }

    /// The rectangle must lie inside the image.
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Image {
        assert!(x + w <= self.w && y + h <= self.h);
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for row in y..y + h {
            let i = (row as usize * self.w as usize + x as usize) * 4;
            out.extend_from_slice(&self.bgra[i..i + w as usize * 4]);
        }
        Image::from_vec(w, h, out)
    }

    /// Quick to make. The history makes it smaller later.
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        self.encode(png::Compression::Fast)
    }

    /// Takes several times longer than `to_png`, for about a third less.
    pub fn to_small_png(&self) -> Result<Vec<u8>, String> {
        self.encode(png::Compression::Balanced)
    }

    /// Opaque images are written as RGB, which is smaller and more compatible.
    /// Goes row by row, because a second copy of a long picture is large.
    fn encode(&self, compression: png::Compression) -> Result<Vec<u8>, String> {
        let opaque = self.bgra.chunks_exact(4).all(|px| px[3] == 255);
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, self.w, self.h);
        enc.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
        enc.set_depth(png::BitDepth::Eight);
        enc.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        enc.set_compression(compression);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        let mut stream = writer.stream_writer().map_err(|e| e.to_string())?;
        let mut line = Vec::with_capacity(self.stride());
        for row in self.bgra.chunks_exact(self.stride()) {
            line.clear();
            for px in row.chunks_exact(4) {
                line.extend_from_slice(&[px[2], px[1], px[0]]);
                if !opaque {
                    line.push(px[3]);
                }
            }
            stream.write_all(&line).map_err(|e| e.to_string())?;
        }
        stream.finish().map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }

    pub fn from_png(data: &[u8]) -> Result<Image, String> {
        let mut dec = png::Decoder::new(std::io::Cursor::new(data));
        dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = dec.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or(tr("图片过大", "the image is too large"))?];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        buf.truncate(info.buffer_size());
        let bgra = match info.color_type {
            png::ColorType::Rgba => {
                for px in buf.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                buf
            }
            png::ColorType::GrayscaleAlpha => buf
                .chunks_exact(2)
                .flat_map(|px| [px[0], px[0], px[0], px[1]])
                .collect(),
            other => return Err(trf!("不支持的 PNG 格式：{other:?}", "unsupported PNG format: {other:?}")),
        };
        Ok(Image::from_vec(info.width, info.height, bgra))
    }

    /// Averages square blocks into one pixel each, rounding the size up.
    pub fn blocks(&self, block: u32) -> Image {
        let block = block.max(1) as usize;
        let (w, h) = (self.w as usize, self.h as usize);
        let mut out = Vec::with_capacity(w.div_ceil(block) * h.div_ceil(block) * 4);
        for by in (0..h).step_by(block) {
            let y1 = (by + block).min(h);
            for bx in (0..w).step_by(block) {
                let x1 = (bx + block).min(w);
                let mut sum = [0u32; 4];
                for y in by..y1 {
                    for px in self.bgra[(y * w + bx) * 4..(y * w + x1) * 4].chunks_exact(4) {
                        for c in 0..4 {
                            sum[c] += px[c] as u32;
                        }
                    }
                }
                let n = ((y1 - by) * (x1 - bx)) as u32;
                out.extend(sum.map(|v| (v / n) as u8));
            }
        }
        Image::from_vec(w.div_ceil(block) as u32, h.div_ceil(block) as u32, out)
    }

    /// Thumbnail for lists. Very tall pictures show their beginning, because
    /// all of it would shrink to a sliver.
    pub fn preview(&self, max_w: u32, max_h: u32) -> Image {
        let h = (self.w as u64 * max_h as u64 * 2 / max_w as u64).max(1) as u32;
        if self.h > h * 2 {
            self.crop(0, 0, self.w, h / 2).thumbnail(max_w, max_h)
        } else {
            self.thumbnail(max_w, max_h)
        }
    }

    /// Box-filtered copy that fits in the given size. Never enlarges.
    pub fn thumbnail(&self, max_w: u32, max_h: u32) -> Image {
        let f = (max_w as f32 / self.w as f32).min(max_h as f32 / self.h as f32);
        if f >= 1.0 {
            return self.clone();
        }
        let w = ((self.w as f32 * f).round() as u32).max(1);
        let h = ((self.h as f32 * f).round() as u32).max(1);
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h {
            let (y0, y1) = span(y, h, self.h);
            for x in 0..w {
                let (x0, x1) = span(x, w, self.w);
                let mut sum = [0u64; 4];
                for sy in y0..y1 {
                    let row = sy as usize * self.w as usize;
                    for px in self.bgra[(row + x0 as usize) * 4..(row + x1 as usize) * 4].chunks_exact(4) {
                        for c in 0..4 {
                            sum[c] += px[c] as u64;
                        }
                    }
                }
                let n = ((y1 - y0) as u64) * ((x1 - x0) as u64);
                out.extend(sum.map(|v| (v / n) as u8));
            }
        }
        Image::from_vec(w, h, out)
    }

    /// Bilinear 2x enlargement, used to help OCR with small text.
    pub fn doubled(&self) -> Image {
        let (w, h) = (self.w as usize, self.h as usize);
        let mut out = Vec::with_capacity(self.bgra.len() * 4);
        for y in 0..h * 2 {
            let (y0, y1) = (y / 2, ((y + 1) / 2).min(h - 1));
            for x in 0..w * 2 {
                let (x0, x1) = (x / 2, ((x + 1) / 2).min(w - 1));
                for c in 0..4 {
                    let at = |x: usize, y: usize| self.bgra[(y * w + x) * 4 + c] as u32;
                    out.push(((at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1) + 2) / 4) as u8);
                }
            }
        }
        Image::from_vec(self.w * 2, self.h * 2, out)
    }
}

fn span(i: u32, n: u32, total: u32) -> (u32, u32) {
    let a = (i as u64 * total as u64 / n as u64) as u32;
    let b = ((i as u64 + 1) * total as u64 / n as u64) as u32;
    (a, b.max(a + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32, alpha: u8) -> Image {
        let v = (0..h)
            .flat_map(|y| (0..w).flat_map(move |x| [x as u8, y as u8, (x ^ y) as u8, alpha]))
            .collect();
        Image::from_vec(w, h, v)
    }

    #[test]
    fn png_roundtrip_is_lossless() {
        for alpha in [255, 128] {
            let img = gradient(97, 41, alpha);
            assert!(Image::from_png(&img.to_png().unwrap()).unwrap() == img);
            assert!(Image::from_png(&img.to_small_png().unwrap()).unwrap() == img);
        }
        assert!(Image::from_png(b"nope").is_err());
    }

    #[test]
    fn crop_picks_right_pixels() {
        let c = gradient(50, 40, 255).crop(10, 20, 5, 6);
        assert_eq!((c.w, c.h, c.pixel(0, 0)[0], c.pixel(0, 0)[1]), (5, 6, 10, 20));
    }

    #[test]
    fn pixelate_flattens_blocks() {
        let x = gradient(30, 30, 255).blocks(8);
        assert_eq!((x.w, x.h), (4, 4));
        assert_ne!(x.pixel(0, 0), x.pixel(1, 0));
        let flat = Image::from_vec(9, 9, vec![7; 9 * 9 * 4]).blocks(8);
        assert_eq!((flat.w, flat.h, flat.pixel(1, 1)), (2, 2, [7; 4]));
    }

    #[test]
    fn scaling() {
        let t = gradient(200, 100, 255).thumbnail(50, 50);
        assert_eq!((t.w, t.h), (50, 25));
        let p = Image::new(100, 5000).preview(336, 210);
        assert_eq!((p.w, p.h), (100, 62));
        let d = gradient(3, 2, 255).doubled();
        assert_eq!((d.w, d.h, d.pixel(0, 0)), (6, 4, [0, 0, 0, 255]));
    }
}
