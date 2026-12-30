//! Win32 services: screen capture, clipboard, settings, files and sound.

use crate::core::features::Hidden;
use crate::core::game;
use crate::core::geom::*;
use crate::core::history::{HistoryFolder, Limit, Stamp};
use crate::core::hotkey::Hotkey;
use crate::core::image::Image;
use crate::core::lang::{self, tr, Lang};
use crate::core::record::Options;
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn now() -> Stamp {
    let t = unsafe { GetLocalTime() };
    Stamp { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
}

/// The clock that sound devices use too, in units of 100 ns.
pub fn ticks() -> i64 {
    let (mut t, mut f) = (0, 0);
    unsafe {
        let _ = QueryPerformanceCounter(&mut t);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    (t as i128 * 10_000_000 / f.max(1) as i128) as i64
}

// MARK: monitors and windows

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub rect: RECT,
    pub work: RECT,
    pub scale: f32,
    pub primary: bool,
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(h: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let out = unsafe { &mut *(out.0 as *mut Vec<HMONITOR>) };
        out.push(h);
        true.into()
    }
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut handles as *mut _ as isize));
    }
    handles.into_iter().filter_map(monitor_info).collect()
}

fn monitor_info(h: HMONITOR) -> Option<Monitor> {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dx, mut dy) = (96, 96);
    unsafe {
        if !GetMonitorInfoW(h, &mut mi).as_bool() {
            return None;
        }
        let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    }
    Some(Monitor {
        rect: mi.rcMonitor,
        work: mi.rcWork,
        scale: dx as f32 / 96.0,
        primary: mi.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

pub fn scale_at(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd).max(96) as f32 / 96.0 }
}

/// Shows an image with premultiplied alpha as the whole content of a layered
/// window. Fully transparent pixels let the mouse through.
pub fn show_layer(hwnd: HWND, img: &Image) {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bi = BITMAPINFO { bmiHeader: dib_header(img.w as i32, -(img.h as i32)), ..Default::default() };
        let mut bits = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            std::ptr::copy_nonoverlapping(img.bgra.as_ptr(), bits as *mut u8, img.bgra.len());
            let old = SelectObject(mem, bmp.into());
            let size = SIZE { cx: img.w as i32, cy: img.h as i32 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd, None, None, Some(&size), Some(mem), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA,
            );
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
    }
}

/// Turns the mouse wheel; negative notches scroll down.
pub fn wheel(notches: i32) {
    let mi = MOUSEINPUT { mouseData: (notches * WHEEL_DELTA as i32) as u32, dwFlags: MOUSEEVENTF_WHEEL, ..Default::default() };
    let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } };
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

/// A game fills the screen in front. Videos, browsers and slide shows do not
/// count: they need a full-screen window that is known to belong to a game, or
/// one that has the display to itself, as only games do.
pub fn game_in_front() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut rc = RECT::default();
        if hwnd.is_invalid() || GetWindowRect(hwnd, &mut rc).is_err() {
            return false;
        }
        let Some(m) = monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) else { return false };
        let m = m.rect;
        if rc.left > m.left || rc.top > m.top || rc.right < m.right || rc.bottom < m.bottom {
            return false;
        }
        if SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) {
            return true;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // Only programs guarded against cheating refuse even this much.
        process_path(pid).is_none_or(|path| game::is_game(&path, known_games()))
    }
}

fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(process);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

/// Executables that Windows (Game Bar, Game Mode) has recognized as games.
fn known_games() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut list = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("System\\GameConfigStore\\Children"), None, KEY_READ, &mut list).is_err() {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut n = name.len() as u32;
            if RegEnumKeyExW(list, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                break;
            }
            let mut path = [0u16; 1024];
            let mut bytes = size_of_val(&path) as u32;
            let (key, value) = (PCWSTR(name.as_ptr()), w!("MatchedExeFullPath"));
            if RegGetValueW(list, key, value, RRF_RT_REG_SZ, None, Some(path.as_mut_ptr() as *mut _), Some(&mut bytes)).is_ok() {
                let n = path.iter().position(|c| *c == 0).unwrap_or(path.len());
                out.push(String::from_utf16_lossy(&path[..n]));
            }
        }
        let _ = RegCloseKey(list);
    }
    out
}

