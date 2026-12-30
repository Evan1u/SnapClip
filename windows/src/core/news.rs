//! What is new, told once after an update.

use super::lang::Text;
use super::update::parse_version;

/// The version these notes are about. Later ones without notes stay quiet.
pub const VERSION: &str = "2.6.0";

pub const NOTES: [(Text, Text); 2] = [
    (
        Text("自己选截图仓库的位置", "Choose Where the Library Is Kept"),
        Text(
            "在“设置 → 历史截图”里换一个文件夹，已有的截图会一起搬过去。这些图片没有加密，选同步文件夹时请留意。",
            "Pick another folder in Settings → History, and your screenshots move along. The pictures are not encrypted, so take care with synced folders.",
        ),
    ),
    (
        Text("截图仓库随时能打开", "The Library Is Always at Hand"),
        Text(
            "“截图仓库”按钮一直在托盘面板里“最近截图”的右侧。清空历史截图改到了仓库窗口和设置里。",
            "Its button is always to the right of Recent in the tray panel. Clearing the history is now in the library window and in Settings.",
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
