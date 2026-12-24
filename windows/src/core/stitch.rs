//! Joins frames of a scrolling area into one tall picture.
//!
//! Every row is hashed in a dozen strips. Only strips that changed in place
//! vote on how far the content moved, so fixed headers, footers and sidebars
//! never take part. Matching is exact: content that cannot be aligned is
//! reported as `Lost` instead of being guessed.

use super::image::Image;
use std::collections::HashMap;

const STRIPS: usize = 12;
/// A move needs this many matching cells, spread over `MIN_ROWS` rows.
const MIN_CELLS: usize = 6;
const MIN_ROWS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Nothing moved, or only a small animation did.
    Still,
    /// Scrolled by this many rows, positive is down.
    Moved(i32),
    /// No overlap with the last known position. Scrolling back recovers.
    Lost,
    /// The height limit has been reached.
    Full,
}

struct Rows {
    cells: Vec<u64>,
    /// Differs from the same strip one row above; blank areas carry no information.
    info: Vec<bool>,
}

impl Rows {
    fn new(img: &Image, skip_right: u32) -> Rows {
        let (w, h) = (img.w as usize, img.h as usize);
        let used = if w > skip_right as usize * 6 { w - skip_right as usize } else { w };
        let mut cells = Vec::with_capacity(h * STRIPS);
        for row in img.bgra.chunks_exact(img.stride()) {
            for s in 0..STRIPS {
                cells.push(hash(&row[used * s / STRIPS * 4..used * (s + 1) / STRIPS * 4]));
            }
        }
        let info = (0..cells.len()).map(|i| i >= STRIPS && cells[i] != cells[i - STRIPS]).collect();
        Rows { cells, info }
    }

    fn row(&self, y: usize) -> &[u64] {
        &self.cells[y * STRIPS..(y + 1) * STRIPS]
    }
}

fn hash(px: &[u8]) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    let mut it = px.chunks_exact(8);
    for c in &mut it {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    }
    for b in it.remainder() {
        h = (h ^ *b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    }
    h
}

pub struct Stitcher {
    w: usize,
    /// Height of one frame.
    h: usize,
    px: Vec<u8>,
    max_rows: usize,
    skip_right: u32,
    last: Rows,
    /// Canvas row at which the last matched frame starts.
    pos: usize,
}

impl Stitcher {
    /// `skip_right` is the width of a possible scroll bar. It is copied, but
    /// its moving thumb is ignored when comparing frames.
    pub fn new(first: &Image, skip_right: u32, max_rows: usize) -> Stitcher {
        Stitcher {
            w: first.w as usize,
            h: first.h as usize,
            px: first.bgra.to_vec(),
            max_rows: max_rows.max(first.h as usize),
            skip_right,
            last: Rows::new(first, skip_right),
            pos: 0,
        }
    }

    pub fn rows(&self) -> usize {
        self.px.len() / (self.w * 4)
    }

    /// Rows of the picture that are on screen right now.
    pub fn viewport(&self) -> (usize, usize) {
        (self.pos, (self.pos + self.h).min(self.rows()))
    }

    pub fn slice(&self, y0: usize, y1: usize) -> Image {
        Image::from_vec(self.w as u32, (y1 - y0) as u32, self.px[y0 * self.w * 4..y1 * self.w * 4].to_vec())
    }

    pub fn finish(self) -> Image {
        Image::from_vec(self.w as u32, self.rows() as u32, self.px)
    }

