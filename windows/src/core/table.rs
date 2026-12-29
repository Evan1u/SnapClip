//! Rebuilds a table from recognized words, using only where they are.
//! The Mac version (TableExtractor.swift) follows the same steps.

use super::geom::*;
use super::ocr::{is_cjk, Word};

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// Every row has the same number of cells. Empty ones are "".
    pub rows: Vec<Vec<String>>,
    /// Some text did not fit the columns, so they may be wrong.
    pub uncertain: bool,
}

/// Words that belong together: one cell, or a part of one.
#[derive(Clone)]
struct Piece {
    words: Vec<Word>,
    rect: R,
    row: usize,
}

struct Column {
    from: f32,
    to: f32,
    rows: Vec<usize>,
}

/// How boxes from the engine can be trusted.
#[derive(Clone, Copy, PartialEq)]
pub enum Boxes {
    /// Exact, one per word or Chinese character. Gaps between them are real.
    Tight,
    /// One line is one cell most of the time. Its words are only roughly
    /// placed, and touch each other.
    Lines,
}

fn union(a: R, b: R) -> R {
    R::from_edges(a.x.min(b.x), a.y.min(b.y), a.right().max(b.right()), a.bottom().max(b.bottom()))
}

fn piece(words: Vec<Word>) -> Piece {
    let rect = words.iter().skip(1).fold(words[0].rect, |a, w| union(a, w.rect));
    Piece { words, rect, row: 0 }
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// Shared width as a part of the narrower one.
fn overlap(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.1.min(b.1) - a.0.max(b.0)) / (a.1 - a.0).min(b.1 - b.0).max(1.0)
}

const SAME_COLUMN: f32 = 0.2;

pub fn extract(words: &[Word], boxes: Boxes) -> Option<Table> {
    let words: Vec<Word> =
        words.iter().filter(|w| !w.text.trim().is_empty() && w.rect.w > 0.0 && w.rect.h > 0.0).cloned().collect();
    if words.len() < 4 {
        return None;
    }
    let mut pieces = pieces(words, boxes);
    let h = median(pieces.iter().map(|p| p.rect.h).collect());
    let mut count = number_rows(&mut pieces, h);
    if boxes == Boxes::Tight {
        pieces = rejoin(pieces, h);
    }
    let (columns, spanning, mut uncertain) = columns(&pieces, h);
    if columns.len() < 2 || count < 2 || !aligned(&pieces, &columns, &spanning, h) {
        return None;
    }

    // Cells hold pieces from top to bottom, then left to right.
    let mut grid: Vec<Vec<Vec<Piece>>> = vec![vec![Vec::new(); columns.len()]; count];
    let centers = row_centers(&pieces, count);
    for (i, p) in pieces.iter().enumerate() {
        let span = (p.rect.x, p.rect.right());
        if !spanning.contains(&i) {
            grid[p.row][best_column(&columns, span)].push(p.clone());
            continue;
        }
        let hit: Vec<usize> = (0..columns.len())
            .filter(|c| overlap((columns[*c].from, columns[*c].to), span) > SAME_COLUMN)
            .collect();
        if let Some(parts) = split(p, &columns, &hit, h, boxes) {
            for (c, part) in parts {
                grid[p.row][c].push(part);
            }
        } else {
            // A title, or a heading over several columns.
            let alone = pieces.iter().filter(|q| q.row == p.row).count() == 1;
            grid[p.row][if alone { 0 } else { hit[0] }].push(p.clone());
            uncertain |= p.row > 1;
        }
    }
    join_wrapped(&mut grid, centers);
    count = grid.len();

    let full = grid.iter().filter(|r| r.iter().filter(|c| !c.is_empty()).count() >= 2).count();
    if count < 2 || full < 2 || full * 2 <= count {
        return None;
    }
    let rows = grid.into_iter().map(|r| r.into_iter().map(|c| cell_text(c, boxes, h)).collect()).collect();
    Some(Table { rows, uncertain })
}

/// Cuts the lines of the engine where there is room for a column border.
fn pieces(words: Vec<Word>, boxes: Boxes) -> Vec<Piece> {
    let h = median(words.iter().map(|w| w.rect.h).collect());
    let mut lines: Vec<Vec<Word>> = Vec::new();
    for w in words {
        match lines.iter_mut().find(|l| l[0].line == w.line) {
            Some(l) => l.push(w),
            None => lines.push(vec![w]),
        }
    }
    let mut out = Vec::new();
    for mut line in lines {
        line.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        let mut part: Vec<Word> = Vec::new();
        for w in line {
            if boxes == Boxes::Tight && part.last().is_some_and(|l| w.rect.x - l.rect.right() > h * 0.8) {
                out.push(piece(std::mem::take(&mut part)));
            }
            part.push(w);
        }
        out.push(piece(part));
    }
    out
}

