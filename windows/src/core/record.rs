//! Screen recording without the parts that need Windows: options, timing,
//! joining sound, and preparing pictures for the encoder.

use super::geom::*;

pub const FPS: u32 = 30;
/// Hundredths of a second per GIF frame, the only unit GIF knows: 12.5 fps.
pub const GIF_DELAY: u32 = 8;
pub const RATE: i64 = 48000;
/// Smaller areas are refused by video encoders.
pub const MIN_SIDE: f32 = 64.0;
/// Times are in units of 100 ns, as Windows likes them.
pub const SECOND: i64 = 10_000_000;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Format {
    #[default]
    Mp4,
    Gif,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Mp4 => "mp4",
            Format::Gif => "gif",
        }
    }
}

/// What the panel offers. Remembered for the next recording.
#[derive(Clone, PartialEq, Debug)]
pub struct Options {
    pub format: Format,
    pub speaker: bool,
    pub mic: bool,
    pub camera: bool,
    pub pointer: bool,
    pub clicks: bool,
    /// Empty means the default device.
    pub mic_id: String,
    pub camera_id: String,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            format: Format::Mp4,
            speaker: true,
            mic: false,
            camera: false,
            pointer: true,
            clicks: false,
            mic_id: String::new(),
            camera_id: String::new(),
        }
    }
}

impl Options {
    /// The switches as one number for the settings. The camera is left out: it
    /// never turns itself on.
    pub fn pack(&self) -> u32 {
        [self.format == Format::Gif, self.speaker, self.mic, self.pointer, self.clicks]
            .iter()
            .enumerate()
            .map(|(i, on)| (*on as u32) << i)
            .sum()
    }

    pub fn unpack(n: u32) -> Options {
        let on = |i: u32| n >> i & 1 == 1;
        Options {
            format: if on(0) { Format::Gif } else { Format::Mp4 },
            speaker: on(1),
            mic: on(2),
            pointer: on(3),
            clicks: on(4),
            ..Default::default()
        }
    }

    pub fn has_sound(&self) -> bool {
        self.format == Format::Mp4 && (self.speaker || self.mic)
    }

    pub fn shows_mouse(&self) -> bool {
        self.pointer || self.clicks
    }

    /// The switch above the mouse menu: everything off, or the pointer on.
    pub fn toggle_mouse(&mut self) {
        let on = !self.shows_mouse();
        (self.pointer, self.clicks) = (on, false);
    }
}

/// Time in the recording, which stands still during pauses.
#[derive(Clone, Debug)]
pub struct Clock {
    start: i64,
    /// Finished pauses, and the one going on without an end.
    pauses: Vec<(i64, Option<i64>)>,
}

impl Clock {
    /// Stands at zero until `begin`.
    pub fn waiting() -> Clock {
        Clock { start: i64::MAX, pauses: Vec::new() }
    }

    /// A pause from before stays in force.
    pub fn begin(&mut self, now: i64) {
        self.pauses = if self.paused() { vec![(now, None)] } else { Vec::new() };
        self.start = now;
    }

    pub fn paused(&self) -> bool {
        self.pauses.last().is_some_and(|p| p.1.is_none())
    }

    pub fn set_paused(&mut self, now: i64, on: bool) {
        if on && !self.paused() {
            self.pauses.push((now, None));
        } else if let (false, Some((_, end @ None))) = (on, self.pauses.last_mut()) {
            *end = Some(now);
        }
    }

    /// Recorded time up to `t`.
    pub fn elapsed(&self, t: i64) -> i64 {
        let lost: i64 = self.pauses.iter().map(|(a, b)| (b.unwrap_or(t).min(t) - a).max(0)).sum();
        (t - self.start - lost).max(0)
    }

    /// Where something that happened at `t` belongs, if it was recorded at all.
    /// Sound arrives late, so `t` may lie before the latest pause.
    pub fn place(&self, t: i64) -> Option<i64> {
        let hidden = self.pauses.iter().any(|(a, b)| t >= *a && b.is_none_or(|b| t < b));
        (t >= self.start && !hidden).then(|| self.elapsed(t))
    }
}