pub fn monitor_at(pt: POINT) -> Option<Monitor> {
    monitor_info(unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) })
}

/// Visible top-level windows, front to back, using the frame DWM actually
/// draws (without the invisible resize borders).
pub fn windows_front_to_back() -> Vec<RECT> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let out = unsafe { &mut *(out.0 as *mut Vec<RECT>) };
        unsafe {
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                return true.into();
            }
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TRANSPARENT.0 != 0 {
                return true.into();
            }
            // Invisible helpers would hide the windows below them.
            let (mut alpha, mut how) = (255u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
            if ex & WS_EX_LAYERED.0 != 0
                && GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut how)).is_ok()
                && how.contains(LWA_ALPHA)
                && alpha == 0
            {
                return true.into();
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
            if cloaked != 0 {
                return true.into();
            }
            let mut rc = RECT::default();
            let bytes = size_of::<RECT>() as u32;
            if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut rc as *mut _ as *mut _, bytes).is_err()
                && GetWindowRect(h, &mut rc).is_err()
            {
                return true.into();
            }
            let mut class = [0u16; 32];
            let n = GetClassNameW(h, &mut class).max(0) as usize;
            // The desktop itself is not a window the user wants to pick.
            let class = String::from_utf16_lossy(&class[..n]);
            if rc.right - rc.left > 20 && rc.bottom - rc.top > 20 && class != "Progman" && class != "WorkerW" {
                out.push(rc);
            }
        }
        true.into()
    }
    let mut out: Vec<RECT> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Copies a screen rectangle, in physical pixels.
pub fn capture(rc: RECT) -> Option<Image> {
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bi = BITMAPINFO { bmiHeader: dib_header(w, -h), ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let result = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|bmp| {
            let old = SelectObject(mem, bmp.into());
            let ok = BitBlt(mem, 0, 0, w, h, Some(screen), rc.left, rc.top, SRCCOPY | CAPTUREBLT).is_ok();
            let _ = GdiFlush();
            let img = (ok && !bits.is_null()).then(|| {
                let n = w as usize * h as usize;
                let src = std::slice::from_raw_parts(bits as *const u8, n * 4);
                let mut v = src.to_vec();
                // GDI leaves alpha undefined.
                for c in v.chunks_exact_mut(4) {
                    c[3] = 255;
                }
                Image::from_vec(w as u32, h as u32, v)
            });
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            img
        });
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        result
    }
}

/// The icon with a dot in its lower right corner.
pub fn icon_with_dot(icon: HICON, size: i32, rgb: u32) -> Option<HICON> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bi = BITMAPINFO { bmiHeader: dib_header(size, -size), ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0);
        let result = color.ok().and_then(|color| {
            let old = SelectObject(dc, color.into());
            let drawn = DrawIconEx(dc, 0, 0, icon, size, size, 0, None, DI_NORMAL).is_ok();
            let _ = GdiFlush();
            SelectObject(dc, old);
            let px = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
            update_dot(px, size as usize, rgb);
            // The alpha channel decides, so the mask stays empty.
            let mask = CreateBitmap(size, size, 1, 1, Some(vec![0u8; ((size + 15) / 16 * 2 * size) as usize].as_ptr() as *const _));
            let info = ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() };
            let made = drawn.then(|| CreateIconIndirect(&info).ok()).flatten();
            let _ = DeleteObject(mask.into());
            let _ = DeleteObject(color.into());
            made
        });
        let _ = DeleteDC(dc);
        result
    }
}

