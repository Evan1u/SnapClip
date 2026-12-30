//! Screenshots taken so far, newest first. The pictures are files in a folder
//! of their own and survive a restart. Memory holds the newest few, and the
//! thumbnails that were looked at last.

use super::image::Image;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// The panel lists this many; all of them are in the library window.
pub const IN_PANEL: usize = 5;
/// The newest pictures also stay in memory, ready to be pasted or edited.
const IN_MEMORY: usize = 3;
const THUMBS: usize = 60;
/// How many pictures may pile up in memory while the disk refuses them.
const UNSAVED: usize = 20;

/// How many screenshots to keep. Zero stands for all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit(pub u32);

impl Limit {
    pub const ALL: [Limit; 5] = [Limit(20), Limit(50), Limit(100), Limit(200), Limit(0)];

    pub fn from_number(n: u32) -> Option<Limit> {
        Self::ALL.into_iter().find(|l| l.0 == n)
    }

    fn count(self) -> usize {
        if self.0 == 0 {
            usize::MAX
        } else {
            self.0 as usize
        }
    }
}

impl Default for Limit {
    fn default() -> Self {
        Limit(20)
    }
}

/// "850 KB", "12.3 MB", "1.2 GB".
pub fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    match mb {
        _ if bytes == 0 => "0 MB".into(),
        _ if mb < 1.0 => format!("{} KB", bytes.div_ceil(1000)),
        _ if mb < 100.0 => format!("{mb:.1} MB"),
        _ if mb < 1000.0 => format!("{mb:.0} MB"),
        _ => format!("{:.1} GB", mb / 1000.0),
    }
}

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

    /// The time, or the date and time of another day.
    pub fn label(&self, now: Stamp) -> String {
        let day = |s: &Stamp| (s.year, s.month, s.day);
        if day(self) == day(&now) {
            self.time()
        } else if self.year == now.year {
            format!("{:02}-{:02} {:02}:{:02}", self.month, self.day, self.hour, self.minute)
        } else {
            format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
        }
    }

    fn pack(&self) -> String {
        let s = self;
        format!("{:04}{:02}{:02}{:02}{:02}{:02}", s.year, s.month, s.day, s.hour, s.minute, s.second)
    }

    fn unpack(s: &str) -> Option<Stamp> {
        if s.len() != 14 || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = |i: usize, len: usize| s[i..i + len].parse().ok();
        Some(Stamp { year: n(0, 4)?, month: n(4, 2)?, day: n(6, 2)?, hour: n(8, 2)?, minute: n(10, 2)?, second: n(12, 2)? })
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

/// Where to get the PNG data of an item.
#[derive(Clone, Debug)]
pub struct Picture {
    /// Nothing if it could not be written.
    file: Option<PathBuf>,
    png: Option<Arc<Vec<u8>>>,
}

impl Picture {
    pub fn read(&self) -> Result<Arc<Vec<u8>>, String> {
        match (&self.png, &self.file) {
            (Some(png), _) => Ok(png.clone()),
            (None, Some(path)) => fs::read(path).map(Arc::new).map_err(|e| e.to_string()),
            (None, None) => Err(String::new()),
        }
    }

    pub fn load(&self) -> Result<Image, String> {
        self.read().and_then(|png| Image::from_png(&png))
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    /// When it was added, in milliseconds. Never the same twice.
    pub id: u64,
    pub revision: u32,
    pub captured_at: Stamp,
    pub picture: Picture,
    /// Size of the PNG data.
    bytes: u64,
    pub thumb: Option<Image>,
    pub ocr: OcrState,
}

impl Item {
    pub fn is_saved(&self) -> bool {
        self.picture.file.is_some()
    }
}

pub struct History {
    pub items: Vec<Item>,
    /// A lower limit takes effect with the next screenshot, so trying out
    /// numbers in the settings deletes nothing.
    pub limit: Limit,
    folder: Option<PathBuf>,
}

/// `1798601907000-20261230033827.png`: when it was added, and its stamp.
fn parse_name(path: &Path) -> Option<(u64, Stamp)> {
    let (added, stamp) = path.file_name()?.to_str()?.strip_suffix(".png")?.split_once('-')?;
    Some((added.parse().ok()?, Stamp::unpack(stamp)?))
}

impl History {
    /// Lists what is in the folder, leaving unknown files alone. Without a
    /// folder everything stays in memory.
    pub fn open(folder: Option<PathBuf>, limit: Limit) -> History {
        let files = folder.iter().filter_map(|f| fs::read_dir(f).ok()).flatten().flatten();
        let mut items: Vec<_> = files
            .filter_map(|f| {
                let path = f.path();
                if path.extension().is_some_and(|e| e == "tmp") && parse_name(&path.with_extension("png")).is_some() {
                    // Left by a crash while writing.
                    let _ = fs::remove_file(&path);
                }
                let (id, captured_at) = parse_name(&path)?;
                let bytes = f.metadata().ok()?.len();
                let picture = Picture { file: Some(path), png: None };
                Some(Item { id, revision: 0, captured_at, picture, bytes, thumb: None, ocr: OcrState::Idle })
            })
            .collect();
        items.sort_by_key(|i| std::cmp::Reverse(i.id));
        items.dedup_by_key(|i| i.id);
        History { items, limit, folder }
    }

    /// Space taken on the disk.
    pub fn bytes(&self) -> u64 {
        self.items.iter().filter(|i| i.is_saved()).map(|i| i.bytes).sum()
    }

    pub fn insert(&mut self, png: Vec<u8>, thumb: Image, captured_at: Stamp) -> u64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64);
        // On top even if the clock was set back.
        let id = now.max(self.items.first().map_or(0, |i| i.id) + 1);
        let file = self.folder.as_ref().and_then(|folder| {
            let path = folder.join(format!("{id}-{}.png", captured_at.pack()));
            fs::create_dir_all(folder).and_then(|_| write_whole(&path, &png)).ok().map(|_| path)
        });
        let bytes = png.len() as u64;
        let picture = Picture { file, png: Some(Arc::new(png)) };
        self.items.insert(0, Item { id, revision: 0, captured_at, picture, bytes, thumb: Some(thumb), ocr: OcrState::Idle });

        for old in self.items.drain(self.limit.count().min(self.items.len())..) {
            if let Some(path) = old.picture.file {
                let _ = fs::remove_file(path);
            }
        }
        for i in self.items.iter_mut().skip(IN_MEMORY).filter(|i| i.is_saved()) {
            i.picture.png = None;
        }
        let mut unsaved = 0;
        self.items.retain(|i| {
            unsaved += !i.is_saved() as usize;
            i.is_saved() || unsaved <= UNSAVED
        });
        self.trim_thumbs(0);
        id
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Replaces an edited image in place. False when the item is gone.
    pub fn replace(&mut self, id: u64, png: Vec<u8>, thumb: Image) -> bool {
        let Some(n) = self.items.iter().position(|i| i.id == id) else {
            return false;
        };
        let i = &mut self.items[n];
        if let Some(path) = i.picture.file.take() {
            if write_whole(&path, &png).is_ok() {
                i.picture.file = Some(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
        i.bytes = png.len() as u64;
        i.picture.png = (n < IN_MEMORY || !i.is_saved()).then(|| Arc::new(png));
        i.thumb = Some(thumb);
        i.revision += 1;
        i.ocr = OcrState::Idle;
        true
    }

    pub fn set_thumb(&mut self, id: u64, revision: u32, thumb: Image) {
        if let Some(n) = self.items.iter().position(|i| i.id == id && i.revision == revision) {
            self.items[n].thumb = Some(thumb);
            self.trim_thumbs(n);
        }
    }

    /// Forgets the thumbnails farthest from `near`, but not those in the panel.
    fn trim_thumbs(&mut self, near: usize) {
        let mut have: Vec<_> = (IN_PANEL..self.items.len()).filter(|n| self.items[*n].thumb.is_some()).collect();
        have.sort_by_key(|n| n.abs_diff(near));
        for n in have.into_iter().skip(THUMBS) {
            self.items[n].thumb = None;
        }
    }

    /// Something would be lost by restarting.
    pub fn has_unsaved(&self) -> bool {
        self.items.iter().any(|i| !i.is_saved())
    }

    /// Drops items whose files were deleted by someone else.
    pub fn forget_missing(&mut self) {
        let Some(folder) = &self.folder else { return };
        let there: HashSet<_> = fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).collect();
        self.items.retain(|i| i.picture.file.as_ref().is_none_or(|f| there.contains(f)));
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
        for i in std::mem::take(&mut self.items) {
            if let Some(path) = i.picture.file {
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// Never leaves half a picture under the final name.
fn write_whole(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("tmp");
    let done = fs::write(&part, data).and_then(|_| fs::rename(&part, path));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Stamp = Stamp { year: 2026, month: 8, day: 23, hour: 16, minute: 5, second: 30 };

    fn png(n: u8) -> Vec<u8> {
        Image::from_vec(2, 1, vec![n, 0, 0, 255, 0, 0, 0, 255]).to_png().unwrap()
    }

    fn add(h: &mut History, n: u8) -> u64 {
        h.insert(png(n), Image::new(1, 1), T)
    }

    /// First channel of each stored picture.
    fn stored(h: &History) -> Vec<u8> {
        h.items.iter().map(|i| i.picture.load().unwrap().bgra[0]).collect()
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let f = std::env::temp_dir().join(format!("snapclip-history-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&f);
            Folder(f)
        }

        fn open(&self) -> History {
            History::open(Some(self.0.clone()), Limit(20))
        }

        fn files(&self) -> usize {
            fs::read_dir(&self.0).map_or(0, |d| d.count())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn keeps_as_many_as_wanted() {
        let f = Folder::new("limit");
        let mut h = f.open();
        for i in 0..25 {
            add(&mut h, i);
        }
        assert_eq!((h.items.len(), f.files()), (20, 20));
        assert_eq!(stored(&h)[..3], [24, 23, 22]);
        h.limit = Limit(0);
        for i in 25..55 {
            add(&mut h, i);
        }
        assert_eq!((h.items.len(), f.files()), (50, 50));
        // Lowering it deletes nothing before the next screenshot.
        h.limit = Limit(20);
        assert_eq!(f.files(), 50);
        add(&mut h, 99);
        assert_eq!((h.items.len(), f.files()), (20, 20));
        assert_eq!(stored(&h)[..2], [99, 54]);
    }

    #[test]
    fn memory_holds_only_the_newest() {
        let f = Folder::new("memory");
        let mut h = f.open();
        h.limit = Limit(0);
        for i in 0..100 {
            add(&mut h, i);
        }
        assert_eq!(h.items.iter().filter(|i| i.picture.png.is_some()).count(), IN_MEMORY);
        let with_thumb = |h: &History| h.items.iter().filter(|i| i.thumb.is_some()).count();
        assert_eq!(with_thumb(&h), IN_PANEL + THUMBS);
        // Looking at old ones replaces others, never those in the panel.
        h.set_thumb(h.items[99].id, 0, Image::new(1, 1));
        assert_eq!(with_thumb(&h), IN_PANEL + THUMBS);
        assert!(h.items[99].thumb.is_some() && h.items[..IN_PANEL].iter().all(|i| i.thumb.is_some()));
    }

    #[test]
    fn comes_back_after_a_restart() {
        let f = Folder::new("restart");
        let mut h = f.open();
        for i in 1..=5 {
            add(&mut h, i);
        }
        // One in memory, one only on the disk.
        assert!(h.replace(h.items[1].id, png(44), Image::new(1, 1)));
        assert!(h.replace(h.items[4].id, png(11), Image::new(1, 1)));
        assert!(!h.has_unsaved());
        let (ids, bytes) = (h.items.iter().map(|i| i.id).collect::<Vec<_>>(), h.bytes());
        assert_eq!(bytes, h.items.iter().map(|i| i.picture.read().unwrap().len() as u64).sum::<u64>());

        // Other files are none of our business.
        fs::write(f.0.join("notes.png"), "x").unwrap();
        let mut h = f.open();
        assert_eq!(stored(&h), [5, 44, 3, 2, 11]);
        assert_eq!((h.items.iter().map(|i| i.id).collect::<Vec<_>>(), h.bytes()), (ids, bytes));
        assert!(h.items.iter().all(|i| i.captured_at == T && i.thumb.is_none()));

        fs::remove_file(h.items[2].picture.file.as_ref().unwrap()).unwrap();
        h.forget_missing();
        assert_eq!(stored(&h), [5, 44, 2, 11]);
        h.clear();
        assert_eq!((h.items.len(), h.bytes(), f.files()), (0, 0, 1));
    }

    #[test]
    fn stays_in_memory_when_the_disk_fails() {
        let f = Folder::new("blocked");
        fs::write(&f.0, "a file, not a folder").unwrap();
        let mut h = f.open();
        h.limit = Limit(0);
        for i in 0..30 {
            add(&mut h, i);
        }
        assert!(h.has_unsaved());
        assert_eq!((h.items.len(), h.bytes()), (UNSAVED, 0));
        assert_eq!(stored(&h)[..2], [29, 28]);
        let _ = fs::remove_file(&f.0);
        add(&mut h, 77);
        assert!(h.items[0].is_saved() && h.items.len() == UNSAVED + 1);
    }

    #[test]
    fn sizes_and_limits() {
        for (n, s) in [(0, "0 MB"), (1, "1 KB"), (850_000, "850 KB"), (12_340_000, "12.3 MB"), (640_000_000, "640 MB"), (1_250_000_000, "1.2 GB")] {
            assert_eq!(size_text(n), s);
        }
        assert_eq!(Limit::from_number(0), Some(Limit(0)));
        assert_eq!(Limit::from_number(3), None);
    }

    #[test]
    fn stale_ocr_is_dropped() {
        let mut h = History::open(None, Limit(20));
        let id = add(&mut h, 1);
        assert!(h.replace(id, vec![2], Image::new(1, 1)));
        assert!(!h.set_ocr(id, 0, OcrState::Done("old".into())));
        assert!(h.set_ocr(id, 1, OcrState::Done("new".into())));
        assert!(!h.replace(99, vec![], Image::new(1, 1)));
    }

    #[test]
    fn file_names_carry_the_stamp() {
        assert_eq!(Stamp::unpack(&T.pack()), Some(T));
        for name in ["a.png", "1-2026.png", "1-20260823160530.tmp", "x-20260823160530.png"] {
            assert!(parse_name(Path::new(name)).is_none(), "{name}");
        }
    }

    #[test]
    fn labels() {
        assert_eq!(T.label(Stamp { hour: 1, ..T }), "16:05:30");
        assert_eq!(T.label(Stamp { day: 24, ..T }), "08-23 16:05");
        assert_eq!(T.label(Stamp { year: 2027, ..T }), "2026-08-23");
    }

    #[test]
    fn names() {
        assert_eq!(T.file_name(1, "png"), "SnapClip 2026-08-23 16.05.30.png");
        assert_eq!(T.file_name(2, "mp4"), "SnapClip 2026-08-23 16.05.30 2.mp4");
    }
}
