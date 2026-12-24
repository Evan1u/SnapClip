//! QR detection and safe classification of the payload.

use super::geom::*;
use super::image::Image;

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub text: String,
    /// Corners in pixels of the scanned image.
    pub quad: [P; 4],
}

pub fn detect(img: &Image) -> Vec<Code> {
    let gray: Vec<u8> = img
        .bgra
        .chunks_exact(4)
        .map(|c| ((c[2] as u32 * 77 + c[1] as u32 * 150 + c[0] as u32 * 29) >> 8) as u8)
        .collect();
    let w = img.w as usize;
    let mut out: Vec<Code> = Vec::new();
    // Second pass on the negative finds light-on-dark codes.
    for invert in [false, true] {
        let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(w, img.h as usize, |x, y| {
            let v = gray[y * w + x];
            if invert {
                255 - v
            } else {
                v
            }
        });
        for grid in prepared.detect_grids() {
            let Ok((_, text)) = grid.decode() else { continue };
            if text.trim().is_empty() {
                continue;
            }
            let quad = grid.bounds.map(|c| p(c.x as f32, c.y as f32));
            out.push(Code { text, quad });
        }
        if !out.is_empty() {
            break;
        }
    }
    out.sort_by(|a, b| a.quad[0].y.total_cmp(&b.quad[0].y).then(a.quad[0].x.total_cmp(&b.quad[0].x)));
    out
}

/// Host to show when the payload is a web link that is safe to offer opening.
/// Credentials, control characters, whitespace and other schemes are refused.
pub fn link_host(payload: &str) -> Option<String> {
    let v = payload.trim();
    if v.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\\' | '<' | '>')) {
        return None;
    }
    let (scheme, rest) = v.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    let host = authority.rsplit_once(':').map_or(authority, |(h, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            authority
        }
    });
    (!host.is_empty()).then(|| authority.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(canvas: &mut [u8], w: usize, text: &str, ox: usize, oy: usize, dark: u8) {
        let code = qrcode::QrCode::new(text).unwrap();
        let n = code.width();
        for (i, c) in code.to_colors().into_iter().enumerate() {
            let (cx, cy) = (i % n, i / n);
            for y in 0..5 {
                for x in 0..5 {
                    let at = ((oy + cy * 5 + y) * w + ox + cx * 5 + x) * 4;
                    let v = if c == qrcode::Color::Dark { dark } else { 255 - dark };
                    canvas[at..at + 3].fill(v);
                }
            }
        }
    }

    #[test]
    fn finds_several_codes_in_order() {
        let mut c = vec![255u8; 700 * 400 * 4];
        draw(&mut c, 700, "你好 SnapClip", 400, 60, 0);
        draw(&mut c, 700, "https://example.com/a", 40, 40, 0);
        let found = detect(&Image::from_vec(700, 400, c));
        let texts: Vec<_> = found.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["https://example.com/a", "你好 SnapClip"]);
        assert!(found[0].quad[0].dist(p(40.0, 40.0)) < 6.0);
    }

    #[test]
    fn finds_inverted_code_and_reports_nothing_on_blank() {
        let mut c = vec![0u8; 300 * 300 * 4];
        draw(&mut c, 300, "dark mode", 60, 60, 255);
        assert_eq!(detect(&Image::from_vec(300, 300, c))[0].text, "dark mode");
        assert!(detect(&Image::new(300, 300)).is_empty());
    }

    #[test]
    fn only_plain_web_links_can_open() {
        assert_eq!(link_host(" https://example.com:8080/x?y ").as_deref(), Some("example.com:8080"));
        assert_eq!(link_host("HTTP://例子.中国").as_deref(), Some("例子.中国"));
        for bad in [
            "https://user:pw@evil.com",
            "javascript:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
            "WIFI:S:home;T:WPA;P:secret;;",
            "https://",
            "https://:80",
            "https://a.com/\u{0}",
            "https://a.com\" & calc",
            "hello",
        ] {
            assert_eq!(link_host(bad), None, "{bad}");
        }
    }
}
