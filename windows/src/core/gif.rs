//! A small GIF encoder for screen recordings. Each frame only holds what
//! changed, with a palette of its own, and goes straight to the file.

use std::io::{Result, Write};

/// Marks pixels that stay as they were.
const CLEAR: u8 = 255;
const COLORS: usize = 255;

struct Frame {
    /// Left, top, width, height.
    area: [u16; 4],
    palette: Vec<[u8; 3]>,
    pixels: Vec<u8>,
    delay: u32,
}

pub struct Gif<W: Write> {
    out: W,
    w: usize,
    h: usize,
    /// The previous picture, BGRA.
    shown: Vec<u8>,
    /// Written once it is known how long it stays.
    waiting: Option<Frame>,
}

impl<W: Write> Gif<W> {
    pub fn new(mut out: W, w: u16, h: u16) -> Result<Gif<W>> {
        out.write_all(b"GIF89a")?;
        out.write_all(&w.to_le_bytes())?;
        out.write_all(&h.to_le_bytes())?;
        out.write_all(&[0x70, 0, 0])?;
        // Repeat forever.
        out.write_all(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\0\0\0")?;
        Ok(Gif { out, w: w as usize, h: h as usize, shown: Vec::new(), waiting: None })
    }

    /// Adds a BGRA picture that is shown for `delay` hundredths of a second.
    pub fn frame(&mut self, bgra: &[u8], delay: u32) -> Result<()> {
        assert_eq!(bgra.len(), self.w * self.h * 4);
        let Some(area) = self.changed(bgra) else {
            self.hold(delay);
            return Ok(());
        };
        self.flush()?;
        let [x, y, w, h] = area;
        let mut colors = Vec::with_capacity(w * h);
        for row in y..y + h {
            let i = (row * self.w + x) * 4;
            let new = bgra[i..i + w * 4].chunks_exact(4);
            if self.shown.is_empty() {
                colors.extend(new.map(|c| Some([c[2], c[1], c[0]])));
            } else {
                let old = self.shown[i..i + w * 4].chunks_exact(4);
                colors.extend(new.zip(old).map(|(c, o)| (c[..3] != o[..3]).then_some([c[2], c[1], c[0]])));
            }
        }
        let (palette, pixels) = reduce(&colors);
        self.waiting = Some(Frame { area: area.map(|v| v as u16), palette, pixels, delay });
        self.shown.clear();
        self.shown.extend_from_slice(bgra);
        Ok(())
    }

    /// Shows the latest picture for longer.
    pub fn hold(&mut self, delay: u32) {
        if let Some(f) = &mut self.waiting {
            f.delay += delay;
        }
    }

    pub fn finish(mut self) -> Result<W> {
        self.flush()?;
        self.out.write_all(&[0x3B])?;
        self.out.flush()?;
        Ok(self.out)
    }

    /// The smallest rectangle around everything that differs.
    fn changed(&self, bgra: &[u8]) -> Option<[usize; 4]> {
        if self.shown.is_empty() {
            return Some([0, 0, self.w, self.h]);
        }
        let row = self.w * 4;
        let rows = || bgra.chunks_exact(row).zip(self.shown.chunks_exact(row));
        let top = rows().position(|(a, b)| a != b)?;
        let bottom = self.h - rows().rev().position(|(a, b)| a != b)?;
        let (mut left, mut right) = (self.w, 0);
        for (a, b) in rows().take(bottom).skip(top) {
            let same = |(a, b): (&[u8], &[u8])| a[..3] == b[..3];
            let pixels = || a.chunks_exact(4).zip(b.chunks_exact(4));
            if let Some(x) = pixels().take(left).position(|c| !same(c)) {
                left = x;
            }
            if let Some(x) = pixels().skip(right).rev().position(|c| !same(c)) {
                right = self.w - x;
            }
        }
        (left < right).then(|| [left, top, right - left, bottom - top])
    }

    fn flush(&mut self) -> Result<()> {
        let Some(f) = self.waiting.take() else { return Ok(()) };
        // Long still parts exceed what one frame can say; repeat an empty one.
        let first = f.delay.min(u16::MAX as u32);
        self.write(&f, first)?;
        let mut rest = f.delay - first;
        while rest > 0 {
            let delay = rest.min(u16::MAX as u32);
            let dot = Frame { area: [0, 0, 1, 1], palette: vec![[0; 3]], pixels: vec![CLEAR], delay };
            self.write(&dot, delay)?;
            rest -= delay;
        }
        Ok(())
    }

    fn write(&mut self, f: &Frame, delay: u32) -> Result<()> {
        let mut head = vec![0x21, 0xF9, 4, 0b101];
        head.extend_from_slice(&(delay as u16).to_le_bytes());
        head.extend_from_slice(&[CLEAR, 0, 0x2C]);
        head.extend(f.area.iter().flat_map(|v| v.to_le_bytes()));
        // Always 256 colors: the palette is a small part of the file.
        head.push(0x87);
        let mut table = [0u8; 768];
        for (t, c) in table.chunks_exact_mut(3).zip(&f.palette) {
            t.copy_from_slice(c);
        }
        head.extend_from_slice(&table);
        self.out.write_all(&head)?;
        compress(&mut self.out, &f.pixels)
    }
}

// MARK: colors

/// Pixels as numbers into a palette of at most 255 colors. Exact as long as
/// there are no more than that.
fn reduce(colors: &[Option<[u8; 3]>]) -> (Vec<[u8; 3]>, Vec<u8>) {
    exact(colors).unwrap_or_else(|| approximate(colors))
}

fn exact(colors: &[Option<[u8; 3]>]) -> Option<(Vec<[u8; 3]>, Vec<u8>)> {
    let mut numbers = std::collections::HashMap::new();
    let mut palette = Vec::new();
    let mut pixels = Vec::with_capacity(colors.len());
    let mut last = (None, CLEAR);
    for c in colors {
        if *c != last.0 {
            let n = match c {
                None => CLEAR,
                Some(rgb) => match numbers.get(rgb) {
                    Some(n) => *n,
                    None if palette.len() == COLORS => return None,
                    None => {
                        let n = palette.len() as u8;
                        numbers.insert(*rgb, n);
                        palette.push(*rgb);
                        n
                    }
                },
            };
            last = (*c, n);
        }
        pixels.push(last.1);
    }
    Some((palette, pixels))
}

/// Similar colors taken together: how many, and their sum.
#[derive(Clone, Copy, Default)]
struct Bin {
    n: u64,
    sum: [u64; 3],
}

impl Bin {
    fn add(&mut self, o: &Bin) {
        self.n += o.n;
        (0..3).for_each(|i| self.sum[i] += o.sum[i]);
    }