/// A disc with a clear gap around it, on premultiplied or plain BGRA.
fn update_dot(px: &mut [u8], size: usize, rgb: u32) {
    let radius = size as f32 * 0.24;
    let gap = (size as f32 / 16.0).max(1.0);
    let c = size as f32 - radius - 0.5;
    let [_, r, g, b] = rgb.to_be_bytes();
    for (i, p) in px.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % size) as f32 + 0.5 - c, (i / size) as f32 + 0.5 - c);
        let far = (x * x + y * y).sqrt();
        if far < radius + 0.5 {
            p.copy_from_slice(&[b, g, r, 255]);
        } else if far < radius + gap {
            p.fill(0);
        }
    }
}

pub fn dib_header(w: i32, h: i32) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        biSizeImage: (w * h.abs() * 4) as u32,
        ..Default::default()
    }
}

// MARK: clipboard

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;

/// For work in this thread that nobody waits for.
pub fn yield_to_others() {
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST) };
}

/// Bottom-up 32-bit DIB, the variant every application understands.
pub fn to_dib(img: &Image) -> Vec<u8> {
    let head = dib_header(img.w as i32, img.h as i32);
    let mut out = Vec::with_capacity(size_of_val(&head) + img.bgra.len());
    out.extend_from_slice(unsafe {
        std::slice::from_raw_parts(&head as *const _ as *const u8, size_of_val(&head))
    });
    for row in img.bgra.chunks_exact(img.stride()).rev() {
        out.extend_from_slice(row);
    }
    out
}

fn with_clipboard<T>(owner: HWND, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let mut tries = 0;
    // Clipboard managers briefly hold the clipboard after each change.
    while let Err(e) = unsafe { OpenClipboard(Some(owner)) } {
        tries += 1;
        if tries == 20 {
            return Err(e);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let r = f();
    let _ = unsafe { CloseClipboard() };
    r
}

fn put(format: u32, data: &[u8]) -> Result<()> {
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
        let dst = GlobalLock(mem);
        if dst.is_null() {
            let _ = GlobalFree(Some(mem));
            return Err(Error::from_thread());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), dst as *mut u8, data.len());
        let _ = GlobalUnlock(mem);
        // On success the system owns the memory.
        if let Err(e) = SetClipboardData(format, Some(HANDLE(mem.0))) {
            let _ = GlobalFree(Some(mem));
            return Err(e);
        }
        Ok(())
    }
}

pub fn copy_image(owner: HWND, png: &[u8], dib: &[u8]) -> Result<()> {
    with_clipboard(owner, || unsafe {
        EmptyClipboard()?;
        put(CF_DIB, dib)?;
        put(RegisterClipboardFormatW(w!("PNG")), png)
    })
}

pub fn copy_text(owner: HWND, text: &str) -> Result<()> {
    let utf16 = wide(&text.replace('\n', "\r\n"));
    let bytes: Vec<u8> = utf16.iter().flat_map(|u| u.to_le_bytes()).collect();
    with_clipboard(owner, || unsafe {
        EmptyClipboard()?;
        put(CF_UNICODETEXT, &bytes)
    })
}

/// Spreadsheets and documents take the HTML, everything else the text.
pub fn copy_table(owner: HWND, html: &str, text: &str) -> Result<()> {
    let utf16 = wide(&text.replace('\n', "\r\n"));
    let bytes: Vec<u8> = utf16.iter().flat_map(|u| u.to_le_bytes()).collect();
    let mut html = crate::core::table_export::clipboard_html(html).into_bytes();
    html.push(0);
    with_clipboard(owner, || unsafe {
        EmptyClipboard()?;
        put(RegisterClipboardFormatW(w!("HTML Format")), &html)?;
        put(CF_UNICODETEXT, &bytes)
    })
}

/// Puts a file on the clipboard, to be pasted into chats and folders.
pub fn copy_file(owner: HWND, path: &Path) -> Result<()> {
    const CF_HDROP: u32 = 15;
    let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
    let mut data = unsafe { std::slice::from_raw_parts(&head as *const _ as *const u8, size_of_val(&head)) }.to_vec();
    // A list of names, ended by an empty one.
    data.extend(wide(&path.to_string_lossy()).into_iter().chain([0]).flat_map(u16::to_le_bytes));
    with_clipboard(owner, || {
        unsafe { EmptyClipboard()? };
        put(CF_HDROP, &data)
    })
}

