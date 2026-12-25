//! In-memory history: newest first, at most three items, never persisted.

pub const CAPACITY: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl Stamp {
    pub fn time(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    /// `attempt` 1 has no suffix; later ones append " 2", " 3", ...
    pub fn file_name(&self, attempt: u32, extension: &str) -> String {
        let s = self;
        let base = format!(
            "SnapClip {:04}-{:02}-{:02} {:02}.{:02}.{:02}",
            s.year, s.month, s.day, s.hour, s.minute, s.second
        );
        if attempt <= 1 {
            format!("{base}.{extension}")
        } else {
            format!("{base} {attempt}.{extension}")
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OcrState {
    Idle,
    Working,
    Done(String),
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: u64,
    pub revision: u32,
    pub captured_at: Stamp,
    pub png: std::sync::Arc<Vec<u8>>,
    pub thumb: super::image::Image,
    pub ocr: OcrState,
}

#[derive(Default)]
pub struct History {
    pub items: Vec<Item>,
    next_id: u64,
}

impl History {
    pub fn insert(&mut self, png: Vec<u8>, thumb: super::image::Image, captured_at: Stamp) -> u64 {
        self.next_id += 1;
        self.items.insert(
            0,
            Item {
                id: self.next_id,
                revision: 0,
                captured_at,
                png: std::sync::Arc::new(png),
                thumb,
                ocr: OcrState::Idle,
            },
        );
        self.items.truncate(CAPACITY);
        self.next_id
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Replaces an edited image in place. False when the item is gone.
    pub fn replace(&mut self, id: u64, png: Vec<u8>, thumb: super::image::Image) -> bool {
        let Some(i) = self.items.iter_mut().find(|i| i.id == id) else {
            return false;
        };
        i.png = std::sync::Arc::new(png);
        i.thumb = thumb;
        i.revision += 1;
        i.ocr = OcrState::Idle;
        true
    }

    /// Stores an OCR result unless the image changed or left the history.
    pub fn set_ocr(&mut self, id: u64, revision: u32, state: OcrState) -> bool {
        match self.items.iter_mut().find(|i| i.id == id && i.revision == revision) {
            Some(i) => {
                i.ocr = state;
                true
            }
            None => false,
        }
    }

    pub fn clear(&mut self) {
        self.items = Vec::new();
    }
}

#[cfg(test)]
mod tests {
    use super::super::image::Image;
    use super::*;

    const T: Stamp = Stamp { year: 2026, month: 8, day: 23, hour: 16, minute: 5, second: 30 };

    #[test]
    fn keeps_three_newest_first() {
        let mut h = History::default();
        let ids: Vec<_> = (0..4).map(|i| h.insert(vec![i], Image::new(1, 1), T)).collect();
        let kept: Vec<_> = h.items.iter().map(|i| i.id).collect();
        assert_eq!(kept, [ids[3], ids[2], ids[1]]);
        h.clear();
        assert!(h.items.is_empty());
    }

    #[test]
    fn stale_ocr_is_dropped() {
        let mut h = History::default();
        let id = h.insert(vec![1], Image::new(1, 1), T);
        assert!(h.replace(id, vec![2], Image::new(1, 1)));
        assert!(!h.set_ocr(id, 0, OcrState::Done("old".into())));
        assert!(h.set_ocr(id, 1, OcrState::Done("new".into())));
        assert!(!h.replace(99, vec![], Image::new(1, 1)));
    }

    #[test]
    fn names() {
        assert_eq!(T.file_name(1, "png"), "SnapClip 2026-08-23 16.05.30.png");
        assert_eq!(T.file_name(2, "mp4"), "SnapClip 2026-08-23 16.05.30 2.mp4");
    }
}