/// Numbers the rows of text from the top. Returns how many there are.
fn number_rows(pieces: &mut [Piece], h: f32) -> usize {
    pieces.sort_by(|a, b| a.rect.center().y.total_cmp(&b.rect.center().y));
    let (mut row, mut sum, mut n) = (0, 0.0, 0.0);
    for p in pieces.iter_mut() {
        let y = p.rect.center().y;
        // Against the middle of the row, or rows would grow into each other.
        if n > 0.0 && (y - sum / n).abs() > h * 0.5 {
            row += 1;
            (sum, n) = (0.0, 0.0);
        }
        p.row = row;
        (sum, n) = (sum + y, n + 1.0);
    }
    row + 1
}

fn row_centers(pieces: &[Piece], count: usize) -> Vec<f32> {
    (0..count)
        .map(|r| {
            let y: Vec<f32> = pieces.iter().filter(|p| p.row == r).map(|p| p.rect.center().y).collect();
            y.iter().sum::<f32>() / y.len() as f32
        })
        .collect()
}

/// The engine sometimes breaks a line in the middle of a cell.
fn rejoin(mut pieces: Vec<Piece>, h: f32) -> Vec<Piece> {
    pieces.sort_by(|a, b| a.row.cmp(&b.row).then(a.rect.x.total_cmp(&b.rect.x)));
    let mut out: Vec<Piece> = Vec::new();
    for p in pieces {
        match out.last_mut() {
            Some(l) if l.row == p.row && p.rect.x - l.rect.right() < h * 0.5 => {
                l.rect = union(l.rect, p.rect);
                l.words.extend(p.words);
            }
            _ => out.push(p),
        }
    }
    out
}

/// Finds columns as groups of pieces above each other, so that neither empty
/// cells nor the alignment matter. Also returns the pieces that lie across
/// several columns, and whether something had to be guessed.
fn columns(pieces: &[Piece], h: f32) -> (Vec<Column>, Vec<usize>, bool) {
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    // Narrow ones first: they are the least likely to cross a border.
    order.sort_by(|a, b| pieces[*a].rect.w.total_cmp(&pieces[*b].rect.w));
    let mut cols: Vec<Column> = Vec::new();
    let mut spanning = Vec::new();
    let mut later = Vec::new();
    let share_row = |a: &Column, b: &Column| a.rows.iter().any(|r| b.rows.contains(r));
    for round in 0..2 {
        for i in if round == 0 { std::mem::take(&mut order) } else { std::mem::take(&mut later) } {
            let p = &pieces[i];
            let span = (p.rect.x, p.rect.right());
            let hit: Vec<usize> =
                (0..cols.len()).filter(|c| overlap((cols[*c].from, cols[*c].to), span) > SAME_COLUMN).collect();
            if hit.len() > 1 && round == 0 {
                later.push(i);
                continue;
            }
            // Side by side in some row, so these are separate columns.
            if hit.iter().any(|a| hit.iter().any(|b| a < b && share_row(&cols[*a], &cols[*b]))) {
                spanning.push(i);
                continue;
            }
            let mut all = Column { from: span.0, to: span.1, rows: vec![p.row] };
            for c in hit.into_iter().rev() {
                let c = cols.remove(c);
                all.from = all.from.min(c.from);
                all.to = all.to.max(c.to);
                all.rows.extend(c.rows);
            }
            cols.push(all);
        }
    }
    cols.sort_by(|a, b| a.from.total_cmp(&b.from));
    // A single short heading on the other side of its narrow column.
    let mut guessed = false;
    let mut i = 1;
    while i < cols.len() {
        let (a, b) = (&cols[i - 1], &cols[i]);
        if a.rows.len().min(b.rows.len()) == 1 && !share_row(a, b) && b.from - a.to < h * 3.0 {
            let b = cols.remove(i);
            cols[i - 1].to = cols[i - 1].to.max(b.to);
            cols[i - 1].rows.extend(b.rows);
            guessed = true;
        } else {
            i += 1;
        }
    }
    (cols, spanning, guessed)
}

/// Cells of a real column share their left side, right side or middle. Code and
/// conversations do not, even if some of it happens to stand side by side.
fn aligned(pieces: &[Piece], columns: &[Column], spanning: &[usize], h: f32) -> bool {
    let mut cells: Vec<Vec<R>> = vec![Vec::new(); columns.len()];
    for (_, p) in pieces.iter().enumerate().filter(|(i, _)| !spanning.contains(i)) {
        cells[best_column(columns, (p.rect.x, p.rect.right()))].push(p.rect);
    }
    let good = cells.iter().filter(|c| c.len() > 1).filter(|c| {
        [|b: &R| b.x, |b: &R| b.right(), |b: &R| b.center().x].iter().any(|side| {
            let middle = median(c.iter().map(side).collect());
            c.iter().filter(|b| (side(b) - middle).abs() < h * 0.5).count() * 5 >= c.len() * 3
        })
    });
    good.count() * 2 > columns.len()
}

