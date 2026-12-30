//! Screenshots taken so far, newest first. The pictures are files in a folder
//! the user can choose and survive a restart. Other files in it are left alone,
//! and it may be out of reach, such as on an unplugged drive. Memory holds the newest few, and the
//! thumbnails that were looked at last.

use super::image::Image;
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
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

    /// The lowest one that keeps this many.
    pub fn at_least(count: usize) -> Limit {
        Self::ALL.into_iter().find(|l| l.count() >= count).unwrap_or(Limit(0))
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
    folder: Option<HistoryFolder>,
    lost: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryFolder {
    pub path: PathBuf,
    /// Chosen by the user. It is never created again once it is gone, because
    /// another drive may have taken its place.
    pub chosen: bool,
}

/// `1798601907000-20261230033827.png`: when it was added, and its stamp.
fn parse_name(path: &Path) -> Option<(u64, Stamp)> {
    let (added, stamp) = path.file_name()?.to_str()?.strip_suffix(".png")?.split_once('-')?;
    Some((added.parse().ok()?, Stamp::unpack(stamp)?))
}

impl History {
    /// Lists what is in the folder. Without one everything stays in memory.
    pub fn open(folder: Option<HistoryFolder>, limit: Limit) -> History {
        let mut h = History { items: Vec::new(), limit, folder, lost: false };
        h.sync();
        h
    }

    pub fn folder(&self) -> Option<&HistoryFolder> {
        self.folder.as_ref()
    }

    /// The folder can't be read now. Its pictures stay listed.
    pub fn is_lost(&self) -> bool {
        self.lost
    }

    /// Catches up with the folder: forgets pictures that someone else deleted,
    /// finds those of a drive that is back, and saves what had to wait for it.
    pub fn sync(&mut self) {
        let Some(folder) = &self.folder else { return };
        let found = match list(&folder.path) {
            Ok(found) => found,
            Err(e) if e.kind() == ErrorKind::NotFound && !folder.chosen => Vec::new(),
            Err(_) => {
                self.lost = true;
                return;
            }
        };
        self.lost = false;
        let there: HashSet<_> = found.iter().filter_map(|i| i.picture.file.as_ref()).collect();
        self.items.retain(|i| i.picture.file.as_ref().is_none_or(|f| there.contains(f)));
        self.merge(found);
        self.save_waiting();
        self.slim();
    }

    /// Adds the ones that are not listed yet.
    fn merge(&mut self, found: Vec<Item>) -> usize {
        let known: HashSet<_> = self.items.iter().map(|i| i.id).collect();
        let before = self.items.len();
        self.items.extend(found.into_iter().filter(|i| !known.contains(&i.id)));
        self.items.sort_by_key(|i| std::cmp::Reverse(i.id));
        self.items.dedup_by_key(|i| i.id);
        self.items.len() - before
    }

    /// Writes the pictures that are only in memory, until one fails.
    fn save_waiting(&mut self) {
        let Some(folder) = self.folder.as_ref().filter(|_| !self.lost) else { return };
        if !folder.chosen {
            let _ = fs::create_dir_all(&folder.path);
        }
        for i in self.items.iter_mut().filter(|i| !i.is_saved()) {
            let Some(png) = &i.picture.png else { continue };
            let path = folder.path.join(name(i.id, i.captured_at));
            if write_whole(&path, png).is_err() {
                break;
            }
            i.picture.file = Some(path);
        }
    }

    fn slim(&mut self) {
        for i in self.items.iter_mut().skip(IN_MEMORY).filter(|i| i.is_saved()) {
            i.picture.png = None;
        }
    }

    /// Space taken on the disk.
    pub fn bytes(&self) -> u64 {
        self.items.iter().filter(|i| i.is_saved()).map(|i| i.bytes).sum()
    }

    pub fn insert(&mut self, png: Vec<u8>, thumb: Image, captured_at: Stamp) -> u64 {
        self.sync();
        // On top even if the clock was set back.
        let id = now().max(self.items.first().map_or(0, |i| i.id) + 1);
        let bytes = png.len() as u64;
        let picture = Picture { file: None, png: Some(Arc::new(png)) };
        self.items.insert(0, Item { id, revision: 0, captured_at, picture, bytes, thumb: Some(thumb), ocr: OcrState::Idle });
        self.save_waiting();

        // Files out of reach could not be deleted.
        if !self.lost {
            for old in self.items.drain(self.limit.count().min(self.items.len())..) {
                if let Some(path) = old.picture.file {
                    let _ = fs::remove_file(path);
                }
            }
        }
        self.slim();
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

    /// Takes over the same picture in fewer bytes, unless it was edited or
    /// deleted in the meantime.
    pub fn compact(&mut self, id: u64, revision: u32, png: Vec<u8>) {
        let Some(i) = self.items.iter_mut().find(|i| i.id == id && i.revision == revision) else { return };
        // Without its file it was deleted by someone else, or the drive is gone.
        let Some(path) = i.picture.file.as_ref().filter(|f| f.is_file()) else { return };
        let bytes = png.len() as u64;
        if bytes < i.bytes && write_whole(path, &png).is_ok() {
            i.bytes = bytes;
            i.picture.png = i.picture.png.is_some().then(|| Arc::new(png));
        }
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

// MARK: moving to another folder

/// Pictures copied to another folder, which the history does not use yet.
#[derive(Debug)]
pub struct Copies {
    folder: HistoryFolder,
    /// The folder was created for them.
    made: bool,
    /// Id and revision of the original.
    done: Vec<(u64, u32, Placed)>,
}

#[derive(Debug)]
struct Placed {
    path: PathBuf,
    /// False if the same picture was there before.
    new: bool,
}

#[derive(Debug, PartialEq)]
pub enum MoveError {
    /// Both names lead to the same folder.
    Same,
    Failed(String),
}

impl From<std::io::Error> for MoveError {
    fn from(e: std::io::Error) -> Self {
        MoveError::Failed(e.to_string())
    }
}

#[derive(Debug, PartialEq)]
pub struct Moved {
    /// Pictures of an earlier history in the new folder.
    pub found: usize,
    /// Files in the old folder that could not be deleted.
    pub left: usize,
}

/// Where to put the pictures when the user picks this folder: into it if it is
/// empty or has some already, else into a folder of their own inside.
pub fn place_in(picked: &Path) -> PathBuf {
    let mut names = fs::read_dir(picked).into_iter().flatten().flatten().map(|f| f.path());
    let mut empty = picked.parent().is_some();
    let ours = names.any(|f| {
        empty &= f.file_name().is_some_and(|n| n.eq_ignore_ascii_case("desktop.ini"));
        parse_name(&f).is_some()
    });
    if ours || empty {
        picked.to_path_buf()
    } else {
        picked.join("SnapClip")
    }
}

/// The service that uploads what is in this folder, going by its path.
pub fn cloud_service(path: &Path) -> Option<&'static str> {
    const KNOWN: [(&str, &str); 12] = [
        ("onedrive", "OneDrive"),
        ("dropbox", "Dropbox"),
        ("google drive", "Google Drive"),
        ("googledrive", "Google Drive"),
        ("my drive", "Google Drive"),
        ("我的云端硬盘", "Google Drive"),
        ("icloud", "iCloud"),
        ("nutstore", "坚果云"),
        ("坚果云", "坚果云"),
        ("baidusync", "百度网盘"),
        ("百度网盘", "百度网盘"),
        ("wps云盘", "WPS 云盘"),
    ];
    path.iter().find_map(|part| {
        let part = part.to_string_lossy().to_lowercase();
        KNOWN.iter().find(|(start, _)| part.starts_with(start)).map(|k| k.1)
    })
}

impl Copies {
    /// Copies the pictures and compares every copy with its original. If one
    /// fails, none stay. This takes a while; the history can go on meanwhile.
    pub fn make(from: Option<&Path>, to: HistoryFolder, files: Vec<(u64, u32, PathBuf)>) -> Result<Copies, MoveError> {
        let made = !to.path.exists();
        fs::create_dir_all(&to.path)?;
        let mut copies = Copies { folder: to, made, done: Vec::new() };
        match copies.fill(from, files) {
            Ok(()) => Ok(copies),
            Err(e) => {
                copies.undo();
                Err(e)
            }
        }
    }

    fn fill(&mut self, from: Option<&Path>, files: Vec<(u64, u32, PathBuf)>) -> Result<(), MoveError> {
        // Shows that the folder can be written to, and that it is another one
        // even if a drive or a share has two names.
        let probe = format!("snapclip-{}-{}.tmp", std::process::id(), now());
        let path = self.folder.path.join(&probe);
        fs::write(&path, b"SnapClip")?;
        let same = from.is_some_and(|f| f.join(&probe).exists());
        fs::remove_file(&path)?;
        if same {
            return Err(MoveError::Same);
        }
        for (id, revision, path) in files {
            let png = match fs::read(&path) {
                Ok(png) => png,
                // Deleted in the meantime.
                Err(e) if e.kind() == ErrorKind::NotFound && from.is_some_and(|f| f.is_dir()) => continue,
                Err(e) => return Err(e.into()),
            };
            let Some((_, stamp)) = parse_name(&path) else { continue };
            let placed = place(&self.folder.path, id, stamp, &png)?;
            self.done.push((id, revision, placed));
        }
        Ok(())
    }

    /// Leaves the folder as it was.
    pub fn undo(self) {
        for (_, _, copy) in self.done.iter().filter(|c| c.2.new) {
            let _ = fs::remove_file(&copy.path);
        }
        if self.made {
            // Fails if something else is in it.
            let _ = fs::remove_dir(&self.folder.path);
        }
    }
}

/// Writes a picture, makes sure that it has arrived, and never replaces another.
fn place(folder: &Path, mut id: u64, stamp: Stamp, png: &[u8]) -> std::io::Result<Placed> {
    let path = loop {
        let path = folder.join(name(id, stamp));
        match fs::read(&path) {
            Ok(there) if there == png => return Ok(Placed { path, new: false }),
            Err(e) if e.kind() == ErrorKind::NotFound => break path,
            _ => id += 1,
        }
    };
    write_whole(&path, png)?;
    let arrived = fs::OpenOptions::new().write(true).open(&path).and_then(|f| f.sync_all()).and_then(|_| fs::read(&path));
    match arrived {
        Ok(copy) if copy == png => Ok(Placed { path, new: true }),
        other => {
            let _ = fs::remove_file(&path);
            Err(other.err().unwrap_or_else(|| ErrorKind::InvalidData.into()))
        }
    }
}

impl History {
    /// What has to be copied before moving.
    pub fn saved_files(&self) -> Vec<(u64, u32, PathBuf)> {
        self.items.iter().filter_map(|i| Some((i.id, i.revision, i.picture.file.clone()?))).collect()
    }

    /// Gives up on what is out of reach, to move without it. The files stay as they are;
    /// only pictures that are still in memory can come along.
    pub fn leave_lost(&mut self) {
        self.items.retain_mut(|i| {
            i.picture.file = None;
            i.picture.png.is_some()
        });
    }

    /// Goes on in the folder with the copies, together with what is there.
    /// The old files are deleted once `remember` has stored the new place. If
    /// anything fails before that, the history stays where it is.
    pub fn move_to(&mut self, mut copies: Copies, remember: impl FnOnce(&HistoryFolder) -> bool) -> Result<Moved, MoveError> {
        self.sync();
        let to = copies.folder.path.clone();
        // Deleted or edited while they were being copied.
        copies.done.retain(|(id, revision, copy)| {
            let current = self.items.iter().any(|i| i.id == *id && i.revision == *revision);
            if !current && copy.new {
                let _ = fs::remove_file(&copy.path);
            }
            current
        });
        let mut paths = Vec::new();
        for i in &self.items {
            let copy = copies.done.iter().find(|c| c.0 == i.id && c.1 == i.revision).map(|c| c.2.path.clone());
            // Taken or edited while the others were being copied.
            let path = copy.map_or_else(
                || {
                    let png = i.picture.read().map_err(MoveError::Failed)?;
                    let placed = place(&to, i.id, i.captured_at, &png)?;
                    let path = placed.path.clone();
                    copies.done.push((i.id, i.revision, placed));
                    Ok(path)
                },
                Ok,
            );
            match path {
                Ok(p) => paths.push(p),
                Err(e) => {
                    copies.undo();
                    return Err(e);
                }
            }
        }
        if !remember(&copies.folder) {
            copies.undo();
            return Err(MoveError::Failed(String::new()));
        }

        let mut left = 0;
        for (i, path) in self.items.iter_mut().zip(&paths) {
            if let Some(old) = i.picture.file.replace(path.clone()) {
                left += fs::remove_file(old).is_err() as usize;
            }
            i.id = parse_name(path).map_or(i.id, |n| n.0);
        }
        self.folder = Some(copies.folder);
        self.lost = false;
        let found = list(&to).map_or(0, |found| self.merge(found));
        self.slim();
        Ok(Moved { found, left })
    }
}

// MARK: files

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64)
}

fn name(id: u64, stamp: Stamp) -> String {
    format!("{id}-{}.png", stamp.pack())
}

/// The pictures in a folder. Unknown files are left alone.
fn list(folder: &Path) -> std::io::Result<Vec<Item>> {
    let files = fs::read_dir(folder)?.flatten();
    let items = files.filter_map(|f| {
        let path = f.path();
        if path.extension().is_some_and(|e| e == "tmp") && parse_name(&path.with_extension("png")).is_some() {
            // Left by a crash while writing.
            let _ = fs::remove_file(&path);
        }
        let (id, captured_at) = parse_name(&path)?;
        let bytes = f.metadata().ok()?.len();
        let picture = Picture { file: Some(path), png: None };
        Some(Item { id, revision: 0, captured_at, picture, bytes, thumb: None, ocr: OcrState::Idle })
    });
    Ok(items.collect())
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

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Temp {
            let f = std::env::temp_dir().join(format!("snapclip-history-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&f);
            Temp(f)
        }

        fn open(&self) -> History {
            History::open(Some(HistoryFolder { path: self.0.clone(), chosen: false }), Limit(20))
        }

        fn chosen(&self) -> HistoryFolder {
            HistoryFolder { path: self.0.clone(), chosen: true }
        }

        fn files(&self) -> usize {
            fs::read_dir(&self.0).map_or(0, |d| d.count())
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn keeps_as_many_as_wanted() {
        let f = Temp::new("limit");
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
        let f = Temp::new("memory");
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
        let f = Temp::new("restart");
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
        h.sync();
        assert_eq!(stored(&h), [5, 44, 2, 11]);
        h.clear();
        assert_eq!((h.items.len(), h.bytes(), f.files()), (0, 0, 1));
    }

    #[test]
    fn makes_pictures_smaller() {
        let f = Temp::new("compact");
        let mut h = f.open();
        let img = Image::from_vec(64, 64, (0..64 * 64).flat_map(|n| [(n % 7) as u8, (n / 64) as u8, 9, 255]).collect());
        for _ in 0..5 {
            h.insert(img.to_png().unwrap(), Image::new(1, 1), T);
        }
        let (small, before) = (img.to_small_png().unwrap(), h.bytes());
        // One in memory, one only on the disk.
        for n in [0, 4] {
            h.compact(h.items[n].id, 0, small.clone());
            assert_eq!(h.items[n].picture.png.is_some(), n == 0);
            assert_eq!(h.items[n].picture.read().unwrap()[..], small[..]);
        }
        assert_eq!(h.bytes(), before - 2 * (before / 5 - small.len() as u64));
        assert_eq!(h.bytes(), f.open().bytes());
        assert!(h.items.iter().all(|i| i.picture.load().unwrap() == img));

        // Edited, larger, or deleted by someone else.
        let id = h.items[1].id;
        h.replace(id, png(5), Image::new(1, 1));
        h.compact(id, 0, small.clone());
        h.compact(id, 1, small.clone());
        assert_eq!(h.items[1].picture.load().unwrap().bgra[0], 5);
        fs::remove_file(h.items[2].picture.file.as_ref().unwrap()).unwrap();
        h.compact(h.items[2].id, 0, small);
        assert_eq!(f.files(), 4);
    }

    #[test]
    fn stays_in_memory_when_the_disk_fails() {
        let f = Temp::new("blocked");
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
        assert!(!h.has_unsaved() && h.items.len() == UNSAVED + 1);
        assert_eq!(f.files(), UNSAVED + 1);
    }

    /// As the application does it.
    fn move_there(h: &mut History, to: &Temp) -> Result<Moved, MoveError> {
        let from = h.folder().map(|f| f.path.clone());
        let copies = Copies::make(from.as_deref(), to.chosen(), h.saved_files())?;
        h.move_to(copies, |_| true)
    }

    #[test]
    fn moves_to_another_folder() {
        let (a, b) = (Temp::new("from"), Temp::new("to"));
        let mut h = a.open();
        for i in 1..=5 {
            add(&mut h, i);
        }
        fs::write(a.0.join("mine.txt"), "x").unwrap();
        assert_eq!(move_there(&mut h, &b), Ok(Moved { found: 0, left: 0 }));
        assert_eq!((stored(&h), a.files(), b.files()), (vec![5, 4, 3, 2, 1], 1, 5));
        add(&mut h, 6);
        let h = History::open(Some(b.chosen()), Limit(20));
        assert_eq!((stored(&h), a.files()), (vec![6, 5, 4, 3, 2, 1], 1));
    }

    #[test]
    fn goes_on_while_being_copied() {
        let (a, b) = (Temp::new("busy-from"), Temp::new("busy-to"));
        let mut h = a.open();
        for i in 1..=5 {
            add(&mut h, i);
        }
        let copies = Copies::make(Some(&a.0), b.chosen(), h.saved_files()).unwrap();
        assert_eq!((a.files(), b.files()), (5, 5));
        add(&mut h, 6);
        assert!(h.replace(h.items[3].id, png(33), Image::new(1, 1)));
        fs::remove_file(h.items[5].picture.file.as_ref().unwrap()).unwrap();
        h.move_to(copies, |_| true).unwrap();
        assert_eq!((stored(&h), a.files(), b.files()), (vec![6, 5, 4, 33, 2], 0, 5));
        assert_eq!(stored(&History::open(Some(b.chosen()), Limit(20))), [6, 5, 4, 33, 2]);
    }

    #[test]
    fn a_failed_move_changes_nothing() {
        let (a, b) = (Temp::new("fail-from"), Temp::new("fail-to"));
        let mut h = a.open();
        for i in 1..=5 {
            add(&mut h, i);
        }
        // The new place can't be stored.
        let copies = Copies::make(Some(&a.0), b.chosen(), h.saved_files()).unwrap();
        assert!(h.move_to(copies, |_| false).is_err());
        assert!(!b.0.exists());
        // An original can't be read.
        let mut files = h.saved_files();
        fs::create_dir(a.0.join("1-20260823160530.png")).unwrap();
        files.push((1, 0, a.0.join("1-20260823160530.png")));
        assert!(Copies::make(Some(&a.0), b.chosen(), files).is_err());
        assert!(!b.0.exists());
        fs::remove_dir(a.0.join("1-20260823160530.png")).unwrap();
        // No folder can be made there.
        fs::write(&b.0, "a file").unwrap();
        assert!(move_there(&mut h, &b).is_err());
        assert_eq!((stored(&h), a.files()), (vec![5, 4, 3, 2, 1], 5));
        // The same folder under another name.
        let again = HistoryFolder { path: a.0.join("..").join(a.0.file_name().unwrap()), chosen: true };
        assert_eq!(Copies::make(Some(&a.0), again, h.saved_files()).unwrap_err(), MoveError::Same);
        assert_eq!(a.files(), 5);
    }

    #[test]
    fn joins_an_earlier_history() {
        let (a, b) = (Temp::new("join-from"), Temp::new("join-to"));
        let mut h = a.open();
        add(&mut h, 1);
        add(&mut h, 2);
        fs::create_dir(&b.0).unwrap();
        // The same picture, another one of the same moment, and an old one.
        let file = |n: usize| h.items[n].picture.file.clone().unwrap();
        fs::copy(file(1), b.0.join(file(1).file_name().unwrap())).unwrap();
        fs::write(b.0.join(file(0).file_name().unwrap()), png(9)).unwrap();
        fs::write(b.0.join("7-20260823160530.png"), png(7)).unwrap();
        fs::write(b.0.join("mine.png"), "x").unwrap();
        assert_eq!(move_there(&mut h, &b), Ok(Moved { found: 2, left: 0 }));
        assert_eq!((stored(&h), a.files(), b.files()), (vec![2, 9, 1, 7], 0, 5));
        h.clear();
        assert_eq!(b.files(), 1);
    }

    #[test]
    fn waits_for_a_drive() {
        let (a, away) = (Temp::new("drive"), Temp::new("drive-away"));
        fs::create_dir(&a.0).unwrap();
        let mut h = History::open(Some(a.chosen()), Limit(20));
        for i in 0..20 {
            add(&mut h, i);
        }
        fs::rename(&a.0, &away.0).unwrap();
        h.sync();
        assert!(h.is_lost() && h.items.len() == 20);
        add(&mut h, 50);
        add(&mut h, 51);
        // Neither recreated nor trimmed.
        assert!(!a.0.exists() && h.has_unsaved() && h.items.len() == 22);

        // Started without it, and later than the last one.
        std::thread::sleep(std::time::Duration::from_millis(60));
        let mut late = History::open(Some(a.chosen()), Limit(0));
        assert!(late.is_lost() && late.items.is_empty());
        add(&mut late, 60);

        fs::rename(&away.0, &a.0).unwrap();
        h.sync();
        assert!(!h.is_lost() && !h.has_unsaved());
        assert_eq!((stored(&h)[..3].to_vec(), a.files()), (vec![51, 50, 19], 22));
        late.sync();
        assert_eq!((late.items.len(), a.files()), (23, 23));
    }

    #[test]
    fn leaves_a_lost_folder() {
        let (a, away, b) = (Temp::new("lost"), Temp::new("lost-away"), Temp::new("lost-new"));
        fs::create_dir(&a.0).unwrap();
        let mut h = History::open(Some(a.chosen()), Limit(20));
        for i in 0..5 {
            add(&mut h, i);
        }
        fs::rename(&a.0, &away.0).unwrap();
        add(&mut h, 9);
        // Not by accident.
        assert!(move_there(&mut h, &b).is_err());
        assert!(h.items.len() == 6 && !b.0.exists());
        h.leave_lost();
        move_there(&mut h, &b).unwrap();
        assert_eq!((stored(&h)[0], h.has_unsaved(), away.files()), (9, false, 5));
        assert_eq!(b.files(), h.items.len());
    }

    #[test]
    fn picks_a_place() {
        let f = Temp::new("pick");
        fs::create_dir(&f.0).unwrap();
        fs::write(f.0.join("desktop.ini"), "").unwrap();
        assert_eq!(place_in(&f.0), f.0);
        fs::write(f.0.join("mine.png"), "").unwrap();
        assert_eq!(place_in(&f.0), f.0.join("SnapClip"));
        fs::write(f.0.join("7-20260823160530.png"), "").unwrap();
        assert_eq!(place_in(&f.0), f.0);
        assert_eq!(place_in(Path::new("/")), Path::new("/SnapClip"));

        let cloud = |p: &str| cloud_service(Path::new(p));
        assert_eq!(cloud("/Users/a/OneDrive - Work/Pictures"), Some("OneDrive"));
        assert_eq!(cloud("/a/Dropbox/x"), Some("Dropbox"));
        assert_eq!(cloud("/a/坚果云/x"), Some("坚果云"));
        assert_eq!(cloud("/a/Pictures/SnapClip"), None);
    }

    #[test]
    fn sizes_and_limits() {
        for (n, s) in [(0, "0 MB"), (1, "1 KB"), (850_000, "850 KB"), (12_340_000, "12.3 MB"), (640_000_000, "640 MB"), (1_250_000_000, "1.2 GB")] {
            assert_eq!(size_text(n), s);
        }
        assert_eq!(Limit::from_number(0), Some(Limit(0)));
        assert_eq!(Limit::from_number(3), None);
        assert_eq!([0, 20, 21, 201].map(Limit::at_least), [Limit(20), Limit(20), Limit(50), Limit(0)]);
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
