//! Global shortcut value. Modifier bits match Win32 `MOD_*`.

pub const ALT: u32 = 1;
pub const CTRL: u32 = 2;
pub const SHIFT: u32 = 4;
pub const WIN: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: u32,
    pub vk: u32,
}

impl Hotkey {
    pub const REGION: Hotkey = Hotkey { mods: CTRL | SHIFT, vk: 0x41 };
    pub const SCREEN: Hotkey = Hotkey { mods: ALT | SHIFT, vk: 0x41 };
    /// Defaults of the first test build.
    pub const OLD_REGION: Hotkey = Hotkey { mods: ALT | SHIFT, vk: 0x34 };
    pub const OLD_SCREEN: Hotkey = Hotkey { mods: ALT | SHIFT, vk: 0x33 };

    pub fn pack(self) -> u32 {
        self.mods << 16 | self.vk
    }

    pub fn unpack(v: u32) -> Option<Hotkey> {
        let h = Hotkey { mods: v >> 16, vk: v & 0xFFFF };
        h.is_valid().then_some(h)
    }

    /// Needs a modifier plus a normal key. Print Screen may stand alone.
    pub fn is_valid(self) -> bool {
        self.mods < 16 && key_name(self.vk).is_some() && (self.mods != 0 || self.vk == 0x2C)
    }

    pub fn display(self) -> String {
        let mut s = String::new();
        for (bit, name) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+"), (WIN, "Win+")] {
            if self.mods & bit != 0 {
                s.push_str(name);
            }
        }
        s + &key_name(self.vk).unwrap_or_default()
    }
}

/// None for modifiers and keys that must not be used as a shortcut.
pub fn key_name(vk: u32) -> Option<String> {
    let fixed = match vk {
        0x20 => "Space",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2C => "PrtSc",
        0x2D => "Insert",
        0x2E => "Delete",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        0x30..=0x39 | 0x41..=0x5A => return Some((vk as u8 as char).to_string()),
        0x60..=0x69 => return Some(format!("Num{}", vk - 0x60)),
        0x70..=0x87 => return Some(format!("F{}", vk - 0x6F)),
        _ => return None,
    };
    Some(fixed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_roundtrip() {
        assert_eq!(Hotkey::REGION.display(), "Ctrl+Shift+A");
        assert_eq!(Hotkey::unpack(Hotkey::SCREEN.pack()), Some(Hotkey::SCREEN));
        assert_eq!(Hotkey { mods: CTRL | WIN, vk: 0x73 }.display(), "Ctrl+Win+F4");
    }

    #[test]
    fn validity() {
        assert!(!Hotkey { mods: 0, vk: 0x34 }.is_valid());
        assert!(Hotkey { mods: 0, vk: 0x2C }.is_valid());
        assert!(!Hotkey { mods: SHIFT, vk: 0x10 }.is_valid());
        assert_eq!(Hotkey::unpack(0), None);
        assert_eq!(Hotkey::unpack(u32::MAX), None);
    }
}