fn best_column(columns: &[Column], span: (f32, f32)) -> usize {
    let shared = |c: &Column| c.to.min(span.1) - c.from.max(span.0);
    (0..columns.len()).max_by(|a, b| shared(&columns[*a]).total_cmp(&shared(&columns[*b]))).unwrap_or(0)
}

/// Takes apart cells that were read as one, unless it looks like a title.
fn split(p: &Piece, columns: &[Column], hit: &[usize], h: f32, boxes: Boxes) -> Option<Vec<(usize, Piece)>> {
    let mut parts: Vec<(usize, Vec<Word>)> = Vec::new();
    for w in &p.words {
        let c = best_column(columns, (w.rect.x, w.rect.right()));
        match parts.last_mut() {
            Some((last, part)) if *last == c => part.push(w.clone()),
            Some((last, _)) if *last > c => return None,
            _ => parts.push((c, vec![w.clone()])),
        }
    }
    let fits = match boxes {
        Boxes::Tight => parts.windows(2).all(|v| v[1].1[0].rect.x - v[0].1.last().unwrap().rect.right() > h * 0.5),
        Boxes::Lines => {
            let numbers = p.words.iter().filter(|w| w.text.starts_with(|c: char| c.is_ascii_digit())).count();
            parts.len() >= hit.len() && (numbers * 2 >= p.words.len() || p.words.len() == hit.len())
        }
    };
    (parts.len() > 1 && fits).then(|| parts.into_iter().map(|(c, w)| (c, Piece { row: p.row, ..piece(w) })).collect())
}

/// Lines of a wrapped cell are closer to each other than rows are.
fn join_wrapped(grid: &mut Vec<Vec<Vec<Piece>>>, mut centers: Vec<f32>) {
    let mut steps: Vec<f32> = centers.windows(2).map(|c| c[1] - c[0]).collect();
    if steps.len() < 2 {
        return;
    }
    steps.sort_by(f32::total_cmp);
    let step = steps[steps.len() * 3 / 4];
    let has_digit = |c: &[Piece]| c.iter().any(|p| p.words.iter().any(|w| w.text.contains(|c: char| c.is_ascii_digit())));
    let mut i = 1;
    let mut last = centers[0];
    while i < grid.len() {
        let filled = |r: &Vec<Vec<Piece>>| r.iter().filter(|c| !c.is_empty()).count();
        let few = filled(&grid[i]).min(filled(&grid[i - 1])) * 2 <= grid[i].len();
        // Two numbers above each other are two values.
        let clash = (0..grid[i].len()).any(|c| {
            let (a, b) = (&grid[i - 1][c], &grid[i][c]);
            !a.is_empty() && !b.is_empty() && has_digit(a) && has_digit(b)
        });
        if centers[i] - last <= step * 0.7 && few && !clash {
            let below = grid.remove(i);
            for (c, cell) in below.into_iter().enumerate() {
                grid[i - 1][c].extend(cell);
            }
            last = centers.remove(i);
        } else {
            last = centers[i];
            i += 1;
        }
    }
}

// MARK: text of a cell

fn cell_text(mut pieces: Vec<Piece>, boxes: Boxes, h: f32) -> String {
    pieces.sort_by(|a, b| a.row.cmp(&b.row).then(a.rect.x.total_cmp(&b.rect.x)));
    let mut out = String::new();
    for (n, p) in pieces.iter_mut().enumerate() {
        if boxes == Boxes::Tight {
            repair_numbers(&mut p.words);
        }
        for (i, w) in p.words.iter().enumerate() {
            let (a, b) = (out.chars().last(), w.text.chars().next());
            let both_cjk = a.is_some_and(is_cjk) && b.is_some_and(is_cjk);
            let space = match i.checked_sub(1).map(|i| p.words[i].rect) {
                None => n > 0 && !both_cjk,
                Some(_) if boxes == Boxes::Lines => true,
                Some(l) => !both_cjk && w.rect.x - l.right() > h * 0.22,
            };
            if space {
                out.push(' ');
            }
            out.push_str(w.text.trim());
        }
    }
    half_width(&out)
}

