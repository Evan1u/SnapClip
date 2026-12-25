//! What is new, told once after an update.

use super::lang::Text;
use super::update::parse_version;

/// The version these notes are about. Later ones without notes stay quiet.
pub const VERSION: &str = "2.3.0";

pub const NOTES: [(Text, Text); 3] = [
    (
        Text("录屏", "Screen Recording"),
        Text(
            "按截图快捷键，点屏幕上方的“录屏”，框选区域就能录。可以存成 MP4 或 GIF，也能录下电脑声音、麦克风和摄像头。",
            "Press the capture shortcut, click Record at the top of the screen and choose an area. Save an MP4 or a GIF, with sound, microphone and camera.",
        ),
    ),
    (
        Text("屏幕上方的工具条", "A Bar at the Top of the Screen"),
        Text(
            "截图时直接切换到长截图、录屏或提取文字。挡住内容时，可以拖到别处。",
            "Switch to a long screenshot, a recording or copying text while you capture. Drag the bar if it is in the way.",
        ),
    ),
    (
        Text("更新提醒", "Update Reminders"),
        Text(
            "有新版本时，托盘图标上会出现一个小圆点，点开菜单，最上面就能更新。",
            "A dot on the tray icon tells you about a new version. Open the menu and update right at the top.",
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
        assert!(is_due(Some("2.2.9"), false));
        assert!(!is_due(Some(VERSION), false));
        assert!(!is_due(Some("2.10.0"), false));
        assert!(parse_version(VERSION) <= parse_version(env!("CARGO_PKG_VERSION")));
    }
}
