//! Interface language. Every text sits next to its translation, so switching
//! takes effect with the next repaint.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Lang {
    #[default]
    System,
    Chinese,
    English,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::System, Lang::Chinese, Lang::English];

    /// Unknown numbers, from a newer version perhaps, follow the system.
    pub fn from_number(n: u32) -> Lang {
        Lang::ALL.get(n as usize).copied().unwrap_or_default()
    }

    pub fn is_chinese(self, system_is_chinese: bool) -> bool {
        match self {
            Lang::System => system_is_chinese,
            Lang::Chinese => true,
            Lang::English => false,
        }
    }

    /// Languages are listed under their own name, so anyone can find theirs.
    pub fn name(self) -> &'static str {
        match self {
            Lang::System => tr("跟随系统", "System"),
            Lang::Chinese => "简体中文",
            Lang::English => "English",
        }
    }
}

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_english(on: bool) {
    ENGLISH.store(on, Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Picks the text for the current language.
pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    Text(zh, en).get()
}

/// A text for constants and stored messages, looked up when it is shown.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Text(pub &'static str, pub &'static str);

impl Text {
    pub fn get(self) -> &'static str {
        if english() {
            self.1
        } else {
            self.0
        }
    }
}

/// A composed message kept in both languages.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Message {
    pub zh: String,
    pub en: String,
}

impl Message {
    pub fn get(&self) -> &str {
        if english() {
            &self.en
        } else {
            &self.zh
        }
    }
}

/// Text that is already final, such as an error from the system.
impl From<String> for Message {
    fn from(s: String) -> Self {
        Message { zh: s.clone(), en: s }
    }
}

/// `format!` in the current language.
#[macro_export]
macro_rules! trf {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::core::lang::english() { format!($en $(, $arg)*) } else { format!($zh $(, $arg)*) }
    };
}

/// `format!` in both languages, for messages that stay on screen.
#[macro_export]
macro_rules! message {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        $crate::core::lang::Message { zh: format!($zh $(, $arg)*), en: format!($en $(, $arg)*) }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    // Never switches the global language: other tests run at the same time.
    #[test]
    fn choice_wins_over_system() {
        assert!(Lang::System.is_chinese(true));
        assert!(!Lang::System.is_chinese(false));
        assert!(Lang::Chinese.is_chinese(false));
        assert!(!Lang::English.is_chinese(true));
    }

    #[test]
    fn stored_numbers() {
        for l in Lang::ALL {
            assert_eq!(Lang::from_number(l as u32), l);
        }
        assert_eq!(Lang::from_number(77), Lang::System);
    }

    #[test]
    fn messages_keep_both_languages() {
        let v = "2.1.0";
        let m = message!("新版本 v{v}，{}", "Version {v}, {}", 3);
        assert_eq!((m.zh.as_str(), m.en.as_str()), ("新版本 v2.1.0，3", "Version 2.1.0, 3"));
    }
}