pub fn paste_text(owner: HWND) -> Option<String> {
    with_clipboard(owner, || unsafe {
        let h = HGLOBAL(GetClipboardData(CF_UNICODETEXT)?.0);
        let ptr = GlobalLock(h) as *const u16;
        if ptr.is_null() {
            return Err(Error::from_thread());
        }
        let max = GlobalSize(h) / 2;
        let s = std::slice::from_raw_parts(ptr, max);
        let n = s.iter().position(|c| *c == 0).unwrap_or(max);
        let text = String::from_utf16_lossy(&s[..n]);
        let _ = GlobalUnlock(h);
        Ok(text)
    })
    .ok()
}

// MARK: files, links, sound

pub fn desktop_dir() -> Option<PathBuf> {
    unsafe {
        let s = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(String::from_utf16_lossy(s.as_wide()));
        CoTaskMemFree(Some(s.0 as *const _));
        Some(path)
    }
}

/// The folder the user chose for the history, else the default one.
pub fn history_folder() -> Option<HistoryFolder> {
    match read_text(HISTORY_FOLDER).filter(|t| !t.is_empty()) {
        Some(path) => Some(HistoryFolder { path: path.into(), chosen: true }),
        None => history_dir().map(|path| HistoryFolder { path, chosen: false }),
    }
}

/// False if it will not be found again.
pub fn save_history_folder(folder: &HistoryFolder) -> bool {
    let before = read_text(HISTORY_FOLDER).unwrap_or_default();
    write_text(HISTORY_FOLDER, if folder.chosen { folder.path.to_str().unwrap_or_default() } else { "" });
    let saved = history_folder().as_ref() == Some(folder);
    if !saved {
        write_text(HISTORY_FOLDER, &before);
    }
    saved
}

/// Lets the user pick a folder. Runs a message loop.
pub fn pick_folder(owner: HWND, title: &str, start: &Path) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None) {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(Some(owner)).ok()?;
        let s = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = PathBuf::from(String::from_utf16_lossy(s.as_wide()));
        CoTaskMemFree(Some(s.0 as *const _));
        Some(path)
    }
}

/// Only this user can read it, and it is not synced like the roaming one.
pub fn history_dir() -> Option<PathBuf> {
    unsafe {
        let s = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(String::from_utf16_lossy(s.as_wide()));
        CoTaskMemFree(Some(s.0 as *const _));
        Some(path.join("SnapClip").join("History"))
    }
}

pub fn save_png(dir: &Path, png: &[u8], stamp: Stamp) -> std::result::Result<String, String> {
    let (mut f, path) = new_file(dir, stamp, "png")?;
    f.write_all(png).map(|_| file_name(&path)).map_err(|e| {
        let _ = std::fs::remove_file(&path);
        e.to_string()
    })
}

/// Moves a finished recording out of the temporary folder.
pub fn save_recording(dir: &Path, from: &Path, stamp: Stamp, extension: &str) -> std::result::Result<PathBuf, String> {
    let (f, path) = new_file(dir, stamp, extension)?;
    drop(f);
    // Renaming does not reach other drives.
    let moved = std::fs::rename(from, &path).or_else(|_| {
        std::fs::copy(from, &path)?;
        std::fs::remove_file(from)
    });
    moved.map(|_| path.clone()).map_err(|e| {
        let _ = std::fs::remove_file(&path);
        e.to_string()
    })
}

pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Never overwrites: later saves get a numeric suffix.
fn new_file(dir: &Path, stamp: Stamp, extension: &str) -> std::result::Result<(std::fs::File, PathBuf), String> {
    for attempt in 1..1000 {
        let path = dir.join(stamp.file_name(attempt, extension));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(tr("同名文件过多", "too many files with the same name").into())
}

/// Opens the folder with the file selected.
pub fn show_in_folder(path: &Path) -> bool {
    let path = wide(&path.to_string_lossy());
    unsafe {
        let item = ILCreateFromPathW(PCWSTR(path.as_ptr()));
        if item.is_null() {
            return false;
        }
        let shown = SHOpenFolderAndSelectItems(item, None, 0).is_ok();
        ILFree(Some(item));
        shown
    }
}

/// Callers must validate the link first (`core::qr::link_host`).
pub fn open_url(url: &str) -> bool {
    let u = wide(url);
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(u.as_ptr()), None, None, SW_SHOWNORMAL) };
    r.0 as usize > 32
}

/// Two short noise bursts, synthesized once: a shutter without an asset file.
pub fn play_shutter() {
    static WAV: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wav = WAV.get_or_init(|| {
        const RATE: u32 = 22050;
        let mut seed = 0x1234_5678u32;
        let mut low = 0.0f32;
        let pcm: Vec<u8> = (0..RATE / 6)
            .flat_map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 16) as f32 / 32768.0 - 1.0;
                low += (noise - low) * 0.45;
                let t = i as f32 / RATE as f32;
                let burst = |at: f32, decay: f32| if t < at { 0.0 } else { (-(t - at) * decay).exp() };
                let s = low * (0.5 * burst(0.0, 130.0) + 0.35 * burst(0.065, 90.0));
                ((s * 20000.0) as i16).to_le_bytes()
            })
            .collect();
        let mut w = Vec::with_capacity(44 + pcm.len());
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        w.extend_from_slice(&RATE.to_le_bytes());
        w.extend_from_slice(&(RATE * 2).to_le_bytes());
        w.extend_from_slice(b"\x02\0\x10\0data");
        w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        w.extend_from_slice(&pcm);
        w
    });
    unsafe {
        let _ = PlaySoundW(PCWSTR(wav.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

// MARK: settings

const KEY: PCWSTR = w!("Software\\SnapClip");
/// Empty or missing for the default one.
const HISTORY_FOLDER: PCWSTR = w!("HistoryFolder");
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

fn read_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n))
    };
    r.is_ok().then_some(v)
}

fn write_dword(name: PCWSTR, v: u32) {
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_DWORD.0, Some(&v as *const _ as *const _), 4);
    }
}

fn read_text(name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut n = size_of_val(&buf) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut n)) };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())]))
}

fn write_text(name: PCWSTR, text: &str) {
    let w = wide(text);
    unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_SZ.0, Some(w.as_ptr() as *const _), w.len() as u32 * 2);
    }
}

/// The version that ran last. Versions before 2.3.0 did not tell.
pub fn last_version() -> Option<String> {
    read_text(w!("LastVersion"))
}

pub fn save_last_version(version: &str) {
    write_text(w!("LastVersion"), version);
}

pub fn load_recording() -> Options {
    Options {
        mic_id: read_text(w!("RecordMicrophone")).unwrap_or_default(),
        camera_id: read_text(w!("RecordCamera")).unwrap_or_default(),
        ..read_dword(KEY, w!("Record")).map(Options::unpack).unwrap_or_default()
    }
}

pub fn save_recording_options(o: &Options) {
    write_dword(w!("Record"), o.pack());
    write_text(w!("RecordMicrophone"), &o.mic_id);
    write_text(w!("RecordCamera"), &o.camera_id);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub region: Hotkey,
    pub screen: Hotkey,
    pub sound: bool,
    pub auto_update: bool,
    /// Hands the shortcuts back while a full-screen game is in front.
    pub pause_in_games: bool,
    pub lang: Lang,
    pub hidden: Hidden,
    /// How many screenshots to keep.
    pub limit: Limit,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { region: Hotkey::REGION, screen: Hotkey::SCREEN, sound: true, auto_update: true, pause_in_games: true, lang: Lang::System, hidden: Hidden::default(), limit: Limit::default() }
    }
}