/// The Chinese engine of Windows reads the point in 12.50 as a comma, and a
/// minus sign as the character for one. Shape and place tell what it was.
fn repair_numbers(words: &mut [Word]) {
    for i in 0..words.len() {
        let w = &words[i];
        let near = |a: &Word, b: &Word| b.rect.x - a.rect.right() < a.rect.h.max(b.rect.h) * 0.4;
        let before = i.checked_sub(1).map(|j| &words[j]).filter(|b| near(b, w));
        let after = words.get(i + 1).filter(|a| near(w, a));
        let digit_before = before.filter(|b| b.text.ends_with(|c: char| c.is_ascii_digit()));
        let digit_after = after.filter(|a| a.text.starts_with(|c: char| c.is_ascii_digit()));
        let new = match w.text.as_str() {
            "，" | "," | "．" | "." | "·" | "。" | "、" => match (digit_before, digit_after) {
                (Some(b), Some(_)) => {
                    // A comma hangs below the line, a point stands on it.
                    let below = (w.rect.bottom() - b.rect.bottom()) / b.rect.h;
                    match below {
                        d if d > 0.14 => ",",
                        d if d > -0.2 => ".",
                        _ => continue,
                    }
                }
                _ => continue,
            },
            "一" | "—" | "–" | "－" => {
                let next = after.is_some_and(|a| a.text.starts_with(|c: char| c.is_ascii_alphanumeric()));
                let alone = before.is_none_or(|b| b.text.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '('));
                let short = w.rect.h < w.rect.w * 0.6 && after.is_some_and(|a| w.rect.w < a.rect.h * 0.6);
                if !(next && alone && short) {
                    continue;
                }
                "-"
            }
            _ => continue,
        };
        words[i].text = new.into();
    }
}

/// Without Chinese text around them, wide signs are a reading mistake, and
/// would keep a spreadsheet from seeing the number.
fn half_width(s: &str) -> String {
    let sign = |c: char| ('\u{FF01}'..='\u{FF5E}').contains(&c);
    let chinese = s.chars().any(|c| is_cjk(c) && !sign(c));
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let mut last = None;
    s.chars()
        .map(|c| {
            let narrow = sign(c) && (!chinese || c == '％' && digit(last));
            last = Some(c);
            if narrow { char::from_u32(c as u32 - 0xFEE0).unwrap_or(c) } else { c }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn read(name: &str) -> Value {
        let path = format!("{}/../fixtures/tables/{name}.json", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    fn words(v: &Value, zoom: f32) -> Vec<Word> {
        let n = |v: &Value| v.as_f64().unwrap() as f32 * zoom;
        v.as_array()
            .unwrap()
            .iter()
            .map(|w| Word {
                text: w[0].as_str().unwrap().into(),
                rect: r(n(&w[1]), n(&w[2]), n(&w[3]), n(&w[4])),
                line: w[5].as_u64().unwrap() as usize,
            })
            .collect()
    }

    /// Real results of both systems for the pictures in fixtures/tables.
    #[test]
    fn rebuilds_tables_from_real_results() {
        let expected = read("expected");
        let mut wrong = String::new();
        for (system, boxes) in [("windows", Boxes::Tight), ("mac", Boxes::Lines)] {
            let file = read(system);
            for (name, found) in file["words"].as_object().unwrap() {
                let base = name.split('@').next().unwrap();
                // What the system itself misread is listed next to its words,
                // by text or by "row,column".
                let misread = &file["misread"][name];
                let want: Option<Vec<Vec<String>>> = expected[base].as_array().map(|rows| {
                    rows.iter()
                        .enumerate()
                        .map(|(y, r)| {
                            let cell = |(x, c): (usize, &Value)| {
                                let c = c.as_str().unwrap();
                                let read = misread[format!("{y},{x}")].as_str().or(misread[c].as_str());
                                read.unwrap_or(c).to_string()
                            };
                            r.as_array().unwrap().iter().enumerate().map(cell).collect()
                        })
                        .collect()
                });
                for zoom in [1.0, 2.0] {
                    let mut w = words(found, zoom);
                    for _ in 0..2 {
                        let got = extract(&w, boxes);
                        if got.as_ref().map(|t| &t.rows) != want.as_ref() {
                            let rows = |t: Option<Vec<Vec<String>>>| {
                                t.unwrap_or_default().iter().map(|r| r.join(" | ")).collect::<Vec<_>>()
                            };
                            let (got, want) = (rows(got.map(|t| t.rows)), rows(want.clone()));
                            wrong += &format!("{system} {name}: {} rows, not {}\n", got.len(), want.len());
                            for (g, w) in got.iter().zip(&want).filter(|(g, w)| g != w) {
                                wrong += &format!("  got  {g}\n  want {w}\n");
                            }
                        }
                        w.reverse();
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong}");
    }

    #[test]
    fn too_little_is_no_table() {
        assert_eq!(extract(&[], Boxes::Tight), None);
    }
}