    pub fn push(&mut self, img: &Image) -> Step {
        assert_eq!((img.w as usize, img.h as usize), (self.w, self.h));
        let cur = Rows::new(img, self.skip_right);
        let d = match compare(&self.last, &cur, self.h) {
            Step::Moved(d) => d,
            Step::Still => {
                self.last = cur;
                return Step::Still;
            }
            other => return other,
        };
        let (head, foot) = fixed_edges(&self.last, &cur, self.h);

        let row = self.w * 4;
        let mut pos = self.pos as i64 + d as i64;
        let rows = self.rows();
        let mut full = false;
        if pos < 0 {
            let add = (-pos) as usize;
            if rows + add > self.max_rows {
                return Step::Full;
            }
            self.px.splice(0..0, std::iter::repeat_n(0, add * row));
            pos = 0;
            // Also redraws what the old header covered, but stays clear of
            // the footer and anything floating just above it.
            let end = (add + head + self.h / 4).min(self.h - foot);
            self.px[..end * row].copy_from_slice(&img.bgra[..end * row]);
        } else if pos as usize + self.h > rows {
            let top = pos as usize;
            let total = (top + self.h).min(self.max_rows);
            full = total == self.max_rows;
            self.px.resize(total * row, 0);
            // The old footer ends at `rows`; start above it, below the header.
            let from = rows.saturating_sub(top).saturating_sub(foot + self.h / 4).max(head);
            let (a, b) = (from * row, (total - top) * row);
            self.px[top * row + a..total * row].copy_from_slice(&img.bgra[a..b]);
        }
        self.pos = pos as usize;
        self.last = cur;
        if full {
            Step::Full
        } else {
            Step::Moved(d)
        }
    }
}

/// Rows at the top and bottom that did not change.
fn fixed_edges(a: &Rows, b: &Rows, h: usize) -> (usize, usize) {
    let fixed = |y: &usize| a.row(*y) == b.row(*y);
    ((0..h).take_while(fixed).count(), (0..h).rev().take_while(fixed).count())
}

