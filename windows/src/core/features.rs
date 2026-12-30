//! The functions that can be hidden from the toolbar and from the bar at the
//! top of the screen. Selecting, undoing, cancelling and finishing always stay.

use super::lang;

/// The number is the bit in the settings, so it must never change. New ones go
/// to the end, and are visible to everyone at first.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Feature {
    Rect = 0,
    Ellipse = 1,
    Line = 2,
    Arrow = 3,
    Step = 4,
    Pen = 5,
    Text = 6,
    Mosaic = 7,
    Spot = 8,
    Crop = 9,
    Ocr = 10,
    Qr = 11,
    Long = 12,
    Pin = 13,
    Record = 14,
    Save = 15,
}

use Feature::*;

/// As listed in the settings: drawing on the picture, and everything else.
pub const DRAWING: [Feature; 10] = [Rect, Ellipse, Line, Arrow, Step, Pen, Text, Mosaic, Spot, Crop];
pub const OTHERS: [Feature; 6] = [Ocr, Qr, Long, Pin, Record, Save];

impl Feature {
    pub fn name(self) -> lang::Text {
        match self {
            Rect => lang::Text("矩形", "Rectangle"),
            Ellipse => lang::Text("椭圆", "Ellipse"),
            Line => lang::Text("直线", "Line"),
            Arrow => lang::Text("箭头", "Arrow"),
            Step => lang::Text("序号", "Number"),
            Pen => lang::Text("画笔", "Brush"),
            Text => lang::Text("文字", "Text"),
            Mosaic => lang::Text("马赛克", "Mosaic"),
            Spot => lang::Text("高亮选框", "Spotlight"),
            Crop => lang::Text("裁剪", "Crop"),
            Ocr => lang::Text("文字识别", "Text Recognition"),
            Qr => lang::Text("二维码识别", "Scan QR Code"),
            Long => lang::Text("长截图", "Long Screenshot"),
            Pin => lang::Text("贴图", "Pin"),
            Record => lang::Text("录屏", "Record"),
            Save => lang::Text("保存到桌面", "Save to Desktop"),
        }
    }
}

/// What the user has turned off.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Hidden(pub u32);

impl Hidden {
    pub fn shows(self, f: Feature) -> bool {
        self.0 >> f as u32 & 1 == 0
    }

    pub fn toggled(self, f: Feature) -> Hidden {
        Hidden(self.0 ^ 1 << f as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_visible_at_first() {
        assert!(DRAWING.into_iter().chain(OTHERS).all(|f| Hidden::default().shows(f)));
    }

    #[test]
    fn each_feature_has_its_own_bit() {
        let all = || DRAWING.into_iter().chain(OTHERS);
        for f in all() {
            let hidden = Hidden::default().toggled(f);
            assert!(all().all(|g| hidden.shows(g) == (f != g)), "{f:?}");
            assert_eq!(hidden.toggled(f), Hidden::default());
        }
        // Stored on the computers of users.
        assert_eq!(Hidden::default().toggled(Step).toggled(Save), Hidden(1 << 4 | 1 << 15));
    }
}
