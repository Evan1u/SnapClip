//! Table text for spreadsheets, documents and Markdown. Values are never
//! corrected here; doubtful ones are only marked, for the user to look at.
//! The Mac version is TableExport.swift, tested with the same examples.

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// 1234, 1,234 or 1,234.50, without a sign.
fn plain_number(s: &str) -> bool {
    let (whole, rest) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    let mut groups = whole.split(',');
    let first = groups.next().unwrap_or("");
    let mut more = groups.peekable();
    let grouped = more.peek().is_none() || first.len() <= 3;
    digits(first) && grouped && more.all(|g| g.len() == 3 && digits(g)) && rest.is_none_or(digits)
}

/// A number as reports write it: -1,208.00, (120.50), +6.50%, $90.10
fn number(s: &str) -> bool {
    let s = s.strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or(s);
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    let s = s.strip_prefix(['$', '€', '£', '¥', '￥']).unwrap_or(s);
    plain_number(s.strip_suffix('%').unwrap_or(s))
}

/// A spreadsheet might run this instead of showing it.
pub fn formula(s: &str) -> bool {
    s.chars().count() > 1 && s.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']) && !number(s)
}

/// 007 and numbers that a spreadsheet would round or shorten.
fn is_code(s: &str) -> bool {
    digits(s) && (s.len() > 1 && s.starts_with('0') || s.len() >= 12)
}

/// 1-2, 1/2, 3月 and 12E5, which would turn into dates and powers.
fn changes(s: &str) -> bool {
    let parts: Vec<&str> = s.split(['-', '/']).collect();
    let short = |p: &&str| digits(p) && p.len() <= 2;
    let power = s.split_once(['E', 'e']).is_some_and(|(a, b)| digits(a) && digits(b));
    let month = s.split_once('月').is_some_and(|(a, b)| digits(a) && (b.is_empty() || b.strip_suffix('日').is_some_and(digits)));
    parts.len() > 1 && parts.iter().all(short) || power || month
}

/// Cells to keep exactly as they are. Plain numbers in a column of codes
/// belong to them.
fn as_text(rows: &[Vec<String>]) -> Vec<Vec<bool>> {
    let codes: Vec<bool> = (0..width(rows)).map(|c| rows.iter().any(|r| is_code(&r[c]))).collect();
    rows.iter()
        .map(|r| r.iter().enumerate().map(|(c, s)| codes[c] && digits(s) || changes(s) || formula(s)).collect())
        .collect()
}

fn width(rows: &[Vec<String>]) -> usize {
    rows.first().map_or(0, Vec::len)
}

/// Cells that may have been misread: broken numbers, letters in numbers, and
/// codes in which 0 and O, or 1, I and l, cannot be told apart.
pub fn doubtful(rows: &[Vec<String>]) -> Vec<Vec<bool>> {
    let alike = |c: char| "OoIlSB".contains(c);
    let numeric: Vec<bool> = (0..width(rows))
        .map(|c| {
            let filled = rows.iter().skip(1).filter(|r| !r[c].is_empty());
            let (all, good) = filled.fold((0, 0), |(a, g), r| (a + 1, g + number(&r[c]) as usize));
            good * 2 > all
        })
        .collect();
    let check = |c: usize, s: &str| {
        let has = |f: fn(char) -> bool| s.chars().any(f);
        let digit = has(|c| c.is_ascii_digit());
        let sign = |c: char| c.is_ascii_digit() || " ,.%()+-$€£¥￥".contains(c);
        let broken = digit && s.chars().all(|c| c.is_ascii_digit() || ",.".contains(c)) && !plain_number(s);
        let mixed = numeric[c] && digit && has(|c| c.is_ascii_alphabetic()) && s.chars().all(|c| sign(c) || alike(c));
        let code = s.len() >= 5
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
            && has(|c| c.is_ascii_uppercase())
            && !has(|c| c.is_ascii_lowercase() && c != 'l' && c != 'o')
            && (digit || s.contains('-'))
            && has(|c| "0O1Il".contains(c));
        broken || mixed || code
    };
    rows.iter().map(|r| r.iter().enumerate().map(|(c, s)| check(c, s)).collect()).collect()
}