impl Settings {
    /// Second value asks for the settings to be written back.
    pub fn load() -> (Settings, bool) {
        let d = Settings::default();
        let key = |n| read_dword(KEY, n).and_then(Hotkey::unpack);
        let mut s = Settings {
            region: key(w!("HotkeyRegion")).unwrap_or(d.region),
            screen: key(w!("HotkeyScreen")).unwrap_or(d.screen),
            sound: read_dword(KEY, w!("Sound")).unwrap_or(1) != 0,
            auto_update: read_dword(KEY, w!("AutoUpdate")).unwrap_or(1) != 0,
            pause_in_games: read_dword(KEY, w!("PauseInGames")).unwrap_or(1) != 0,
            lang: read_dword(KEY, w!("Language")).map(Lang::from_number).unwrap_or_default(),
            hidden: Hidden(read_dword(KEY, w!("HiddenFeatures")).unwrap_or(0)),
            limit: read_dword(KEY, w!("HistoryLimit")).and_then(Limit::from_number).unwrap_or_default(),
        };
        // The first test build stored its defaults. Move on from them once.
        if read_dword(KEY, w!("Version")).is_none() {
            if s.region == Hotkey::OLD_REGION {
                s.region = d.region;
            }
            if s.screen == Hotkey::OLD_SCREEN {
                s.screen = d.screen;
            }
        }
        (s, read_dword(KEY, w!("Version")).is_none())
    }

    pub fn save(&self) {
        write_dword(w!("HotkeyRegion"), self.region.pack());
        write_dword(w!("HotkeyScreen"), self.screen.pack());
        write_dword(w!("Sound"), self.sound as u32);
        write_dword(w!("Version"), 2);
        write_dword(w!("AutoUpdate"), self.auto_update as u32);
        write_dword(w!("PauseInGames"), self.pause_in_games as u32);
        write_dword(w!("Language"), self.lang as u32);
        write_dword(w!("HiddenFeatures"), self.hidden.0);
        write_dword(w!("HistoryLimit"), self.limit.0);
    }
}

/// Puts the chosen language, or that of Windows, into effect.
pub fn apply_language(lang: Lang) {
    const LANG_CHINESE: u32 = 4;
    // The low ten bits are the language without its region.
    let system = unsafe { GetUserDefaultUILanguage() } as u32 & 0x3FF;
    lang::set_english(!lang.is_chinese(system == LANG_CHINESE));
}

pub fn dark_mode() -> bool {
    read_dword(
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("AppsUseLightTheme"),
    ) == Some(0)
}

fn run_command() -> Option<Vec<u16>> {
    let exe = std::env::current_exe().ok()?;
    Some(wide(&format!("\"{}\" --background", exe.display())))
}

/// True only if Windows would start this very executable at sign-in.
pub fn autostart() -> bool {
    let mut buf = [0u16; 1024];
    let mut n = size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN, w!("SnapClip"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut n))
    };
    if r.is_err() || run_command().is_none_or(|c| !buf.starts_with(&c)) {
        return false;
    }
    // Task Manager's startup page stores "disabled" as an odd first byte.
    let mut state = [0u8; 12];
    let mut n = 12u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, APPROVED, w!("SnapClip"), RRF_RT_REG_BINARY, None, Some(state.as_mut_ptr() as *mut _), Some(&mut n))
    };
    r.is_err() || state[0] & 1 == 0
}

pub fn set_autostart(on: bool) -> bool {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, w!("SnapClip"));
        if on {
            let Some(cmd) = run_command() else { return false };
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("SnapClip"), REG_SZ.0, Some(cmd.as_ptr() as *const _), cmd.len() as u32 * 2)
                .is_ok()
        } else {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("SnapClip"));
            r.is_ok() || r == ERROR_FILE_NOT_FOUND
        }
    }
}

pub fn rect_of(rc: RECT) -> R {
    r(rc.left as f32, rc.top as f32, (rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32)
}