/// "0:07", "12:34", "1:02:03".
pub fn time_label(t: i64) -> String {
    let s = t / SECOND;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

// MARK: sound

/// Two clocks never agree completely. Up to 20 ms, sound is simply joined.
const DRIFT: i64 = RATE / 50;

/// Sound of one device, 16 bit stereo at 48 kHz, waiting to be mixed. Devices
/// deliver in pieces and stop when nothing plays; gaps become silence.
#[derive(Default)]
pub struct Track {
    /// Position of the first waiting frame.
    from: i64,
    waiting: Vec<i16>,
}

impl Track {
    fn end(&self) -> i64 {
        self.from + self.waiting.len() as i64 / 2
    }

    /// Adds samples that belong at frame `at`.
    pub fn put(&mut self, at: i64, samples: &[i16]) {
        let gap = at - self.end();
        if gap > DRIFT {
            // Nobody waits hours for a device; a broken time must not fill the memory.
            if gap > RATE * 60 {
                return;
            }
            self.waiting.resize(self.waiting.len() + gap as usize * 2, 0);
        }
        let skip = if gap < -DRIFT { (-gap as usize * 2).min(samples.len()) } else { 0 };
        self.waiting.extend_from_slice(&samples[skip..]);
    }

    /// Adds what is there up to frame `to` onto `sum` and forgets it.
    fn mix(&mut self, to: i64, sum: &mut [i32]) {
        let n = ((to - self.from).max(0) as usize * 2).min(self.waiting.len());
        for (s, v) in sum.iter_mut().zip(self.waiting.drain(..n)) {
            *s += v as i32;
        }
        self.from = self.from.max(to);
    }
}

/// The next piece of the sound track, up to frame `to`.
pub fn mix(tracks: &mut [&mut Track], from: i64, to: i64) -> Vec<i16> {
    let mut sum = vec![0i32; (to - from).max(0) as usize * 2];
    for t in tracks {
        t.mix(to, &mut sum);
    }
    sum.into_iter().map(|v| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16).collect()
}

// MARK: pictures

/// Size of the video: even numbers, and no larger than encoders accept.
pub fn video_size(w: u32, h: u32) -> (u32, u32) {
    let (long, short) = (w.max(h) as f64, w.min(h) as f64);
    let k = (4096.0 / long).min(2304.0 / short).min(1.0);
    scaled(w, h, k, 2)
}

/// GIFs are shown pixel by pixel and get huge, so high-resolution screens are
/// brought down to their nominal size.
pub fn gif_size(w: u32, h: u32, scale: f32) -> (u32, u32) {
    let k = (1.0 / scale as f64).min(1280.0 / w.max(h) as f64).min(1.0);
    scaled(w, h, k, 1)
}

fn scaled(w: u32, h: u32, k: f64, step: u32) -> (u32, u32) {
    let f = |v: u32| (((v as f64 * k) + 1e-6) as u32 / step * step).max(step);
    (f(w), f(h))
}

/// Generous for still text, small enough to send.
pub fn bitrate(w: u32, h: u32) -> u32 {
    ((w as u64 * h as u64 * FPS as u64) / 8).clamp(1_500_000, 40_000_000) as u32
}

/// Shrinks by averaging. `src` is BGRA without padding. A picture that is less
/// than two pixels too large only loses its edge, to keep it sharp.
pub fn shrink(src: &[u8], w: u32, h: u32, to: (u32, u32)) -> Vec<u8> {
    let (w, h, tw, th) = (w as usize, h as usize, to.0 as usize, to.1 as usize);
    if w - tw < 2 && h - th < 2 {
        return src.chunks_exact(w * 4).take(th).flat_map(|row| &row[..tw * 4]).copied().collect();
    }
    let span = |i: usize, from: usize, to: usize| (i * from / to, ((i + 1) * from / to).max(i * from / to + 1));
    let columns: Vec<_> = (0..tw).map(|x| span(x, w, tw)).collect();
    let mut out = Vec::with_capacity(tw * th * 4);
    for y in 0..th {
        let (y0, y1) = span(y, h, th);
        for &(x0, x1) in &columns {
            let mut sum = [0u32; 3];
            for row in y0..y1 {
                for px in src[(row * w + x0) * 4..(row * w + x1) * 4].chunks_exact(4) {
                    for c in 0..3 {
                        sum[c] += px[c] as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            out.extend(sum.map(|v| ((v + n / 2) / n) as u8));
            out.push(255);
        }
    }
    out
}

/// BGRA to NV12 with the BT.709 matrix, limited range. Both sides are even.
pub fn to_nv12(src: &[u8], w: u32, h: u32, out: &mut [u8]) {
    let (w, h) = (w as usize, h as usize);
    let (luma, chroma) = out.split_at_mut(w * h);
    for (row, line) in src.chunks_exact(w * 4).zip(luma.chunks_exact_mut(w)) {
        for (px, y) in row.chunks_exact(4).zip(line) {
            let (b, g, r) = (px[0] as u32, px[1] as u32, px[2] as u32);
            *y = ((47 * r + 157 * g + 16 * b + 128) >> 8) as u8 + 16;
        }
    }
    for (pair, line) in src.chunks_exact(w * 8).zip(chroma.chunks_exact_mut(w)) {
        let (top, bottom) = pair.split_at(w * 4);
        for ((a, b), uv) in top.chunks_exact(8).zip(bottom.chunks_exact(8)).zip(line.chunks_exact_mut(2)) {
            let sum = |c: usize| (a[c] as i32) + (a[c + 4] as i32) + (b[c] as i32) + (b[c + 4] as i32);
            let (blue, green, red) = (sum(0), sum(1), sum(2));
            uv[0] = (((-26 * red - 86 * green + 112 * blue + 512) >> 10) + 128) as u8;
            uv[1] = (((112 * red - 102 * green - 10 * blue + 512) >> 10) + 128) as u8;
        }
    }
}

/// Paints a see-through disc with a firmer rim, as mark for a mouse click.
pub fn click_mark(bgra: &mut [u8], w: u32, h: u32, at: P, radius: f32, rgb: u32, alpha: f32) {
    let edge = radius + 1.0;
    let x0 = (at.x - edge).floor().max(0.0) as usize;
    let y0 = (at.y - edge).floor().max(0.0) as usize;
    let x1 = (at.x + edge).ceil().clamp(0.0, w as f32) as usize;
    let y1 = (at.y + edge).ceil().clamp(0.0, h as f32) as usize;
    let ink = [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8];
    for y in y0..y1 {
        for x in x0..x1 {
            let d = p(x as f32 + 0.5, y as f32 + 0.5).dist(at);
            let inside = (radius + 0.5 - d).clamp(0.0, 1.0);
            let rim = (d - radius * 0.86 + 0.5).clamp(0.0, 1.0);
            let a = alpha * inside * (0.4 + 0.6 * rim);
            let i = (y * w as usize + x) * 4;
            for c in 0..3 {
                bgra[i + c] = (bgra[i + c] as f32 + (ink[c] as f32 - bgra[i + c] as f32) * a).round() as u8;
            }
        }
    }
}

/// Cuts a mirrored circle of `size` pixels out of the middle of a camera
/// picture, with premultiplied alpha and a white rim.
pub fn bubble(src: &[u8], w: u32, h: u32, size: u32, rim: f32) -> Vec<u8> {
    let side = w.min(h) as f32;
    let (left, top) = ((w as f32 - side) / 2.0, (h as f32 - side) / 2.0);
    let k = side / size as f32;
    let radius = size as f32 / 2.0;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let d = p(x as f32 + 0.5, y as f32 + 0.5).dist(p(radius, radius));
            let cover = (radius - d + 0.5).clamp(0.0, 1.0);
            let white = (d - radius + rim + 0.5).clamp(0.0, 1.0);
            // Average of up to 3 x 3 pixels, enough for the usual sizes.
            let mut sum = [0.0f32; 3];
            let taps = (k.round() as i32).clamp(1, 3);
            for dy in 0..taps {
                for dx in 0..taps {
                    let f = |i: i32| (i as f32 + 0.5) / taps as f32;
                    let sx = left + side - (x as f32 + f(dx)) * k;
                    let sy = top + (y as f32 + f(dy)) * k;
                    let (sx, sy) = ((sx.max(0.0) as u32).min(w - 1), (sy as u32).min(h - 1));
                    let i = ((sy * w + sx) * 4) as usize;
                    for c in 0..3 {
                        sum[c] += src[i + c] as f32;
                    }
                }
            }
            let n = (taps * taps) as f32;
            out.extend(sum.map(|v| ((v / n * (1.0 - white) + 255.0 * white) * cover).round() as u8));
            out.push((255.0 * cover).round() as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_survive_a_restart() {
        for n in 0..32 {
            assert_eq!(Options::unpack(n).pack(), n);
        }
        assert_eq!(Options::unpack(Options::default().pack()), Options::default());
        let with_camera = Options { camera: true, ..Default::default() };
        assert!(!Options::unpack(with_camera.pack()).camera, "the camera never starts by itself");
    }

    #[test]
    fn gifs_are_silent() {
        assert!(Options::default().has_sound());
        assert!(!Options { format: Format::Gif, mic: true, ..Default::default() }.has_sound());
        assert!(!Options { speaker: false, ..Default::default() }.has_sound());
    }

    #[test]
    fn mouse_switch() {
        let mut o = Options { clicks: true, ..Default::default() };
        o.toggle_mouse();
        assert!(!o.shows_mouse());
        o.toggle_mouse();
        assert!(o.pointer && !o.clicks);
    }

    #[test]
    fn clock_can_begin_with_a_pause() {
        let mut c = Clock::waiting();
        c.set_paused(50, true);
        c.begin(100);
        assert!(c.paused());
        assert_eq!(c.elapsed(150), 0);
        c.set_paused(200, false);
        assert_eq!((c.elapsed(230), c.place(230)), (30, Some(30)));
    }

    #[test]
    fn clock_leaves_out_pauses() {
        let mut c = Clock::waiting();
        assert_eq!((c.elapsed(90), c.place(90)), (0, None));
        c.begin(100);
        assert_eq!(c.place(90), None);
        assert_eq!(c.place(150), Some(50));
        c.set_paused(200, true);
        c.set_paused(210, true);
        assert!(c.paused());
        assert_eq!((c.elapsed(260), c.place(260)), (100, None));
        c.set_paused(300, false);
        c.set_paused(310, false);
        assert!(!c.paused());
        assert_eq!((c.elapsed(320), c.place(320)), (120, Some(120)));
        // Late arrivals from before and during the pause.
        assert_eq!(c.place(180), Some(80));
        assert_eq!(c.place(250), None);
        assert_eq!(c.place(300), Some(100));
    }

    #[test]
    fn labels() {
        assert_eq!(time_label(7 * SECOND + 9_999_999), "0:07");
        assert_eq!(time_label(754 * SECOND), "12:34");
        assert_eq!(time_label(3723 * SECOND), "1:02:03");
    }

    #[test]
    fn sound_is_joined_and_gaps_are_silent() {
        let (mut a, mut b) = (Track::default(), Track::default());
        a.put(0, &[100; 200]);
        // Ten frames late: joined. Then a real gap.
        a.put(110, &[200; 200]);
        a.put(5200, &[300; 200]);
        b.put(5000, &[i16::MAX; 1000]);
        let out = mix(&mut [&mut a, &mut b], 0, 5250);
        assert_eq!(out.len(), 10500);
        assert!(out[..200].iter().all(|v| *v == 100));
        assert!(out[200..400].iter().all(|v| *v == 200));
        assert!(out[400..10000].iter().all(|v| *v == 0));
        assert!(out[10400..].iter().all(|v| *v == i16::MAX), "clipped, not wrapped");
        // What was not needed yet comes next, and silence after it.
        let rest = mix(&mut [&mut a, &mut b], 5250, 6000);
        assert_eq!((rest[0], rest[99], rest[100], rest[600]), (i16::MAX, i16::MAX, i16::MAX, 0));
    }

    #[test]
    fn late_sound_is_dropped() {
        let mut t = Track::default();
        assert!(mix(&mut [&mut t], 0, 4800).iter().all(|v| *v == 0));
        // 100 ms arrive for the last 100 ms that are already written, plus 50 new.
        t.put(0, &[5; 2 * (4800 + 2400)]);
        let out = mix(&mut [&mut t], 4800, 9600);
        assert_eq!(out.iter().filter(|v| **v == 5).count(), 4800);
        t.put(RATE * 3600, &[5; 2]);
        assert!(t.waiting.is_empty(), "nonsense times are ignored");
    }

    #[test]
    fn sizes() {
        assert_eq!(video_size(1921, 1081), (1920, 1080));
        assert_eq!(video_size(3840, 2160), (3840, 2160));
        assert_eq!(video_size(5120, 1440), (4096, 1152));
        assert_eq!(video_size(2160, 3840), (2160, 3840));
        assert_eq!(gif_size(800, 600, 1.0), (800, 600));
        assert_eq!(gif_size(800, 600, 2.0), (400, 300));
        assert_eq!(gif_size(3840, 2160, 1.5), (1280, 720));
        assert!(bitrate(64, 64) >= 1_000_000 && bitrate(1920, 1080) < 10_000_000);
    }

    #[test]
    fn shrinking() {
        let src: Vec<u8> = (0..4 * 4).flat_map(|i| [i as u8 * 10, 0, 0, 255]).collect();
        let half = shrink(&src, 4, 4, (2, 2));
        assert_eq!(half.chunks_exact(4).map(|c| c[0]).collect::<Vec<_>>(), [25, 45, 105, 125]);
        let cut = shrink(&src, 4, 4, (3, 4));
        assert_eq!(cut.chunks_exact(4).map(|c| c[0]).collect::<Vec<_>>(), [0, 10, 20, 40, 50, 60, 80, 90, 100, 120, 130, 140]);
    }

    #[test]
    fn colors_for_the_encoder() {
        let convert = |bgr: [u8; 3]| {
            let src: Vec<u8> = (0..4).flat_map(|_| [bgr[0], bgr[1], bgr[2], 255]).collect();
            let mut out = [0u8; 6];
            to_nv12(&src, 2, 2, &mut out);
            (out[0], out[4], out[5])
        };
        assert_eq!(convert([0, 0, 0]), (16, 128, 128));
        let near = |a: (u8, u8, u8), b: (u8, u8, u8)| {
            a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1 && a.2.abs_diff(b.2) <= 1
        };
        assert!(near(convert([255, 255, 255]), (235, 128, 128)));
        assert!(near(convert([0, 0, 255]), (63, 102, 240)), "{:?}", convert([0, 0, 255]));
        assert!(near(convert([0, 255, 0]), (173, 42, 26)), "{:?}", convert([0, 255, 0]));
        assert!(near(convert([255, 0, 0]), (32, 240, 118)), "{:?}", convert([255, 0, 0]));
    }

    #[test]
    fn click_marks_stay_in_the_picture() {
        let mut px = vec![0u8; 40 * 30 * 4];
        for at in [p(-5.0, -5.0), p(39.0, 29.0), p(500.0, 500.0), p(-100.0, 3.0)] {
            click_mark(&mut px, 40, 30, at, 12.0, 0xFFFFFF, 1.0);
        }
        let mut px = vec![0u8; 40 * 30 * 4];
        click_mark(&mut px, 40, 30, p(20.0, 15.0), 10.0, 0xFF0000, 0.5);
        let red = |x: usize, y: usize| px[(y * 40 + x) * 4 + 2];
        assert!(red(20, 15) > 40 && red(20, 15) < red(20, 6) && red(20, 2) == 0);
    }

    #[test]
    fn camera_bubble_is_round_and_mirrored() {
        // Left half black, right half blue.
        let src: Vec<u8> = (0..60 * 40).flat_map(|i| [if i % 60 < 30 { 0 } else { 200 }, 0, 0, 255]).collect();
        let out = bubble(&src, 60, 40, 20, 1.0);
        let at = |x: usize, y: usize| &out[(y * 20 + x) * 4..][..4];
        assert_eq!(at(0, 0), [0, 0, 0, 0]);
        assert_eq!(at(5, 10), [200, 0, 0, 255]);
        assert_eq!(at(14, 10), [0, 0, 0, 255]);
    }
}
