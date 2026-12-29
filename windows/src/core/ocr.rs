//! Turns recognized words into natural text.

use super::geom::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub rect: R,
    pub line: usize,
}

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F
        | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Groups engine lines into visual rows, top to bottom then left to right.
/// A line joins a row when it is within 55% of the taller height from the
/// row's first line, which keeps the grouping transitive.
pub fn order_lines(mut lines: Vec<Vec<Word>>) -> Vec<Word> {
    lines.retain(|l| !l.is_empty());
    let bounds = |l: &[Word]| {
        l.iter().skip(1).fold(l[0].rect, |a, w| {
            R::from_edges(
                a.x.min(w.rect.x),
                a.y.min(w.rect.y),
                a.right().max(w.rect.right()),
                a.bottom().max(w.rect.bottom()),
            )
        })
    };
    let mut boxed: Vec<(R, Vec<Word>)> = lines.into_iter().map(|l| (bounds(&l), l)).collect();
    boxed.sort_by(|a, b| a.0.center().y.total_cmp(&b.0.center().y));
    let mut rows: Vec<Vec<(R, Vec<Word>)>> = Vec::new();
    for l in boxed {
        match rows.last_mut() {
            Some(row)
                if (row[0].0.center().y - l.0.center().y).abs() <= row[0].0.h.max(l.0.h) * 0.55 =>
            {
                row.push(l)
            }
            _ => rows.push(vec![l]),
        }
    }
    let mut out = Vec::new();
    let mut n = 0;
    for mut row in rows {
        row.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        for (_, words) in row {
            out.extend(words.into_iter().map(|w| Word { line: n, ..w }));
            n += 1;
        }
    }
    out
}

/// Joins words: no spaces between CJK characters, newline between lines.
pub fn join(words: &[Word]) -> String {
    let mut s = String::new();
    let mut last: Option<&Word> = None;
    for w in words {
        if let Some(l) = last {
            if l.line != w.line {
                s.push('\n');
            } else {
                let a = l.text.chars().last().unwrap_or(' ');
                let b = w.text.chars().next().unwrap_or(' ');
                // Between CJK and Latin the engine does not report whether a
                // space existed, so trust the visible gap.
                let gap = w.rect.x - l.rect.right();
                let mixed = is_cjk(a) != is_cjk(b);
                if !(is_cjk(a) && is_cjk(b) || mixed && gap < l.rect.h.max(w.rect.h) * 0.2) {
                    s.push(' ');
                }
            }
        }
        s.push_str(&w.text);
        last = Some(w);
    }
    s.trim().to_string()
}

/// Index of the word at, or nearest to, a point. Lines win over columns.
pub fn nearest(words: &[Word], q: P) -> Option<usize> {
    let gap = |lo: f32, hi: f32, v: f32| (lo - v).max(v - hi).max(0.0);
    words
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let cost = |w: &Word| {
                gap(w.rect.y, w.rect.bottom(), q.y) * 1000.0 + gap(w.rect.x, w.rect.right(), q.x)
            };
            cost(a).total_cmp(&cost(b))
        })
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(t: &str, x: f32, y: f32, wd: f32) -> Word {
        Word { text: t.into(), rect: r(x, y, wd, 20.0), line: 0 }
    }

    #[test]
    fn orders_rows_and_joins_mixed_text() {
        let words = order_lines(vec![
            vec![w("second", 0.0, 50.0, 60.0), w("line", 70.0, 50.0, 40.0)],
            vec![w("右", 300.0, 2.0, 20.0)],
            vec![w("你", 0.0, 0.0, 20.0), w("好", 20.0, 0.0, 20.0), w("Rust", 41.0, 0.0, 40.0), w("！", 82.0, 0.0, 10.0)],
            vec![],
        ]);
        assert_eq!(join(&words), "你好Rust！\n右\nsecond line");
    }

    #[test]
    fn nearest_prefers_the_line() {
        let ws = [w("a", 0.0, 0.0, 10.0), w("b", 500.0, 0.0, 10.0), w("c", 100.0, 30.0, 10.0)];
        assert_eq!(nearest(&ws, p(480.0, 10.0)), Some(1));
        assert_eq!(nearest(&ws, p(400.0, 45.0)), Some(2));
        assert_eq!(nearest(&[], p(0.0, 0.0)), None);
    }
}
