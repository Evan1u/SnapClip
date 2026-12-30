//! What is new, told once after an update.

use super::lang::Text;
use super::update::parse_version;

/// The version these notes are about. Later ones without notes stay quiet.
pub const VERSION: &str = "2.5.0";

pub const NOTES: [(Text, Text); 3] = [
    (
        Text("历史截图会保留", "Screenshots Are Kept"),
        Text(
            "以前只在内存里放三张，现在存成本机的图片文件，退出和更新后还在。默认保留 20 张，可以改成 50、100、200 张或不限。更多的在“截图仓库”里，点“查看全部”打开。",
            "Your history used to be three pictures in memory. Now it is saved as files on this PC and survives quitting and updates. It keeps 20 by default, or 50, 100, 200 or all of them. Click View All to open the library.",
        ),
    ),
    (
        Text("这些文件没有加密", "The Files Are Not Encrypted"),
        Text(
            "历史截图不上传，也不加密。在“设置 → 历史截图”里可以看占用的空间，随时清空。",
            "The history is never uploaded, and it is not encrypted. See its size and clear it at any time in Settings → History.",
        ),
    ),
    (
        Text("选择显示哪些功能", "Choose What You See"),
        Text(
            "在“设置 → 功能”里关掉用不到的功能，工具栏和屏幕上方的工具条会跟着变短，对应的快捷键也停用。",
            "Turn off what you don't use in Settings → Features. The toolbar and the bar at the top get shorter, and the keys of hidden features stop working.",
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
        assert!(is_due(Some("2.4.0"), false));
        assert!(!is_due(Some(VERSION), false));
        assert!(!is_due(Some("2.10.0"), false));
        assert!(parse_version(VERSION) <= parse_version(env!("CARGO_PKG_VERSION")));
    }
}
