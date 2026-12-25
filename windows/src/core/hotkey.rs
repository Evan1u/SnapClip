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

/// What the keyboard hook does with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Pass,
    Swallow,
    /// Swallow and run the shortcut with this index.
    Fire(usize),
    /// Swallow and report the combination to the settings.
    Record(Hotkey),
}

/// Picks the shortcuts out of all key events.
pub struct Grabber {
    /// Swallowed key that is still down, and when it was last seen.
    held: Option<(u32, u32)>,
}

impl Grabber {
    /// Longer than the slowest key repeat. After that, a missing key-up (screen
    /// locked, say) must not make the shortcut look held forever.
    const REPEAT_MS: u32 = 1500;

    pub const fn new() -> Self {
        Grabber { held: None }
    }

    /// `mods` is only asked for when the answer matters.
    pub fn on_key(
        &mut self, vk: u32, down: bool, time: u32, mods: impl Fn() -> u32, keys: [Option<Hotkey>; 2], recording: bool,
    ) -> Action {
        if let Some((_, last)) = self.held.filter(|(k, _)| *k == vk) {
            if !down {
                self.held = None;
                return Action::Swallow;
            }
            if time.wrapping_sub(last) < Self::REPEAT_MS {
                self.held = Some((vk, time));
                return Action::Swallow;
            }
            self.held = None;
        }
        if !down || !(recording || keys.iter().flatten().any(|k| k.vk == vk)) {
            return Action::Pass;
        }
        let pressed = Hotkey { mods: mods(), vk };
        let action = if recording {
            if !pressed.is_valid() {
                return Action::Pass;
            }
            Action::Record(pressed)
        } else {
            match keys.iter().position(|k| *k == Some(pressed)) {
                Some(i) => Action::Fire(i),
                None => return Action::Pass,
            }
        };
        self.held = Some((vk, time));
        action
    }
}

impl Default for Grabber {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYS: [Option<Hotkey>; 2] = [Some(Hotkey::REGION), Some(Hotkey::SCREEN)];

    #[test]
    fn grabs_only_the_exact_shortcut() {
        let mut g = Grabber::new();
        let mut key = |vk, down, t, mods| g.on_key(vk, down, t, || mods, KEYS, false);
        assert_eq!(key(0x41, true, 0, 0), Action::Pass);
        assert_eq!(key(0x41, false, 1, 0), Action::Pass);
        assert_eq!(key(0x41, true, 2, CTRL), Action::Pass);
        assert_eq!(key(0x41, true, 3, CTRL | SHIFT | ALT), Action::Pass);
        assert_eq!(key(0x42, true, 4, CTRL | SHIFT), Action::Pass);
        assert_eq!(key(0x41, true, 5, ALT | SHIFT), Action::Fire(1));
    }

    #[test]
    fn fires_once_while_held() {
        let mut g = Grabber::new();
        let mut key = |vk, down, t, mods| g.on_key(vk, down, t, || mods, KEYS, false);
        assert_eq!(key(0x41, true, 0, CTRL | SHIFT), Action::Fire(0));
        assert_eq!(key(0x41, true, 500, CTRL | SHIFT), Action::Swallow);
        // Modifiers released first: no stray letters.
        assert_eq!(key(0x41, true, 530, 0), Action::Swallow);
        assert_eq!(key(0x41, false, 560, 0), Action::Swallow);
        assert_eq!(key(0x41, true, 600, 0), Action::Pass);
        assert_eq!(key(0x41, true, 700, CTRL | SHIFT), Action::Fire(0));
        // The key-up got lost.
        assert_eq!(key(0x41, true, 9000, CTRL | SHIFT), Action::Fire(0));
        assert_eq!(key(0x41, true, 20000, 0), Action::Pass);
    }

    #[test]
    fn records_valid_combinations() {
        let mut g = Grabber::new();
        let mut key = |vk, mods| g.on_key(vk, true, 0, || mods, [None; 2], true);
        assert_eq!(key(0x11, CTRL), Action::Pass);
        assert_eq!(key(0x1B, 0), Action::Pass);
        assert_eq!(key(0x41, 0), Action::Pass);
        assert_eq!(key(0x41, CTRL | SHIFT), Action::Record(Hotkey::REGION));
        assert_eq!(key(0x41, CTRL | SHIFT), Action::Swallow);
    }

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