    fn mean(&self) -> [u8; 3] {
        self.sum.map(|s| ((s + self.n / 2) / self.n.max(1)) as u8)
    }
}

fn bin_of(c: [u8; 3]) -> usize {
    (c[0] as usize >> 3) << 11 | (c[1] as usize >> 2) << 5 | c[2] as usize >> 3
}

/// Median cut: the box with the widest spread of colors is halved until there
/// are enough boxes, and each one becomes its average color.
fn approximate(colors: &[Option<[u8; 3]>]) -> (Vec<[u8; 3]>, Vec<u8>) {
    let mut bins = vec![Bin::default(); 1 << 16];
    for c in colors.iter().flatten() {
        let b = &mut bins[bin_of(*c)];
        b.n += 1;
        (0..3).for_each(|i| b.sum[i] += c[i] as u64);
    }
    let used: Vec<(usize, Bin)> = bins.iter().copied().enumerate().filter(|b| b.1.n > 0).collect();
    let mut boxes = vec![Cut::new(used)];
    while boxes.len() < COLORS {
        let Some(i) = (0..boxes.len()).filter(|i| boxes[*i].bins.len() > 1).max_by_key(|i| boxes[*i].weight) else { break };
        let (a, b) = boxes.swap_remove(i).split();
        boxes.extend([a, b]);
    }
    let palette: Vec<[u8; 3]> = boxes.iter().map(|b| b.total.mean()).collect();
    let mut number = vec![CLEAR; 1 << 16];
    for (n, b) in boxes.iter().enumerate() {
        b.bins.iter().for_each(|(i, _)| number[*i] = n as u8);
    }
    let pixels = colors.iter().map(|c| c.map_or(CLEAR, |c| number[bin_of(c)])).collect();
    (palette, pixels)
}

struct Cut {
    bins: Vec<(usize, Bin)>,
    total: Bin,
    axis: usize,
    weight: u64,
}

impl Cut {
    fn new(bins: Vec<(usize, Bin)>) -> Cut {
        let mut total = Bin::default();
        let (mut low, mut high) = ([255u8; 3], [0u8; 3]);
        for (_, b) in &bins {
            total.add(b);
            let c = b.mean();
            for i in 0..3 {
                low[i] = low[i].min(c[i]);
                high[i] = high[i].max(c[i]);
            }
        }
        let spread = |i: usize| (high[i].saturating_sub(low[i])) as u64;
        let axis = (0..3).max_by_key(|i| spread(*i)).unwrap_or(0);
        // Large areas matter, but less than in proportion: text on a plain
        // background needs its colors as well.
        let weight = spread(axis).pow(2) * (total.n as f64).sqrt() as u64;
        Cut { bins, total, axis, weight }
    }