/// For plain text fields and spreadsheets that do not take HTML.
pub fn tsv(rows: &[Vec<String>]) -> String {
    let cell = |s: &String| match s {
        s if formula(s) => format!(" {s}"),
        s if s.starts_with('"') => format!("\"{}\"", s.replace('"', "\"\"")),
        s => s.clone(),
    };
    rows.iter().map(|r| r.iter().map(cell).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n")
}

pub fn html(rows: &[Vec<String>]) -> String {
    let text = as_text(rows);
    let mut out = String::from("<table>");
    for (r, row) in rows.iter().enumerate() {
        out += "<tr>";
        for (c, s) in row.iter().enumerate() {
            // Excel's own mark for a text cell. Others ignore it, so a space
            // in front also keeps them from running a formula.
            out += if text[r][c] { "<td style=\"mso-number-format:'\\@'\">" } else { "<td>" };
            if formula(s) {
                out += "&#160;";
            }
            out += &s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            out += "</td>";
        }
        out += "</tr>";
    }
    out + "</table>"
}

/// The first row becomes the heading, which Markdown cannot do without.
pub fn markdown(rows: &[Vec<String>]) -> String {
    let cell = |s: &String| {
        s.chars().fold(String::new(), |mut o, c| {
            if "\\|<*`".contains(c) {
                o.push('\\');
            }
            o.push(c);
            o
        })
    };
    let mut lines: Vec<String> =
        rows.iter().map(|r| format!("| {} |", r.iter().map(cell).collect::<Vec<_>>().join(" | "))).collect();
    lines.insert(1.min(lines.len()), format!("|{}", " --- |".repeat(width(rows))));
    lines.join("\n")
}

/// The clipboard format "HTML Format": positions are counted in bytes.
pub fn clipboard_html(fragment: &str) -> String {
    let head = |a: usize, b: usize, c: usize, d: usize| {
        format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n")
    };
    let (before, after) = ("<html><body><!--StartFragment-->", "<!--EndFragment--></body></html>");
    let start = head(0, 0, 0, 0).len();
    let from = start + before.len();
    let to = from + fragment.len();
    format!("{}{before}{fragment}{after}", head(start, to + after.len(), from, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn writes_the_shared_examples() {
        let path = format!("{}/../fixtures/tables/export.json", env!("CARGO_MANIFEST_DIR"));
        let v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let strings = |v: &Value| v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect::<Vec<_>>();
        let rows: Vec<Vec<String>> = v["rows"].as_array().unwrap().iter().map(strings).collect();
        let marked = |m: Vec<Vec<bool>>| -> Vec<String> {
            rows.iter().zip(m).flat_map(|(r, m)| r.iter().zip(m).filter(|c| c.1).map(|c| c.0.clone()).collect::<Vec<_>>()).collect()
        };
        assert_eq!(marked(as_text(&rows)), strings(&v["text"]));
        assert_eq!(marked(doubtful(&rows)), strings(&v["doubtful"]));
        assert_eq!(rows.iter().flatten().filter(|s| formula(s)).cloned().collect::<Vec<_>>(), strings(&v["formula"]));
        assert_eq!(tsv(&rows).split('\n').collect::<Vec<_>>(), strings(&v["tsv"]));
        assert_eq!(markdown(&rows).split('\n').collect::<Vec<_>>(), strings(&v["markdown"]));
        assert_eq!(html(&rows).replace("</tr>", "</tr>\n").split('\n').collect::<Vec<_>>(), strings(&v["html"]));
    }

    #[test]
    fn clipboard_positions_count_bytes() {
        let s = clipboard_html("<table>项目</table>");
        let at = |name: &str| s.split(name).nth(1).unwrap()[..10].parse::<usize>().unwrap();
        assert_eq!(&s[at("StartFragment:")..at("EndFragment:")], "<table>项目</table>");
        assert_eq!(&s[at("StartHTML:")..at("EndHTML:")][..6], "<html>");
        assert_eq!(at("EndHTML:"), s.len());
    }
}