/// How the content of `b` moved relative to `a`.
fn compare(a: &Rows, b: &Rows, h: usize) -> Step {
    if a.cells == b.cells {
        return Step::Still;
    }
    let (head, foot) = fixed_edges(a, b, h);
    if (h - head - foot) * 8 < h {
        // A blinking caret or a small spinner, not a scroll.
        return Step::Still;
    }
    let mut changed = Vec::new();
    let mut same = 0;
    for i in (0..b.cells.len()).filter(|i| b.info[*i]) {
        if a.cells[i] == b.cells[i] {
            // Full-width bars say nothing about the area between them.
            same += (head..h - foot).contains(&(i / STRIPS)) as usize;
        } else {
            changed.push((i / STRIPS, i % STRIPS));
        }
    }
    // Several small animations far apart. Scrolling changes far more, even
    // in a table whose rows look alike.
    if changed.len() * 10 <= same {
        return Step::Still;
    }
    // Rows of `a` by strip and content. Long lists are repeating patterns
    // (table lines, borders) which only add noise.
    let mut index: HashMap<(usize, u64), Vec<usize>> = HashMap::new();
    for i in (0..a.cells.len()).filter(|i| a.info[*i]) {
        index.entry((i % STRIPS, a.cells[i])).or_default().push(i / STRIPS);
    }
    let mut votes = vec![0u32; 2 * h];
    for (y, s) in &changed {
        for y0 in index.get(&(*s, b.cells[y * STRIPS + s])).filter(|l| l.len() <= 64).into_iter().flatten() {
            votes[h + y0 - y] += 1;
        }
    }
    let mut order: Vec<usize> = (0..votes.len()).filter(|i| votes[*i] as usize >= MIN_CELLS && *i != h).collect();
    order.sort_by_key(|i| (std::cmp::Reverse(votes[*i]), i.abs_diff(h)));

    let mut best: Option<(i64, i32)> = None;
    for i in order.into_iter().take(64) {
        let d = i as i64 - h as i64;
        let (mut hit, mut total, mut rows, mut last_row) = (0usize, 0usize, 0usize, usize::MAX);
        // Counts plain cells too: glyphs repeat a row or two, so informative
        // cells alone cannot tell a move from one that is a pixel off.
        let mut score = 0i64;
        for y in 0..h {
            let y0 = y as i64 + d;
            if !(0..h as i64).contains(&y0) {
                continue;
            }
            for s in 0..STRIPS {
                let (from, to) = (y0 as usize * STRIPS + s, y * STRIPS + s);
                if a.cells[to] == b.cells[to] {
                    continue;
                }
                let hits = a.cells[from] == b.cells[to];
                // Whatever a fixed header or footer covered cannot be compared.
                let covered = y0 < head as i64 || y0 >= (h - foot) as i64 || a.info[from] && a.cells[from] == b.cells[from];
                if !hits && covered {
                    continue;
                }
                score += if hits { 1 } else { -2 };
                if b.info[to] {
                    total += 1;
                    if hits {
                        hit += 1;
                        rows += (last_row != y) as usize;
                        last_row = y;
                    }
                }
            }
        }
        let good = hit >= MIN_CELLS && rows >= MIN_ROWS && hit * 10 >= total * 6;
        if good && best.is_none_or(|(n, e)| score > n || score == n && d.abs() < e.abs() as i64) {
            best = Some((score, d as i32));
        }
    }
    match best {
        Some((_, d)) => Step::Moved(d),
        None => Step::Lost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 300;
    const H: u32 = 240;

    fn rnd(seed: u32) -> u32 {
        let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
        x ^= x >> 15;
        x = x.wrapping_mul(0x85eb_ca6b);
        x ^ x >> 13
    }

    /// Text-like page: 12 px lines of random glyphs, 8 px gaps, some blank space.
    fn page(x: u32, y: u32) -> [u8; 4] {
        let line = y / 20;
        let ink = y % 20 < 12 && x > 10 && line % 7 != 6 && x < 60 + rnd(line) % 220
            && rnd(line * 7919 + (x / 7) * 31 + (y % 20) / 3 * 977) % 3 == 0;
        if ink { [40, 40, 40, 255] } else { [250, 250, 250, 255] }
    }

    #[derive(Default, Clone, Copy)]
    struct Look {
        header: u32,
        footer: u32,
        sidebar: u32,
        scrollbar: bool,
        spinner: Option<u32>,
    }

    fn shot(top: u32, look: Look) -> Image {
        let mut v = Vec::new();
        for y in 0..H {
            for x in 0..W {
                let px = if look.scrollbar && x >= W - 12 {
                    if (y as i32 - (top / 20) as i32).unsigned_abs() < 20 { [90, 90, 90, 255] } else { [220, 220, 220, 255] }
                } else if y < look.header {
                    let c = (rnd(x / 5 + y / 4 * 100) % 200) as u8;
                    [c, 10, 200, 255]
                } else if y >= H - look.footer {
                    let c = (rnd(x / 5 + y / 4 * 131) % 200) as u8;
                    [200, c, 10, 255]
                } else if x < look.sidebar {
                    page(x + 13, y + 5000)
                } else if look.spinner.is_some_and(|n| (200..212).contains(&x) && (100..112).contains(&y) && (x + y + n) % 3 == 0) {
                    [0, 0, 255, 255]
                } else {
                    page(x, top + y)
                };
                v.extend(px);
            }
        }
        Image::from_vec(W, H, v)
    }

    fn run(look: Look, tops: &[u32]) -> (Stitcher, Vec<Step>) {
        let mut s = Stitcher::new(&shot(tops[0], look), 20, 30000);
        let steps = tops[1..].iter().map(|t| s.push(&shot(*t, look))).collect();
        (s, steps)
    }

    /// What one very tall window would have shown.
    fn expect(img: &Image, top: u32, rows: u32, look: Look, columns: std::ops::Range<u32>) {
        assert_eq!((img.w, img.h), (W, rows));
        for y in look.header..rows - look.footer {
            for x in columns.clone() {
                assert_eq!(img.pixel(x, y), page(x, top + y), "at {x},{y}");
            }
        }
        let (first, n) = (shot(0, look), rows - look.footer);
        for x in columns {
            for y in 0..look.header {
                assert_eq!(img.pixel(x, y), first.pixel(x, y), "header at {x},{y}");
            }
            for y in 0..look.footer {
                assert_eq!(img.pixel(x, n + y), first.pixel(x, H - look.footer + y), "footer at {x},{y}");
            }
        }
    }

    #[test]
    fn plain_page_down() {
        let (s, steps) = run(Look::default(), &[0, 1, 40, 40, 150, 337, 500]);
        assert_eq!(steps[..3], [Step::Moved(1), Step::Moved(39), Step::Still]);
        expect(&s.finish(), 0, 500 + H, Look::default(), 0..W);
    }

    #[test]
    fn header_and_footer_appear_once() {
        let look = Look { header: 40, footer: 30, ..Look::default() };
        let (s, steps) = run(look, &[0, 7, 60, 190, 300, 310]);
        assert!(steps.iter().all(|s| matches!(s, Step::Moved(_))), "{steps:?}");
        expect(&s.finish(), 0, 310 + H, look, 0..W);
    }

    #[test]
    fn both_directions_from_the_middle() {
        let look = Look { header: 40, footer: 30, ..Look::default() };
        let (s, steps) = run(look, &[400, 460, 380, 250, 330, 450, 445, 540, 600]);
        assert!(steps.iter().all(|s| matches!(s, Step::Moved(_))), "{steps:?}");
        assert_eq!(s.viewport(), (350, 350 + H as usize));
        expect(&s.finish(), 250, 350 + H, look, 0..W);
    }

    #[test]
    fn sidebar_scrollbar_and_animation_do_not_disturb() {
        let mut look = Look { sidebar: 90, scrollbar: true, ..Look::default() };
        let (s, _) = run(look, &[0, 33, 120, 260]);
        expect(&s.finish(), 0, 260 + H, look, 90..W - 12);
        look.spinner = Some(0);
        let mut s = Stitcher::new(&shot(0, look), 20, 30000);
        look.spinner = Some(1);
        assert_eq!(s.push(&shot(0, look)), Step::Still);
        look.spinner = Some(2);
        assert_eq!(s.push(&shot(50, look)), Step::Moved(50));
    }

    #[test]
    fn too_fast_is_lost_and_recovers() {
        let (s, steps) = run(Look::default(), &[0, 100, 700, 720, 200, 320]);
        assert_eq!(steps[1..], [Step::Lost, Step::Lost, Step::Moved(100), Step::Moved(120)]);
        expect(&s.finish(), 0, 320 + H, Look::default(), 0..W);
    }

    /// Rows of a list share most of their text and line up after each step.
    #[test]
    fn list_with_similar_rows_and_little_overlap() {
        let list = |top: u32| {
            let v = (0..H).flat_map(|y| {
                (0..W).flat_map(move |x| {
                    let (n, y) = ((top + y) / 30, (top + y) % 30);
                    let seed = if (100..130).contains(&x) { n * 7919 } else { 1 };
                    let ink = y > 8 && y < 22 && rnd(seed + x / 4 * 31 + y / 3 * 977) % 3 == 0;
                    [if ink { 30 } else { 250 }, 250, 250, 255]
                })
            });
            Image::from_vec(W, H, v.collect())
        };
        let mut s = Stitcher::new(&list(0), 20, 30000);
        assert_eq!(s.push(&list(180)), Step::Moved(180));
        assert_eq!(s.push(&list(330)), Step::Moved(150));
        assert_eq!(s.finish(), Image::from_vec(W, 330 + H, [list(0), list(240), list(330)].iter().enumerate()
            .flat_map(|(i, p)| p.crop(0, if i == 2 { 150 } else { 0 }, W, if i == 2 { 90 } else { H }).bgra.to_vec()).collect()));
    }

    #[test]
    fn stops_at_the_limit() {
        let look = Look::default();
        let mut s = Stitcher::new(&shot(0, look), 20, 400);
        assert_eq!(s.push(&shot(100, look)), Step::Moved(100));
        assert_eq!(s.push(&shot(200, look)), Step::Full);
        expect(&s.finish(), 0, 400, look, 0..W);
    }

    #[test]
    fn blank_areas_are_not_guessed() {
        let white = |v| Image::from_vec(W, H, vec![v; (W * H * 4) as usize]);
        let mut s = Stitcher::new(&white(255), 20, 30000);
        assert_eq!(s.push(&white(255)), Step::Still);
        assert_eq!(s.rows(), H as usize);
    }
}