    fn split(mut self) -> (Cut, Cut) {
        let axis = self.axis;
        self.bins.sort_by_key(|b| b.1.mean()[axis]);
        let mut before = 0;
        let half = self.bins.iter().position(|b| {
            before += b.1.n;
            before * 2 >= self.total.n
        });
        let at = (half.unwrap_or(0) + 1).min(self.bins.len() - 1);
        let rest = self.bins.split_off(at);
        (Cut::new(self.bins), Cut::new(rest))
    }
}

// MARK: LZW

struct Bits {
    block: Vec<u8>,
    hold: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, code: u16, size: u32, out: &mut impl Write) -> Result<()> {
        self.hold |= (code as u32) << self.n;
        self.n += size;
        while self.n >= 8 {
            self.byte(out)?;
        }
        Ok(())
    }

    fn byte(&mut self, out: &mut impl Write) -> Result<()> {
        self.block.push(self.hold as u8);
        self.hold >>= 8;
        self.n = self.n.saturating_sub(8);
        if self.block.len() == 255 {
            self.block_out(out)?;
        }
        Ok(())
    }

    fn block_out(&mut self, out: &mut impl Write) -> Result<()> {
        if !self.block.is_empty() {
            out.write_all(&[self.block.len() as u8])?;
            out.write_all(&self.block)?;
            self.block.clear();
        }
        Ok(())
    }
}

/// Known sequences: the number of a shorter one and the next pixel, looked up
/// by hashing.
struct Table {
    keys: Vec<u32>,
    codes: Vec<u16>,
}

impl Table {
    const SIZE: usize = 1 << 14;
    const EMPTY: u32 = u32::MAX;

    /// The place of the sequence, or the free one where it belongs.
    fn find(&self, key: u32) -> usize {
        let mut i = (key.wrapping_mul(0x9E37_79B1) >> 18) as usize;
        while self.keys[i] != key && self.keys[i] != Self::EMPTY {
            i = (i + 1) % Self::SIZE;
        }
        i
    }
}

