//! What is new, told once after an update.

use super::lang::Text;
use super::update::parse_version;

/// The version these notes are about. Later ones without notes stay quiet.
pub const VERSION: &str = "2.4.0";

pub const NOTES: [(Text, Text); 2] = [
    (
        Text("序号标注", "Numbered Steps"),
        Text(
            "点工具栏的 ① 或按 N，单击依次放上 1、2、3。按住拖动会带出箭头，双击可以改数字，删掉一个后面的自动补上。",
            "Click ① in the toolbar or press N, then click to place 1, 2, 3. Drag to add an arrow, double-click to change a number, and delete one to renumber the rest.",
        ),
    ),
    (
        Text("复制表格", "Copy Tables"),
        Text(
            "截图里有表格时，点工具栏的“文字识别”，会列出行和列，可以复制到 Excel，或复制成 Markdown。容易认错的格子标成橙色。",
            "When a picture shows a table, Text Recognition in the toolbar lists its rows and columns. Copy it for Excel or as Markdown. Cells that are easily misread are marked orange.",
        ),
    ),
];

/// `seen` is the version that ran last. Versions before 2.3.0 did not store
/// it, but a computer without any settings is a new one.
pub fn is_due(seen: Option<&str>, new_computer: bool) -> bool {
    match seen {
        Some(v) => parse_version(v) < parse_version(VERSION),
        None => !new_computer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn told_once_after_an_update() {
        assert!(is_due(None, false), "2.2.0 and older stored nothing");
        assert!(!is_due(None, true));
        assert!(is_due(Some("2.3.0"), false));
        assert!(!is_due(Some(VERSION), false));
        assert!(!is_due(Some("2.10.0"), false));
        assert!(parse_version(VERSION) <= parse_version(env!("CARGO_PKG_VERSION")));
    }
}