fn compress(out: &mut impl Write, pixels: &[u8]) -> Result<()> {
    const RESET: u16 = 256;
    const END: u16 = 257;
    out.write_all(&[8])?;
    let mut bits = Bits { block: Vec::with_capacity(255), hold: 0, n: 0 };
    let mut table = Table { keys: vec![Table::EMPTY; Table::SIZE], codes: vec![0; Table::SIZE] };
    let (mut size, mut next) = (9, END + 1);
    bits.put(RESET, size, out)?;
    let mut pixels = pixels.iter();
    let Some(first) = pixels.next() else { return Ok(()) };
    let mut code = *first as u16;
    for px in pixels {
        let key = (code as u32) << 8 | *px as u32;
        let i = table.find(key);
        if table.keys[i] == key {
            code = table.codes[i];
            continue;
        }
        bits.put(code, size, out)?;
        if next < 4096 {
            (table.keys[i], table.codes[i]) = (key, next);
            // The reader learns each sequence one step later.
            if next == 1 << size {
                size += 1;
            }
            next += 1;
        } else {
            bits.put(RESET, size, out)?;
            table.keys.fill(Table::EMPTY);
            (size, next) = (9, END + 1);
        }
        code = *px as u16;
    }
    bits.put(code, size, out)?;
    // The reader has learned one more sequence from the last code.
    if next < 4096 && next == 1 << size {
        size += 1;
    }
    bits.put(END, size, out)?;
    if bits.n > 0 {
        bits.byte(out)?;
    }
    bits.block_out(out)?;
    out.write_all(&[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All frames as shown, with their delays.
    fn decode(data: &[u8]) -> Vec<(Vec<u8>, u32)> {
        let mut o = gif::DecodeOptions::new();
        o.set_color_output(gif::ColorOutput::RGBA);
        let mut d = o.read_info(data).unwrap();
        let (w, h) = (d.width() as usize, d.height() as usize);
        let mut screen = vec![0u8; w * h * 4];
        let mut out = Vec::new();
        while let Some(f) = d.read_next_frame().unwrap() {
            for y in 0..f.height as usize {
                for x in 0..f.width as usize {
                    let px = &f.buffer[(y * f.width as usize + x) * 4..][..4];
                    if px[3] != 0 {
                        let i = ((y + f.top as usize) * w + x + f.left as usize) * 4;
                        screen[i..i + 4].copy_from_slice(&[px[2], px[1], px[0], 255]);
                    }
                }
            }
            out.push((screen.clone(), f.delay as u32));
        }
        out
    }

    fn picture(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| {
            let c = f(x, y);
            [c[2], c[1], c[0], 255]
        }).collect()
    }

    #[test]
    fn few_colors_stay_exact() {
        let a = picture(70, 40, |x, y| [(x / 7 * 20) as u8, (y / 5 * 25) as u8, 9]);
        let mut b = a.clone();
        b[(12 * 70 + 30) * 4..][..12].copy_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255]);
        let mut g = Gif::new(Vec::new(), 70, 40).unwrap();
        for f in [&a, &a, &b, &b, &b, &a] {
            g.frame(f, 8).unwrap();
        }
        let out = decode(&g.finish().unwrap());
        assert!(out == [(a.clone(), 16), (b, 24), (a, 8)]);
    }

    #[test]
    fn unchanged_parts_cost_nothing() {
        let mut seed = 7u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        };
        let mut px: Vec<u8> = (0..200 * 200).flat_map(|_| [noise(), noise(), noise(), 255]).collect();
        let mut g = Gif::new(Vec::new(), 200, 200).unwrap();
        g.frame(&px, 8).unwrap();
        px[4..7].copy_from_slice(&[0, 0, 0]);
        g.frame(&px, 8).unwrap();
        let both = g.finish().unwrap().len();
        let mut g = Gif::new(Vec::new(), 200, 200).unwrap();
        g.frame(&px, 8).unwrap();
        assert!(both - g.finish().unwrap().len() < 1000);
    }

    #[test]
    fn many_colors_stay_close() {
        // Large enough to fill the sequence table many times.
        let a = picture(256, 200, |x, y| [x as u8, y as u8, (x ^ y) as u8]);
        let mut g = Gif::new(Vec::new(), 256, 200).unwrap();
        g.frame(&a, 8).unwrap();
        let out = decode(&g.finish().unwrap());
        let error: u64 = out[0].0.iter().zip(&a).map(|(a, b)| a.abs_diff(*b) as u64).sum();
        let mean = error as f64 / (256.0 * 200.0 * 3.0);
        assert!(mean < 14.0, "{mean}");
    }

    #[test]
    fn every_length_can_be_read_back() {
        // Code sizes change at different places; all of them must agree with a
        // reader, also when the picture ends right there.
        for n in (1..700).chain([4000, 4095, 4096, 9000]) {
            let a = picture(n, 1, |x, _| [(x * x % 251) as u8, 0, 0]);
            let mut g = Gif::new(Vec::new(), n as u16, 1).unwrap();
            g.frame(&a, 8).unwrap();
            assert!(decode(&g.finish().unwrap())[0].0 == a, "{n}");
        }
    }

    #[test]
    fn long_pauses() {
        let a = picture(3, 3, |_, _| [1, 2, 3]);
        let mut g = Gif::new(Vec::new(), 3, 3).unwrap();
        for _ in 0..20000 {
            g.frame(&a, 8).unwrap();
        }
        let out = decode(&g.finish().unwrap());
        assert_eq!(out.iter().map(|f| f.1).sum::<u32>(), 160_000);
        assert!(out.iter().all(|f| f.0 == a));
    }
}
