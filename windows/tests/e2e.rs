//! Drives the real SnapClip.exe with synthetic input and checks the clipboard.
//! It takes over mouse, keyboard and clipboard, so it only runs on request:
//!
//!     cargo test --test e2e -- --ignored --nocapture
//!
//! Screenshots of every step go to `target/e2e` (override: SNAPCLIP_E2E_DIR).
#![cfg(windows)]

use snapclip::core::editor::*;
use snapclip::core::features::{Feature, Hidden, DRAWING, OTHERS};
use snapclip::core::geom::*;
use snapclip::core::history::{HistoryFolder, Limit};
use snapclip::core::image::Image;
use snapclip::core::lang::Lang;
use snapclip::core::{layout, table, table_export};
use snapclip::win::gfx::{ty, Gfx};
use snapclip::win::sheet::Sheet;
use snapclip::win::{ocr, sys};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const EXE: &str = env!("CARGO_BIN_EXE_SnapClip");
const OVERLAY: PCWSTR = w!("SnapClipWindow");
const LINK: &str = "https://example.com/snapclip";

thread_local!(static PICTURE: RefCell<Option<Image>> = const { RefCell::new(None) });

unsafe extern "system" fn stage_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            PICTURE.with(|p| {
                if let Some(img) = &*p.borrow() {
                    let dib = sys::to_dib(img);
                    SetDIBitsToDevice(
                        dc, 0, 0, img.w, img.h, 0, 0, 0, img.h,
                        dib[40..].as_ptr() as *const _, dib.as_ptr() as *const BITMAPINFO, DIB_RGB_COLORS,
                    );
                }
            });
            let _ = EndPaint(h, &ps);
            return LRESULT(0);
        }
        DefWindowProcW(h, msg, w, l)
    }
}

// A scrolling page with a fixed header, painted from one tall picture.
const HEADER: i32 = 40;
thread_local!(static SCROLL: Cell<i32> = const { Cell::new(0) });

unsafe extern "system" fn page_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEWHEEL => {
                let mut rc = RECT::default();
                let _ = GetClientRect(h, &mut rc);
                let end = PICTURE.with(|p| p.borrow().as_ref().map_or(0, |i| i.h as i32)) - rc.bottom;
                let step = (w.0 >> 16) as u16 as i16 as i32 * 100 / 120;
                SCROLL.set((SCROLL.get() - step).clamp(0, end));
                let _ = InvalidateRect(Some(h), None, false);
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(h, &mut rc);
                PICTURE.with(|p| {
                    if let Some(img) = &*p.borrow() {
                        // Slowly, in two halves: captures must not use a page
                        // that is only partly up to date.
                        let half = rc.bottom * 2 / 3;
                        let body = |y0, y1| (y0, y1, SCROLL.get() + y0);
                        for (y0, y1, from) in [(0, HEADER, 0), body(HEADER, half), body(half, rc.bottom)] {
                            if y0 == half {
                                let _ = GdiFlush();
                                std::thread::sleep(Duration::from_millis(12));
                            }
                            let part = img.crop(0, from as u32, img.w, (y1 - y0) as u32);
                            let dib = sys::to_dib(&part);
                            SetDIBitsToDevice(
                                dc, 0, y0, part.w, part.h, 0, 0, 0, part.h,
                                dib[40..].as_ptr() as *const _, dib.as_ptr() as *const BITMAPINFO, DIB_RGB_COLORS,
                            );
                        }
                    }
                });
                let _ = EndPaint(h, &ps);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, msg, w, l),
        }
    }
}

fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let mut m = MSG::default();
    while Instant::now() < end {
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(15), "timed out waiting for {what}");
        pump(30);
    }
}

fn send(i: INPUT) {
    unsafe { SendInput(&[i], size_of::<INPUT>() as i32) };
    pump(12);
}

fn key(vk: VIRTUAL_KEY, up: bool) {
    let flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    });
}

fn chord(keys: &[VIRTUAL_KEY]) {
    keys.iter().for_each(|k| key(*k, false));
    keys.iter().rev().for_each(|k| key(*k, true));
    pump(60);
}

fn type_text(s: &str) {
    for c in s.encode_utf16() {
        for up in [false, true] {
            let flags = KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
            send(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: c, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
            });
        }
    }
    pump(60);
}

fn mouse(flags: MOUSE_EVENT_FLAGS, q: P) {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN) as f32, GetSystemMetrics(SM_CYSCREEN) as f32) };
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: ((q.x + 0.5) * 65536.0 / w) as i32,
                dy: ((q.y + 0.5) * 65536.0 / h) as i32,
                mouseData: 0,
                dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
}

fn wheel(q: P, notches: i32) {
    hover(q);
    sys::wheel(notches);
    pump(250);
}

fn hover(q: P) {
    mouse(MOUSE_EVENT_FLAGS(0), q);
    pump(80);
}

fn click(q: P) {
    hover(q);
    mouse(MOUSEEVENTF_LEFTDOWN, q);
    mouse(MOUSEEVENTF_LEFTUP, q);
    pump(120);
}

fn drag(a: P, b: P) {
    hover(a);
    mouse(MOUSEEVENTF_LEFTDOWN, a);
    for i in 1..=10 {
        let f = i as f32 / 10.0;
        mouse(MOUSE_EVENT_FLAGS(0), p(a.x + (b.x - a.x) * f, a.y + (b.y - a.y) * f));
    }
    mouse(MOUSEEVENTF_LEFTUP, b);
    pump(100);
}

/// Drags over exactly these pixels. The last one belongs to the selection.
fn select(b: R) {
    drag(p(b.x, b.y), p(b.right() - 1.0, b.bottom() - 1.0));
}

/// The overlay once it can be seen. It is cloaked until its first frame is
/// drawn, and the mouse still reaches the windows behind it until then.
fn overlay() -> Option<(HWND, RECT)> {
    let h = unsafe { FindWindowW(OVERLAY, None) }.ok()?;
    let mut rc = RECT::default();
    let mut cloaked = 0u32;
    unsafe {
        GetWindowRect(h, &mut rc).ok()?;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
        (IsWindowVisible(h).as_bool() && cloaked == 0).then_some((h, rc))
    }
}

fn clipboard_image() -> Option<Image> {
    unsafe {
        OpenClipboard(None).ok()?;
        let png = GetClipboardData(RegisterClipboardFormatW(w!("PNG"))).ok().map(|h| {
            let h = HGLOBAL(h.0);
            let s = std::slice::from_raw_parts(GlobalLock(h) as *const u8, GlobalSize(h)).to_vec();
            let _ = GlobalUnlock(h);
            s
        });
        let has_dib = IsClipboardFormatAvailable(8).is_ok();
        let _ = CloseClipboard();
        assert!(png.is_none() || has_dib, "DIB missing next to PNG");
        Image::from_png(&png?).ok()
    }
}

fn pin() -> Option<(HWND, R)> {
    // The app follows the language of Windows.
    let find = |title| unsafe { FindWindowW(OVERLAY, title) };
    let h = find(w!("SnapClip Pin")).or_else(|_| find(w!("SnapClip 贴图"))).ok()?;
    let mut rc = RECT::default();
    unsafe { GetWindowRect(h, &mut rc).ok()? };
    Some((h, sys::rect_of(rc)))
}

fn clipboard_html() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let html = GetClipboardData(RegisterClipboardFormatW(w!("HTML Format"))).ok().map(|h| {
            let h = HGLOBAL(h.0);
            let s = std::slice::from_raw_parts(GlobalLock(h) as *const u8, GlobalSize(h)).to_vec();
            let _ = GlobalUnlock(h);
            String::from_utf8(s).unwrap()
        });
        let _ = CloseClipboard();
        html
    }
}

/// Many numbered lines, some of them blank.
fn page_picture(g: &Gfx, w: u32, h: u32) -> Image {
    let mut px = vec![255u8; (w * h * 4) as usize];
    for row in px.chunks_exact_mut(w as usize * 4).take(HEADER as usize) {
        row.chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&[120, 80, 40, 255]));
    }
    let blank = Image::from_vec(w, h, px);
    let lines: Vec<_> = (0..(h - 60) / 30)
        .filter(|n| n % 6 != 5)
        .map(|n| {
            let text = format!("Line {n}: 第 {} 行，长截图拼接测试 {}", n * 7 % 100, n * n * 7919 % 100003);
            let (tw, th) = g.measure_note(&text, Font::System, 16.0);
            let frame = r(20.0, 50.0 + n as f32 * 30.0, tw, th);
            let kind = Kind::Text { text, frame, font: Font::System, size: 16.0, angle: 0.0 };
            Annotation { id: n as u64, kind, color: Color(0x222222), width: 0.0 }
        })
        .collect();
    g.export(&blank, r(0.0, 0.0, w as f32, h as f32), &lines).unwrap()
}

struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

struct Shots(PathBuf, RECT);

impl Shots {
    fn take(&self, name: &str) -> Image {
        pump(350);
        let img = sys::capture(self.1).unwrap();
        std::fs::write(self.0.join(format!("{name}.png")), img.to_png().unwrap()).unwrap();
        img
    }
}

/// Button number `i` of the toolbar: 11 for editing, 4 others, 4 to finish.
fn tool(bar: R, i: usize) -> P {
    let splits = (i >= 11) as u8 + (i >= 15) as u8;
    p(bar.x + 26.0 + 40.0 * i as f32 + 13.0 * splits as f32, bar.y + 26.0)
}

/// A page with text and a QR code, so that recognition has something to find.
fn stage_picture(g: &Gfx, w: u32, h: u32) -> Image {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let card = (40..w - 40).contains(&x) && (40..h - 40).contains(&y);
            let v = if card { [250, 252, 253] } else { [200u8, (150 + x * 60 / w) as u8, (120 + y * 80 / h) as u8] };
            px.extend([v[0], v[1], v[2], 255]);
        }
    }
    let code = qrcode::QrCode::new(LINK).unwrap();
    let n = code.width();
    for (i, c) in code.to_colors().into_iter().enumerate() {
        if c == qrcode::Color::Dark {
            for y in 0..5 {
                for x in 0..5 {
                    let at = ((90 + (i / n) * 5 + y) * w as usize + 560 + (i % n) * 5 + x) * 4;
                    px[at..at + 3].fill(20);
                }
            }
        }
    }
    let img = Image::from_vec(w, h, px);
    let line = |id, text: &str, x, y, size, color| {
        let (tw, th) = g.measure_note(text, Font::System, size);
        let kind = Kind::Text { text: text.into(), frame: r(x, y, tw, th), font: Font::System, size, angle: 0.0 };
        Annotation { id, kind, color: Color(color), width: 0.0 }
    };
    let notes = [
        line(1, "Quarterly report", 70.0, 60.0, 30.0, 0x222222),
        line(2, "季度报告：本机文字识别测试", 70.0, 110.0, 20.0, 0x333333),
        line(3, "Account 6222 0000 1234 5678", 70.0, 150.0, 18.0, 0x444444),
        line(4, "Revenue grew twelve percent year over year.", 70.0, 185.0, 16.0, 0x555555),
    ];
    g.export(&img, r(0.0, 0.0, w as f32, h as f32), &notes).unwrap()
}

/// Not a test: a copy of this executable runs it to play a full-screen program.
#[test]
#[ignore = "helper of whole_workflow"]
fn fullscreen_program() {
    if std::env::var_os("SNAPCLIP_FULLSCREEN").is_none() {
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let wc = WNDCLASSW { lpfnWndProc: Some(stage_proc), hInstance: inst, lpszClassName: w!("Fullscreen"), ..Default::default() };
        RegisterClassW(&wc);
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("Fullscreen"), w!("Fullscreen"), WS_POPUP | WS_VISIBLE, 0, 0, w, h, None, None, Some(inst), None,
        )
        .unwrap();
        // Windows only lets the program with the latest input come to the front.
        send(INPUT { r#type: INPUT_MOUSE, ..Default::default() });
        let _ = SetForegroundWindow(hwnd);
    }
    pump(60_000);
}

/// Runs the helper as `folder\\program.exe` and waits until it is in front.
fn fullscreen(folder: &std::path::Path) -> App {
    std::fs::create_dir_all(folder).unwrap();
    let exe = folder.join("program.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let child = Command::new(exe).args(["--ignored", "--exact", "fullscreen_program"]).env("SNAPCLIP_FULLSCREEN", "1").spawn().unwrap();
    wait("full-screen program", || unsafe {
        FindWindowW(w!("Fullscreen"), None).is_ok_and(|h| h == GetForegroundWindow())
    });
    App(child)
}

/// There is only one mouse: one workflow after the other.
static MOUSE: Mutex<()> = Mutex::new(());

fn prepare() -> (MutexGuard<'static, ()>, R, Shots) {
    let turn = MOUSE.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let dir = std::env::var("SNAPCLIP_E2E_DIR").map(PathBuf::from).unwrap_or_else(|_| "target/e2e".into());
    std::fs::create_dir_all(&dir).unwrap();
    let mon = sys::monitors().into_iter().find(|m| m.primary).unwrap();
    let screen = sys::rect_of(mon.rect);
    println!("screen {screen:?} scale {}", mon.scale);
    assert_eq!(mon.scale, 1.0, "run at 100% scaling");
    assert!(screen.w >= 1000.0 && screen.h >= 700.0);
    // What is new must not get in the way of the workflows.
    sys::save_last_version(snapclip::win::update::VERSION);
    // Every workflow starts without screenshots, in the default folder.
    assert!(sys::save_history_folder(&HistoryFolder { path: sys::history_dir().unwrap(), chosen: false }));
    history_files().iter().for_each(|f| std::fs::remove_file(f).unwrap());
    (turn, screen, Shots(dir, mon.rect))
}

fn is_wine() -> bool {
    unsafe { GetModuleHandleW(w!("ntdll.dll")).is_ok_and(|h| GetProcAddress(h, s!("wine_get_version")).is_some()) }
}

#[test]
#[ignore = "takes over mouse, keyboard and clipboard"]
fn news_after_an_update() {
    let (_turn, _, shots) = prepare();
    sys::Settings { lang: Lang::Chinese, ..Default::default() }.save();
    let news = || unsafe { FindWindowW(None, w!("SnapClip 更新内容")) }.ok().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool());
    let start = || {
        let app = App(Command::new(EXE).arg("--background").spawn().unwrap());
        wait("tray window", || unsafe { FindWindowW(w!("SnapClipMain"), None) }.is_ok());
        pump(1000);
        app
    };
    sys::save_last_version("2.2.0");
    let app = start();
    wait("what is new", || news().is_some());
    let hwnd = news().unwrap();
    assert_ne!(unsafe { GetForegroundWindow() }, hwnd, "it must not take the keyboard");
    shots.take("60-news");
    let mut rc = RECT::default();
    unsafe { GetClientRect(hwnd, &mut rc) }.unwrap();
    let mut at = POINT { x: rc.right - 80, y: rc.bottom - 40 };
    let _ = unsafe { ClientToScreen(hwnd, &mut at) };
    click(p(at.x as f32, at.y as f32));
    wait("what is new to close", || news().is_none());
    drop(app);
    pump(500);
    let _app = start();
    assert!(news().is_none(), "told once");
}

/// A picture of a table: seen in the panel, copied for Excel and as Markdown.
#[test]
#[ignore = "takes over mouse, keyboard and clipboard"]
fn copies_a_table() {
    let (_turn, screen, shots) = prepare();
    let picture = Image::from_png(include_bytes!("../../fixtures/tables/english.png")).unwrap();
    // The same recognition as in the app, to know what to expect.
    let words = match ocr::recognize(&picture) {
        Ok(words) => words,
        Err(e) => return eprintln!("SKIPPED: {e}"),
    };
    let found = table::extract(&words, table::Boxes::Tight).expect("a table");
    println!("{:?}", found.rows);
    assert_eq!((found.rows.len(), found.rows[0].len()), (5, 4));
    let area = r(60.0, 50.0, picture.w as f32, picture.h as f32);
    let sheet = Sheet::new(&Gfx::new().unwrap(), found.clone());

    sys::Settings { lang: Lang::Chinese, ..Default::default() }.save();
    PICTURE.with(|c| *c.borrow_mut() = Some(picture));
    let stage = unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let wc = WNDCLASSW { lpfnWndProc: Some(stage_proc), hInstance: inst, lpszClassName: w!("TableStage"), ..Default::default() };
        RegisterClassW(&wc);
        let (w, h) = (area.w as i32, area.h as i32);
        CreateWindowExW(WS_EX_TOPMOST, w!("TableStage"), w!("Table"), WS_POPUP | WS_VISIBLE, 60, 50, w, h, None, None, Some(inst), None)
            .unwrap()
    };
    pump(300);
    let _app = App(Command::new(EXE).arg("--background").spawn().unwrap());
    wait("tray window", || unsafe { FindWindowW(w!("SnapClipMain"), None) }.is_ok());
    pump(400);
    chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
    wait("selection overlay", || overlay().is_some());
    select(area);
    let bar = layout::toolbar(area, screen, 798.0, 52.0);
    click(tool(bar, 11));
    pump(4000);
    shots.take("70-table");

    let (w, h) = (sheet.size().0 + 24.0, sheet.size().1 + 54.0);
    let panel = layout::panel(area, bar, screen, w, h);
    // The panel moves with the mouse, and its buttons with it.
    let grab = p(panel.x + 4.0, panel.y + 4.0);
    drag(grab, grab.offset(-40.0, -30.0));
    shots.take("70-table-moved");
    let panel = panel.offset(-40.0, -30.0).shifted_into(screen.inset(6.0));
    let button = |from_right: f32| p(panel.right() - from_right, panel.bottom() - 22.0);
    click(button(64.0));
    pump(300);
    let html = clipboard_html().expect("HTML on the clipboard");
    assert!(html.contains(&table_export::html(&found.rows)), "{html}");
    let text = sys::paste_text(HWND::default()).unwrap();
    assert_eq!(text.replace("\r\n", "\n"), table_export::tsv(&found.rows));
    shots.take("71-table-copied");
    click(button(172.0));
    pump(300);
    assert!(clipboard_html().is_none());
    let text = sys::paste_text(HWND::default()).unwrap();
    assert_eq!(text.replace("\r\n", "\n"), table_export::markdown(&found.rows));

    chord(&[VK_ESCAPE]);
    chord(&[VK_ESCAPE]);
    wait("overlay to close", || overlay().is_none());
    sys::Settings::default().save();
    unsafe {
        let _ = DestroyWindow(stage);
    }
}

/// Turned off in the settings: gone from both bars, and the keys do nothing.
#[test]
#[ignore = "takes over mouse, keyboard and clipboard"]
fn hides_features() {
    let (_turn, screen, shots) = prepare();
    let hidden = |features: &[Feature]| features.iter().fold(Hidden::default(), |h, f| h.toggled(*f));
    let run = |hidden: Hidden| {
        sys::Settings { lang: Lang::Chinese, hidden, ..Default::default() }.save();
        let app = App(Command::new(EXE).arg("--background").spawn().unwrap());
        wait("tray window", || unsafe { FindWindowW(w!("SnapClipMain"), None) }.is_ok());
        pump(400);
        app
    };
    let area = r(200.0, 200.0, 600.0, 400.0);
    let open = || {
        chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
        wait("selection overlay", || overlay().is_some());
        select(area);
    };
    let close = || {
        chord(&[VK_ESCAPE]);
        wait("overlay to close", || overlay().is_none());
        pump(300);
    };
    // The kind in use has a white background, far brighter than the dimmed screen.
    let white = |shot: &Image, x: i32| shot.pixel((screen.w as i32 / 2 + x) as u32, 22)[..3].iter().all(|c| *c > 240);

    // Only rectangle and pin are left next to the four fixed buttons.
    let app = run(hidden(&[DRAWING.as_slice(), &OTHERS].concat()).toggled(Feature::Rect).toggled(Feature::Pin));
    open();
    let shot = shots.take("80-few-features");
    assert!(!(-150..150).any(|x| white(&shot, x)), "nothing to switch between");
    chord(&[VK_L]);
    chord(&[VK_N]);
    let shot = shots.take("81-keys-do-nothing");
    // 6 buttons in 3 groups. The first one is still tinted, and no message below.
    let bar = layout::toolbar(area, screen, 278.0, 52.0);
    let tinted = |x: f32| {
        let c = shot.pixel((bar.x + x) as u32, bar.y as u32 + 26);
        c[2] as i32 > c[0] as i32 + 10
    };
    assert!(tinted(12.0) && !tinted(52.0), "selecting is still active");
    assert_eq!(overlay().map(|o| sys::rect_of(o.1)), Some(screen));
    click(p(bar.x + 66.0, bar.y + 26.0));
    drag(p(250.0, 250.0), p(400.0, 350.0));
    click(p(bar.right() - 26.0, bar.y + 26.0));
    wait("editor to close", || overlay().is_none());
    wait("picture", || clipboard_image().is_some_and(|i| (i.w, i.h) == (600, 400)));
    let picture = clipboard_image().unwrap();
    assert_eq!(picture.pixel(50, 100), [0x48, 0x65, 0xE9, 255], "the rectangle was drawn");
    drop(app);
    pump(500);

    // The bar at the top keeps what is left, and an empty group leaves no line.
    let app = run(hidden(&[Feature::Ocr, Feature::Qr, Feature::Long, Feature::Pin]));
    open();
    let shot = shots.take("82-no-middle-group");
    // 截图 and 录屏, 60 each, after a grip of 30.
    assert!(white(&shot, -44) && white(&shot, 2) && !white(&shot, -56) && !white(&shot, 14), "two kinds of captures");
    let bar = layout::toolbar(area, screen, 625.0, 52.0);
    click(p(bar.right() - 26.0, bar.y + 26.0));
    wait("editor to close", || overlay().is_none());

    // The switches in the settings.
    assert!(Command::new(EXE).status().unwrap().success());
    wait("panel", || overlay().is_some());
    pump(300);
    let panel = sys::rect_of(overlay().unwrap().1);
    click(p(panel.x + 40.0, panel.bottom() - 26.0));
    wait("settings window", || overlay().is_some_and(|o| sys::rect_of(o.1).w > 600.0));
    pump(500);
    let mut o = POINT::default();
    let _ = unsafe { ClientToScreen(overlay().unwrap().0, &mut o) };
    let at = |x: f32, y: f32| p(o.x as f32 + x, o.y as f32 + y);
    click(at(80.0, 137.0));
    shots.take("83-features");
    // The last cell of the first section, then the button below both.
    let before = sys::Settings::load().0.hidden;
    click(at(640.0, 221.0));
    assert_eq!(sys::Settings::load().0.hidden, before.toggled(Feature::Crop));
    click(at(660.0, 412.0));
    assert_eq!(sys::Settings::load().0.hidden, Hidden::default());
    shots.take("84-features-all");
    chord(&[VK_ESCAPE]);
    wait("settings to close", || overlay().is_none());
    open();
    shots.take("85-all-features");
    close();
    drop(app);
    sys::Settings::default().save();
}

/// Names a folder in the system's dialog and accepts it. On Windows the keys
/// may go to its list or its suggestions, so the controls are used directly.
fn enter_folder(dialog: HWND, path: &str, shoot: impl FnOnce() -> Image) {
    let find = |id| {
        let mut last = None;
        while let Ok(h) = unsafe { FindWindowExW(Some(dialog), last, None, None) } {
            let mut class = [0u16; 64];
            let n = unsafe { GetClassNameW(h, &mut class) } as usize;
            println!("dialog control {} {}", unsafe { GetDlgCtrlID(h) }, String::from_utf16_lossy(&class[..n]));
            if unsafe { GetDlgCtrlID(h) } == id {
                return Some(h);
            }
            last = Some(h);
        }
        None
    };
    if is_wine() {
        type_text(path);
        shoot();
        return chord(&[VK_RETURN]);
    }
    let (edit, ok) = (find(1152).expect("name field"), find(1).expect("button"));
    let text = sys::wide(path);
    unsafe { SendMessageW(edit, WM_SETTEXT, None, Some(LPARAM(text.as_ptr() as isize))) };
    pump(300);
    shoot();
    let _ = unsafe { PostMessageW(Some(ok), BM_CLICK, WPARAM(0), LPARAM(0)) };
}

/// The kept screenshots, newest first.
fn history_files() -> Vec<PathBuf> {
    let files = std::fs::read_dir(sys::history_dir().unwrap()).into_iter().flatten().map(|f| f.unwrap().path());
    let mut files: Vec<_> = files.filter(|f| f.extension().is_some_and(|e| e == "png")).collect();
    files.sort_by(|a, b| b.cmp(a));
    files
}

/// Screenshots are files that survive a restart. The panel lists five, and
/// all of them are in the library.
#[test]
#[ignore = "takes over mouse, keyboard and clipboard"]
fn keeps_history() {
    let (_turn, _, shots) = prepare();
    let run = || {
        let app = App(Command::new(EXE).arg("--background").spawn().unwrap());
        wait("tray window", || unsafe { FindWindowW(w!("SnapClipMain"), None) }.is_ok());
        pump(400);
        app
    };
    let show_panel = || {
        assert!(Command::new(EXE).status().unwrap().success());
        wait("panel", || overlay().is_some());
        // The thumbnails come a moment later.
        pump(800);
        sys::rect_of(overlay().unwrap().1)
    };
    sys::Settings { lang: Lang::Chinese, ..Default::default() }.save();
    let app = run();
    // Each one can be told from the others by its width.
    let width = |n: i32| 300 + 10 * n;
    for n in 1..=8 {
        chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
        wait("selection overlay", || overlay().is_some());
        pump(300);
        select(r(100.0, 100.0, width(n) as f32, 200.0));
        chord(&[VK_RETURN]);
        wait("picture", || clipboard_image().is_some_and(|i| i.w == width(n) as u32));
    }
    wait("files", || history_files().len() == 8);
    let widths = || history_files().iter().map(|f| Image::from_png(&std::fs::read(f).unwrap()).unwrap().w as i32).collect::<Vec<_>>();
    assert_eq!(widths(), (1..=8).rev().map(width).collect::<Vec<_>>());
    println!("with 8 screenshots: {}", memory(&app.0));
    drop(app);
    pump(500);

    let app = run();
    let panel = show_panel();
    shots.take("90-panel-with-five");
    // Three rows, or five where there is room.
    assert!(panel.h > 550.0, "{panel:?}");
    let library_button = |panel: R| p(panel.right() - 46.0, panel.y + 202.0);
    click(library_button(panel));
    wait("library", || overlay().is_some_and(|o| sys::rect_of(o.1).w > 700.0));
    pump(800);
    shots.take("91-library");
    let origin = || {
        let mut o = POINT::default();
        let _ = unsafe { ClientToScreen(overlay().unwrap().0, &mut o) };
        p(o.x as f32, o.y as f32)
    };
    let o = origin();
    // Clicking a thumbnail copies: the second card, then the oldest at the end.
    click(o.offset(390.0, 150.0));
    wait("second newest", || clipboard_image().is_some_and(|i| i.w == width(7) as u32));
    wheel(o.offset(390.0, 300.0), -20);
    pump(600);
    shots.take("92-library-end");
    click(o.offset(390.0, 480.0));
    wait("oldest", || clipboard_image().is_some_and(|i| i.w == width(1) as u32));
    // Clearing asks first, and Cancel is the default.
    click(o.offset(735.0, 30.0));
    let question = || unsafe { FindWindowW(w!("#32770"), w!("清空历史截图")) }.is_ok();
    wait("question", question);
    shots.take("93-question");
    chord(&[VK_RETURN]);
    wait("question to close", || !question());
    assert_eq!(history_files().len(), 8);
    chord(&[VK_ESCAPE]);
    wait("library to close", || overlay().is_none());

    // The settings.
    let panel = show_panel();
    click(p(panel.x + 40.0, panel.bottom() - 26.0));
    wait("settings window", || overlay().is_some_and(|o| (600.0..740.0).contains(&sys::rect_of(o.1).w)));
    pump(400);
    let o = origin();
    click(o.offset(80.0, 213.0));
    shots.take("94-settings-history");
    // The last choice keeps all of them.
    click(o.offset(655.0, 81.0));
    assert_eq!(sys::Settings::load().0.limit, Limit(0));
    // Another folder, which has a file of its own.
    let there = sys::history_dir().unwrap().parent().unwrap().with_file_name("snapclip-e2e-folder");
    let _ = std::fs::remove_dir_all(&there);
    std::fs::create_dir(&there).unwrap();
    std::fs::write(there.join("mine.txt"), "mine").unwrap();
    let moved = || std::fs::read_dir(there.join("SnapClip")).map_or(0, |d| d.count());
    let title = w!("截图仓库的保存位置");
    let dialog = || unsafe { FindWindowW(w!("#32770"), title) }.is_ok();
    click(o.offset(660.0, 205.0));
    wait("folder dialog", dialog);
    pump(1500);
    enter_folder(unsafe { FindWindowW(w!("#32770"), title) }.unwrap(), there.to_str().unwrap(), || shots.take("95-folder-dialog"));
    wait("folder dialog to close", || !dialog());
    wait("files in the new folder", || moved() == 8 && history_files().is_empty());
    pump(400);
    shots.take("96-settings-new-folder");
    assert_eq!(sys::history_folder().unwrap().path, there.join("SnapClip"));
    // And back.
    click(o.offset(590.0, 205.0));
    wait("files in the old folder", || moved() == 0 && history_files().len() == 8);
    assert!(!sys::history_folder().unwrap().chosen);
    assert!(there.join("mine.txt").exists());
    let _ = std::fs::remove_dir_all(&there);
    chord(&[VK_ESCAPE]);
    wait("settings to close", || overlay().is_none());

    // The library can be opened without any screenshots, too.
    let panel = show_panel();
    click(library_button(panel));
    wait("library", || overlay().is_some_and(|o| sys::rect_of(o.1).w > 700.0));
    pump(400);
    click(origin().offset(735.0, 30.0));
    wait("question", question);
    chord(&[VK_LEFT]);
    chord(&[VK_RETURN]);
    wait("no files", || history_files().is_empty());
    chord(&[VK_ESCAPE]);
    wait("library to close", || overlay().is_none());
    let panel = show_panel();
    shots.take("97-panel-empty");
    click(library_button(panel));
    wait("empty library", || overlay().is_some_and(|o| sys::rect_of(o.1).w > 700.0));
    chord(&[VK_ESCAPE]);
    wait("library to close", || overlay().is_none());
    println!("after looking at 8: {}", memory(&app.0));
    drop(app);
    sys::Settings::default().save();
}

/// The window with the buttons of a recording, known by its size.
fn control_bar() -> Option<R> {
    let mut last = None;
    loop {
        let h = unsafe { FindWindowExW(None, last, OVERLAY, None) }.ok()?;
        let mut rc = RECT::default();
        unsafe { GetWindowRect(h, &mut rc).ok()? };
        let b = sys::rect_of(rc);
        if (b.w, b.h) == (420.0, 104.0) && unsafe { IsWindowVisible(h) }.as_bool() {
            return Some(b);
        }
        last = Some(h);
    }
}

/// SnapClip's files on the desktop.
fn recordings() -> Vec<PathBuf> {
    let files = std::fs::read_dir(sys::desktop_dir().unwrap()).unwrap().map(|f| f.unwrap().path());
    files.filter(|f| f.extension().is_some_and(|e| e == "gif" || e == "mp4")).collect()
}

#[test]
#[ignore = "takes over mouse, keyboard and clipboard"]
fn recording_workflow() {
    let (_turn, _, shots) = prepare();
    // Chinese characters are as wide as high, so the buttons can be found.
    sys::Settings { lang: Lang::Chinese, ..Default::default() }.save();
    sys::save_recording_options(&Default::default());
    let g = Gfx::new().unwrap();
    PICTURE.with(|c| *c.borrow_mut() = Some(stage_picture(&g, 840, 700)));
    let stage = unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let wc = WNDCLASSW { lpfnWndProc: Some(stage_proc), hInstance: inst, lpszClassName: w!("Stage2"), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_TOPMOST, w!("Stage2"), w!("Stage2"), WS_POPUP | WS_VISIBLE, 60, 90, 840, 700, None, None, Some(inst), None,
        )
        .unwrap()
    };
    let _app = App(Command::new(EXE).arg("--background").spawn().unwrap());
    wait("tray window", || unsafe { FindWindowW(w!("SnapClipMain"), None) }.is_ok());
    pump(400);
    let begin = || {
        chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
        wait("overlay", || overlay().is_some());
        pump(200);
    };
    let middle = shots.1.right as f32 / 2.0;
    // 截图 is 60 wide, 长截图 74, 录屏 60 and 提取文字 88, after a grip of 30.
    let mode = |x: f32| p(middle - 160.0 + x, 34.0);
    let area = r(200.0, 200.0, 600.0, 420.0);
    let panel = |x: f32, y: f32| p(area.center().x - 168.0 + x, area.center().y - 86.0 + y);

    // The bar changes the kind of capture before and after an area is chosen.
    begin();
    hover(p(400.0, 300.0));
    shots.take("40-modes");
    select(area);
    shots.take("41-modes-editor");
    click(mode(194.0));
    shots.take("42-recording-options");
    // Move the area and put it back.
    drag(p(250.0, 230.0), p(300.0, 260.0));
    drag(p(300.0, 260.0), p(250.0, 230.0));
    // Move the panel by its edge. GIF is chosen at the new place, MP4 again after it.
    drag(panel(6.0, 90.0), panel(106.0, 60.0));
    let seen = shots.take("42-recording-panel-moved");
    let dot = |x: f32| {
        let c = panel(100.0 + 112.0 + x + 5.0, 80.0 - 30.0);
        seen.pixel(c.x as u32, c.y as u32)
    };
    assert_eq!(dot(0.0), [0x48, 0x65, 0xE9, 255], "MP4 is chosen at the new place");
    drag(panel(106.0, 60.0), panel(6.0, 90.0));
    click(mode(60.0));
    chord(&[VK_RETURN]);
    wait("editor to close", || overlay().is_none());
    wait("picture", || clipboard_image().is_some_and(|i| (i.w, i.h) == (600, 420)));

    // GIF, with clicks marked.
    begin();
    drag(mode(12.0), p(middle - 148.0 + 200.0, 34.0));
    shots.take("43-modes-moved");
    click(p(mode(194.0).x + 200.0, 34.0));
    select(area);
    click(panel(120.0, 80.0));
    click(panel(208.0, 80.0));
    hover(panel(168.0, 36.0));
    shots.take("44-recording-gif");
    // The arrow next to the mouse opens a menu with two entries.
    click(panel(307.0, 120.0));
    pump(300);
    shots.take("45-recording-menu");
    chord(&[VK_DOWN]);
    chord(&[VK_DOWN]);
    chord(&[VK_RETURN]);
    shots.take("46-recording-clicks");
    let old = recordings();
    let saved = |old: &[PathBuf]| recordings().into_iter().find(|f| !old.contains(f));
    click(panel(168.0, 36.0));
    wait("control bar", || control_bar().is_some());
    pump(600);
    click(p(300.0, 300.0));
    click(p(400.0, 300.0));
    let seen = shots.take("47-recording");
    let bar = control_bar().unwrap();
    // Time and three buttons, centered in the window.
    let time = g.text_width("0:00", ty(14.0).bold()).ceil() + 2.0;
    let stop = bar.center().x + (158.0 + time) / 2.0 - 26.0;
    if !is_wine() {
        let red = seen.pixel(stop as u32 - 12, bar.y as u32 + 36) == [0x2A, 0x37, 0xE5, 255];
        assert!(!red, "the control bar is visible to the capture");
    }
    let button = |i: f32| p(stop - 36.0 * i, bar.y + 36.0);
    // Another window that is always on top moves over the bar.
    let over = || unsafe { WindowFromPoint(POINT { x: stop as i32, y: bar.y as i32 + 36 }) };
    unsafe { SetWindowPos(stage, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) }.unwrap();
    wait("control bar to come back", || over() != stage);
    click(button(2.0));
    pump(800);
    shots.take("48-recording-paused");
    click(button(2.0));
    pump(400);
    click(button(0.0));
    wait("the file", || saved(&old).is_some());
    pump(300);
    shots.take("49-recording-saved");
    let file = saved(&old).unwrap();
    let data = std::fs::read(&file).unwrap();
    println!("{file:?}: {} bytes", data.len());
    std::fs::rename(&file, shots.0.join("50-recording.gif")).or_else(|_| std::fs::copy(&file, shots.0.join("50-recording.gif")).and_then(|_| std::fs::remove_file(&file))).unwrap();
    assert_eq!((&data[..6], data[6], data[8]), (&b"GIF89a"[..], (600 % 256) as u8, (420 % 256) as u8));
    assert!(unsafe { IsClipboardFormatAvailable(15) }.is_ok(), "the file can be pasted");

    // Discarding takes two clicks and leaves nothing.
    let old = recordings();
    begin();
    click(mode(194.0));
    select(area);
    chord(&[VK_RETURN]);
    wait("control bar", || control_bar().is_some());
    pump(500);
    click(button(1.0));
    shots.take("51-recording-discard");
    assert!(control_bar().is_some());
    click(button(1.0));
    wait("control bar to close", || control_bar().is_none());
    pump(500);
    assert!(saved(&old).is_none());

    // The shortcut ends a recording. Wine cannot write videos.
    if !is_wine() {
        begin();
        click(mode(194.0));
        select(area);
        click(panel(120.0, 80.0));
        shots.take("52-recording-mp4");
        chord(&[VK_RETURN]);
        wait("control bar", || control_bar().is_some());
        pump(2000);
        chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
        wait("the video", || saved(&old).is_some());
        pump(500);
        shots.take("53-recording-mp4-saved");
        let file = saved(&old).unwrap();
        println!("{file:?}: {} bytes", file.metadata().unwrap().len());
        std::fs::copy(&file, shots.0.join("54-recording.mp4")).unwrap();
        std::fs::remove_file(&file).unwrap();
    }
    sys::save_recording_options(&Default::default());
    sys::Settings::default().save();
    unsafe {
        let _ = DestroyWindow(stage);
    }
}

#[test]
#[ignore = "takes over mouse, keyboard and clipboard"]
fn whole_workflow() {
    let (_turn, screen, shots) = prepare();

    // The window being photographed.
    let g = Gfx::new().unwrap();
    sys::Settings::default().save();
    let (sx, sy, sw, sh) = (60, 50, 840, 480);
    PICTURE.with(|c| *c.borrow_mut() = Some(stage_picture(&g, sw, sh)));
    let stage = unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let wc = WNDCLASSW { lpfnWndProc: Some(stage_proc), hInstance: inst, lpszClassName: w!("Stage"), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_TOPMOST, w!("Stage"), w!("Stage"), WS_POPUP | WS_VISIBLE, sx, sy, sw as i32, sh as i32, None, None, Some(inst), None,
        )
        .unwrap()
    };
    pump(300);

    let app = App(Command::new(EXE).arg("--background").spawn().unwrap());
    wait("tray window", || unsafe { FindWindowW(w!("SnapClipMain"), None) }.is_ok());
    pump(400);
    println!("idle before use: {}", memory(&app.0));

    // 1. Select a region.
    let live = sys::capture(shots.1).unwrap();
    let t = Instant::now();
    chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
    wait("selection overlay", || overlay().is_some());
    println!("hotkey to overlay (incl. key delays): {} ms", t.elapsed().as_millis());
    assert_eq!(sys::rect_of(overlay().unwrap().1), screen);
    shots.take("01-frozen");
    let sel = r(90.0, 80.0, 770.0, 400.0);
    hover(p(sel.x, sel.y));
    mouse(MOUSEEVENTF_LEFTDOWN, p(sel.x, sel.y));
    mouse(MOUSE_EVENT_FLAGS(0), p(400.0, 300.0));
    mouse(MOUSE_EVENT_FLAGS(0), p(sel.right() - 1.0, sel.bottom() - 1.0));
    // Between the edges of the window and of the selection.
    let t = Instant::now();
    wait("the drag to be shown", || sys::capture(shots.1).unwrap().pixel(75, 65) != live.pixel(75, 65));
    println!("drag shown after {} ms", t.elapsed().as_millis());
    let dragging = shots.take("02-selecting");
    assert_eq!(dragging.pixel(200, 400), live.pixel(200, 400), "the selection is not darkened");
    // The magnifier shows the last selected pixel.
    let (x, y) = (sel.right() as u32 - 1, sel.bottom() as u32 - 1);
    assert_eq!(dragging.pixel(x + 21 + 84, y + 21 + 60), live.pixel(x, y), "magnified pixel");
    mouse(MOUSEEVENTF_LEFTUP, p(sel.right() - 1.0, sel.bottom() - 1.0));
    let bar = layout::toolbar(sel, screen, 798.0, 52.0);
    hover(tool(bar, 8));
    shots.take("03-editor");

    // 2. Annotate.
    click(tool(bar, 1));
    drag(p(120.0, 330.0), p(300.0, 420.0));
    click(tool(bar, 2));
    drag(p(330.0, 330.0), p(460.0, 420.0));
    click(tool(bar, 4));
    drag(p(500.0, 420.0), p(600.0, 330.0));
    click(tool(bar, 7));
    click(p(640.0, 380.0));
    type_text("你好 SnapClip");
    chord(&[VK_RETURN]);
    type_text("第二行x");
    chord(&[VK_BACK]);
    shots.take("04-typing");
    // Numbers: a click, a drag for an arrow, then the first one becomes 12.
    // While text is being typed, N is only a letter.
    click(tool(bar, 0));
    chord(&[VK_N]);
    click(p(200.0, 290.0));
    drag(p(260.0, 290.0), p(360.0, 300.0));
    pump(600); // Not the second half of a double click.
    click(p(200.0, 290.0));
    click(p(200.0, 290.0));
    chord(&[VK_1]);
    chord(&[VK_2]);
    shots.take("05-number");
    chord(&[VK_RETURN]);
    assert!(overlay().is_some(), "Enter only ends typing");
    click(tool(bar, 8));
    drag(p(215.0, 212.0), p(400.0, 212.0));
    hover(p(420.0, 260.0));
    let drawn = shots.take("05-annotated");
    assert_eq!(drawn.pixel(200, 278), [0x48, 0x65, 0xE9, 255], "number visible");
    assert_eq!(drawn.pixel(300, 212), [0, 0, 0, 255], "blackout visible");
    assert_eq!(drawn.pixel(200, 330), [0x48, 0x65, 0xE9, 255], "rectangle visible");

    // 3. Undo and redo by keyboard.
    chord(&[VK_CONTROL, VK_Z]);
    let undone = shots.take("06-undone");
    assert_ne!(undone.pixel(300, 212), [0, 0, 0, 255], "undo removes the blackout");
    chord(&[VK_CONTROL, VK_Y]);
    assert_eq!(shots.take("07-redone").pixel(300, 212), [0, 0, 0, 255], "redo brings it back");

    // 4. QR code: preview first, nothing opens by itself.
    click(tool(bar, 12));
    pump(1500);
    click(p(680.0, 200.0));
    shots.take("08-qr");

    // 5. OCR where the system supports it.
    click(tool(bar, 11));
    pump(4000);
    drag(p(135.0, 130.0), p(330.0, 130.0));
    shots.take("09-ocr");
    chord(&[VK_ESCAPE]);

    // 6. Confirm.
    chord(&[VK_RETURN]);
    wait("overlay to close", || overlay().is_none());
    wait("image on clipboard", || clipboard_image().is_some());
    let out = clipboard_image().unwrap();
    assert_eq!((out.w, out.h), (sel.w as u32, sel.h as u32));
    let at = |x: f32, y: f32| out.pixel((x - sel.x) as u32, (y - sel.y) as u32);
    assert_eq!(at(300.0, 212.0), [0, 0, 0, 255]);
    assert_eq!(at(200.0, 330.0), [0x48, 0x65, 0xE9, 255]);
    assert_eq!(at(200.0, 278.0), [0x48, 0x65, 0xE9, 255]);
    std::fs::write(shots.0.join("10-result.png"), out.to_png().unwrap()).unwrap();

    // 7. The window under the mouse is marked right away, and a click takes it.
    hover(p(480.0, 300.0));
    let live = sys::capture(shots.1).unwrap();
    chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
    wait("overlay", || overlay().is_some());
    let outline = |i: &Image| i.pixel(sx as u32, 300) == [0x48, 0x65, 0xE9, 255];
    wait("outline of the window", || outline(&sys::capture(shots.1).unwrap()));
    let marked = shots.take("11-window");
    assert_eq!(marked.pixel(200, 400), live.pixel(200, 400), "the window is not darkened");
    // The magnifier: 21 x 15 pixels, 8 times as large, 20 away from the mouse.
    let mid = |img: &Image| img.pixel(480 + 21 + 10 * 8 + 4, 300 + 21 + 7 * 8 + 4);
    assert_eq!(mid(&marked), live.pixel(480, 300), "magnified pixel");
    let corner = marked.pixel(480 + 21 + 4, 300 + 21 + 4);
    assert_eq!(corner, live.pixel(470, 293), "first magnified pixel");
    // Arrow keys move by one pixel, with Shift by ten.
    chord(&[VK_RIGHT]);
    chord(&[VK_SHIFT, VK_DOWN]);
    let mut c = POINT::default();
    unsafe { GetCursorPos(&mut c).unwrap() };
    assert_eq!((c.x, c.y), (481, 310));
    // At the lower right corner the magnifier moves to the other side.
    hover(p(screen.w - 2.0, screen.h - 2.0));
    shots.take("11-magnifier-corner");
    click(p(480.0, 300.0));
    chord(&[VK_RETURN]);
    wait("window shot", || clipboard_image().is_some_and(|i| (i.w, i.h) == (sw, sh)));
    let shot = clipboard_image().unwrap();
    assert!(shot == live.crop(sx as u32, sy as u32, sw, sh), "window shot differs from the window");

    // 8. Full screen, then cancel.
    chord(&[VK_MENU, VK_SHIFT, VK_A]);
    wait("overlay", || overlay().is_some());
    pump(200);
    let plain = shots.take("12-full-screen");

    // Highlights and the pen. Without room below, options go above the bar.
    let bar = layout::toolbar(screen, screen, 798.0, 52.0);
    let options = r(bar.center().x - 166.0, bar.y - 50.0, 332.0, 44.0);
    let option = |x: f32| p(options.x + 12.0 + x, options.center().y);
    let level = |img: &Image| img.pixel(500, 380)[1] as f32 / plain.pixel(500, 380)[1] as f32;
    click(tool(bar, 9));
    drag(p(120.0, 110.0), p(480.0, 270.0));
    drag(p(600.0, 120.0), p(800.0, 300.0));
    click(option(88.0));
    hover(p(1000.0, 700.0));
    let lit = shots.take("12-spots");
    assert!((level(&lit) - 0.25).abs() < 0.02, "veil: {}", level(&lit));
    assert_eq!(lit.pixel(300, 260), plain.pixel(300, 260), "highlighted area");
    assert_eq!(lit.pixel(700, 285), plain.pixel(700, 285), "highlighted circle");
    // Drag the slider from 75% to its left end: 10%.
    drag(option(156.0 + 8.0 + 75.0), option(150.0));
    hover(p(1000.0, 700.0));
    let faint = shots.take("12-spots-faint");
    assert!((level(&faint) - 0.9).abs() < 0.02, "veil: {}", level(&faint));
    chord(&[VK_CONTROL, VK_Z]);
    hover(p(1001.0, 700.0));
    assert!((level(&shots.take("12-spots-undone")) - 0.25).abs() < 0.02, "one undo step");
    click(tool(bar, 6));
    mouse(MOUSEEVENTF_LEFTDOWN, p(200.0, 440.0));
    for i in 0..=60 {
        let t = i as f32 / 60.0;
        mouse(MOUSE_EVENT_FLAGS(0), p(200.0 + 500.0 * t, 440.0 + 50.0 * (t * 18.0).sin()));
        pump(5);
    }
    mouse(MOUSEEVENTF_LEFTUP, p(700.0, 440.0));
    let inked = shots.take("12-pen");
    let ink = |i: &Image| i.bgra.chunks_exact(4).filter(|c| c[..3] == [0x48, 0x65, 0xE9]).count();
    assert!(ink(&inked) > ink(&lit) + 1500, "pen stroke visible");
    chord(&[VK_ESCAPE]);
    wait("cancel", || overlay().is_none());
    assert_eq!(clipboard_image().map(|i| i.w), Some(sw), "cancel keeps the clipboard");

    // 9. A second launch opens the panel of the running instance.
    assert!(Command::new(EXE).status().unwrap().success());
    wait("panel", || overlay().is_some());
    pump(300);
    let panel = sys::rect_of(overlay().unwrap().1);
    println!("panel {panel:?}");
    hover(p(panel.x + 100.0, panel.y + 95.0));
    shots.take("13-panel");

    // 10. Edit a history item: crop it and confirm.
    click(p(panel.x + 170.0, panel.y + 278.0));
    wait("history editor", || overlay().is_some_and(|o| sys::rect_of(o.1) == screen));
    pump(200);
    let z = ((screen.w * 0.86) / sw as f32).min((screen.h - 260.0) / sh as f32).min(1.0);
    let img = r(
        ((screen.w - sw as f32 * z) / 2.0).round(),
        ((screen.h - sh as f32 * z) / 2.0 - 30.0).max(12.0).round(),
        sw as f32 * z,
        sh as f32 * z,
    );
    let bar = layout::toolbar(img, screen, 798.0, 52.0);
    click(tool(bar, 10));
    drag(p(img.right(), img.bottom()), p(img.x + 400.0 * z, img.y + 300.0 * z));
    shots.take("14-history-crop");
    chord(&[VK_RETURN]);
    chord(&[VK_RETURN]);
    wait("cropped image", || clipboard_image().is_some_and(|i| i.w.abs_diff(400) <= 1 && i.h.abs_diff(300) <= 1));

    // 11. Long screenshot of a scrolling page, by hand and automatically.
    unsafe {
        let _ = ShowWindow(stage, SW_HIDE);
    }
    let (pw, ph, view) = (600u32, 5000u32, 420i32);
    PICTURE.with(|c| *c.borrow_mut() = Some(page_picture(&g, pw, ph)));
    let page = unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        let wc = WNDCLASSW { lpfnWndProc: Some(page_proc), hInstance: inst, lpszClassName: w!("Page"), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_TOPMOST, w!("Page"), w!("Page"), WS_POPUP | WS_VISIBLE, 60, 50, pw as i32, view, None, None, Some(inst), None,
        )
        .unwrap()
    };
    unsafe {
        let _ = SetForegroundWindow(page);
    }
    pump(300);
    let sel = r(60.0, 50.0, pw as f32, view as f32);
    let tall = PICTURE.with(|c| c.borrow().clone().unwrap());
    let begin = || {
        chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
        wait("overlay", || overlay().is_some());
        select(sel);
        chord(&[VK_L]);
        wait("long bar", || overlay().is_some_and(|o| sys::rect_of(o.1) != screen));
        pump(300);
    };
    begin();
    for _ in 0..5 {
        wheel(sel.center(), -2);
    }
    wheel(sel.center(), 3);
    // One jump past everything seen so far, then back until it connects.
    wheel(sel.center(), -5);
    shots.take("20-long-too-fast");
    wheel(sel.center(), 3);
    wheel(sel.center(), -3);
    shots.take("20-long-manual");
    chord(&[VK_RETURN]);
    wait("long image", || clipboard_image().is_some_and(|i| i.w == pw && i.h > view as u32));
    let out = clipboard_image().unwrap();
    std::fs::write(shots.0.join("21-long-result.png"), out.to_png().unwrap()).unwrap();
    assert_eq!(out.h, view as u32 + 1200);
    assert!(out == tall.crop(0, 0, pw, out.h), "manual long screenshot differs from the page");

    SCROLL.set(0);
    unsafe {
        let _ = InvalidateRect(Some(page), None, false);
    }
    pump(200);
    begin();
    // A click on the preview starts scrolling. Buttons are at the bottom.
    let bar = sys::rect_of(overlay().unwrap().1);
    let button = |i: f32| p(bar.x + 48.0 + 52.0 * i, bar.bottom() - 32.0);
    hover(p(bar.center().x, bar.bottom() - 80.0));
    shots.take("22-long-hover-preview");
    click(p(bar.center().x, bar.bottom() - 80.0));
    pump(3000);
    shots.take("22-long-auto");
    wait("auto scroll to reach the end", || SCROLL.get() == ph as i32 - view);
    pump(1500);
    chord(&[VK_RETURN]);
    wait("whole page", || clipboard_image().is_some_and(|i| i.h == ph));
    assert!(clipboard_image().unwrap() == tall, "automatic long screenshot differs from the page");
    begin();
    chord(&[VK_ESCAPE]);
    wait("long screenshot to be cancelled", || overlay().is_none());
    begin();
    click(button(1.0));
    wait("cancel button", || overlay().is_none());
    begin();
    wheel(sel.center(), 2);
    hover(button(0.0));
    shots.take("22-long-hover-edit");
    click(button(0.0));
    wait("long editor", || overlay().is_some_and(|o| sys::rect_of(o.1) == screen));
    shots.take("22-long-edit-button");
    assert!(clipboard_image().is_some_and(|i| i.h == ph), "editing keeps the clipboard");
    chord(&[VK_ESCAPE]);
    wait("editor to close", || overlay().is_none());

    // Full width: the preview moves above or below the area.
    chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
    wait("overlay", || overlay().is_some());
    let band = r(0.0, 50.0, screen.w, 420.0);
    select(band);
    chord(&[VK_L]);
    let t = Instant::now();
    wait("long preview", || overlay().is_some_and(|o| sys::rect_of(o.1) != screen));
    println!("long screenshot started after {} ms", t.elapsed().as_millis());
    pump(500);
    shots.take("22-long-full-width");
    let spot = sys::rect_of(overlay().unwrap().1);
    assert!(spot != screen && spot.intersect(band).is_none(), "{spot:?}");
    chord(&[VK_ESCAPE]);
    wait("cancel", || overlay().is_none());

    // Full screen: it floats over the area, unseen by the capture. Wine cannot
    // hide windows from captures, so there it stays away like on old Windows.
    chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
    wait("overlay", || overlay().is_some());
    select(screen);
    chord(&[VK_L]);
    wait("editor to close", || overlay().is_none_or(|o| sys::rect_of(o.1) != screen));
    pump(3000);
    if !is_wine() {
        let (_, b) = overlay().expect("preview over the area");
        let seen = sys::capture(b).unwrap();
        let accent = seen.bgra.chunks_exact(4).filter(|c| c[..3] == [0x48, 0x65, 0xE9]).count();
        // The frame of the area may pass through, the filled button must not.
        assert!(accent < 900, "preview is visible to the capture: {accent}");
        println!("preview excluded from capture ({accent} accent pixels)");
    }
    chord(&[VK_ESCAPE]);
    pump(500);
    assert!(overlay().is_none());

    // 12. Pin a region: same place, same pixels, clipboard untouched.
    chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
    wait("overlay", || overlay().is_some());
    select(r(100.0, 100.0, 300.0, 200.0));
    chord(&[VK_P]);
    wait("pin", || pin().is_some());
    let shown = sys::capture(RECT { left: 100, top: 100, right: 400, bottom: 300 }).unwrap();
    pump(200);
    let first = pin().unwrap().1;
    assert_eq!(first, r(99.0, 99.0, 302.0, 202.0));
    assert_eq!(clipboard_image().map(|i| i.h), Some(ph), "pinning keeps the clipboard");
    drag(p(200.0, 200.0), p(900.0, 400.0));
    assert_eq!(pin().unwrap().1, first.offset(700.0, 200.0));
    hover(p(20.0, 20.0));
    let moved = sys::capture(RECT { left: 800, top: 300, right: 1100, bottom: 500 }).unwrap();
    assert!(moved == shown, "pinned pixels differ");
    wheel(p(900.0, 400.0), 3);
    let big = pin().unwrap().1;
    assert!((big.w - 2.0 - 300.0 * 1.331).abs() < 2.0, "{big:?}");
    shots.take("23-pin-zoomed");
    chord(&[VK_CONTROL, VK_C]);
    wait("pin copied at full size", || clipboard_image().is_some_and(|i| (i.w, i.h) == (300, 200)));
    // The cross closes on release, unless the mouse has left it by then.
    let cross = p(big.x + 14.0, big.y + 14.0);
    drag(cross, big.center());
    assert_eq!(pin().unwrap().1, big, "dragging from the cross does nothing");
    hover(cross);
    shots.take("23-pin-close");
    click(cross);
    wait("pin to close", || pin().is_none());

    // 13. A tall history item opens at a readable size and scrolls.
    unsafe {
        let _ = DestroyWindow(page);
    }
    pump(1300);
    assert!(Command::new(EXE).status().unwrap().success());
    wait("panel", || overlay().is_some());
    pump(300);
    let panel = sys::rect_of(overlay().unwrap().1);
    shots.take("24-panel-with-long");
    // Third item: the pin and the one opened for editing are newer.
    click(p(panel.x + 170.0, panel.y + 278.0 + 188.0));
    wait("history editor", || overlay().is_some_and(|o| sys::rect_of(o.1) == screen));
    let at_top = shots.take("25-long-editor");
    wheel(screen.center(), -5);
    let below = shots.take("26-long-editor-scrolled");
    assert!(at_top != below, "the editor scrolls");
    chord(&[VK_ESCAPE]);
    wait("cancel", || overlay().is_none());
    // Escape closes a pin too.
    chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
    wait("overlay", || overlay().is_some());
    pump(300);
    select(r(100.0, 100.0, 300.0, 200.0));
    chord(&[VK_P]);
    wait("pin", || pin().is_some());
    pump(300);
    chord(&[VK_ESCAPE]);
    wait("pin to close by key", || pin().is_none());

    // 14. Settings.
    assert!(Command::new(EXE).status().unwrap().success());
    wait("panel", || overlay().is_some());
    pump(300);
    let panel = sys::rect_of(overlay().unwrap().1);
    shots.take("15-panel-after-edit");
    click(p(panel.x + 40.0, panel.bottom() - 26.0));
    wait("settings window", || overlay().is_some_and(|o| sys::rect_of(o.1).w > 600.0));
    let (prefs, _) = overlay().unwrap();
    let mut o = POINT::default();
    unsafe {
        let _ = ClientToScreen(prefs, &mut o);
    }
    let at = |x: f32, y: f32| p(o.x as f32 + x, o.y as f32 + y);
    click(at(620.0, 81.0));
    shots.take("16-settings-recording");
    chord(&[VK_CONTROL, VK_SHIFT, VK_8]);
    shots.take("17-settings-shortcuts");
    for on in [false, true] {
        click(at(640.0, 303.0));
        assert_eq!(sys::Settings::load().0.pause_in_games, on);
    }
    click(at(80.0, 175.0));
    shots.take("18-settings-general");
    click(at(80.0, 251.0));
    shots.take("19-settings-privacy");
    // Each language applies at once, in every pane, and is remembered.
    for (x, lang, name) in [(648.0, Lang::English, "en"), (577.0, Lang::Chinese, "zh")] {
        click(at(80.0, 175.0));
        click(at(x, 205.0));
        assert_eq!(sys::Settings::load().0.lang, lang);
        for (y, pane) in [(99.0, "shortcuts"), (137.0, "features"), (175.0, "general"), (213.0, "history"), (251.0, "privacy")] {
            click(at(80.0, y));
            hover(at(300.0, 540.0));
            shots.take(&format!("30-settings-{pane}-{name}"));
        }
    }
    click(at(80.0, 175.0));
    click(at(505.0, 205.0));
    assert_eq!(sys::Settings::load().0.lang, Lang::System);
    // Put the default shortcut back through the UI.
    click(at(630.0, 317.0));
    chord(&[VK_ESCAPE]);
    wait("settings to close", || overlay().is_none());
    assert_eq!(sys::Settings::load().0, sys::Settings::default());

    chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
    wait("restored shortcut", || overlay().is_some());
    pump(300);
    chord(&[VK_ESCAPE]);
    wait("cancel", || overlay().is_none());

    // Shortcuts pause for full-screen games, not for other full-screen programs.
    let own = |on: bool| unsafe {
        let ok = RegisterHotKey(None, 1, MOD_CONTROL | MOD_SHIFT, VK_A.0 as u32).is_ok();
        if ok {
            let _ = UnregisterHotKey(None, 1);
        }
        ok == on
    };
    let base = std::env::temp_dir().join("snapclip-e2e");
    let (plain, steam) = (base.join("Player"), base.join("steamapps\\common\\Game"));
    let entry = w!("System\\GameConfigStore\\Children\\snapclip-e2e");
    for (folder, listed, game) in [(&plain, false, false), (&plain, true, true), (&steam, false, true)] {
        if listed {
            let path = sys::wide(folder.join("program.exe").to_str().unwrap());
            let r = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER, entry, w!("MatchedExeFullPath"), REG_SZ.0, Some(path.as_ptr() as *const _), path.len() as u32 * 2,
                )
            };
            assert!(r.is_ok());
        }
        let program = fullscreen(folder);
        if game {
            wait("shortcut to be released", || own(true));
        } else {
            pump(6000);
            assert!(own(false), "still registered");
        }
        chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
        pump(1500);
        assert_eq!(overlay().is_some(), !game, "{folder:?} listed: {listed}");
        if !game {
            chord(&[VK_ESCAPE]);
            wait("cancel", || overlay().is_none());
        }
        drop(program);
        let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, entry) };
        // Trying to register it here could get in the way of the app.
        pump(6000);
        chord(&[VK_CONTROL, VK_SHIFT, VK_A]);
        wait("shortcut after the program", || overlay().is_some());
        pump(300);
        chord(&[VK_ESCAPE]);
        wait("cancel", || overlay().is_none());
    }
    let _ = std::fs::remove_dir_all(&base);
    pump(1000);
    println!("idle after use: {}", memory(&app.0));
    let before = cpu(&app.0);
    pump(5000);
    println!("CPU used during 5 s idle: {} ms", cpu(&app.0) - before);
    unsafe {
        let _ = DestroyWindow(stage);
    }
}

fn memory(c: &Child) -> String {
    use std::os::windows::io::AsRawHandle;
    let mut m = PROCESS_MEMORY_COUNTERS_EX::default();
    unsafe {
        let _ = GetProcessMemoryInfo(HANDLE(c.as_raw_handle()), &mut m as *mut _ as *mut _, size_of_val(&m) as u32);
    }
    let mb = |b: usize| b as f64 / 1048576.0;
    format!("private {:.1} MB, working set {:.1} MB", mb(m.PrivateUsage), mb(m.WorkingSetSize))
}

fn cpu(c: &Child) -> u64 {
    use std::os::windows::io::AsRawHandle;
    let mut t = [FILETIME::default(); 4];
    let [a, b, k, u] = &mut t;
    unsafe {
        let _ = GetProcessTimes(HANDLE(c.as_raw_handle()), a, b, k, u);
    }
    let ms = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) / 10_000;
    ms(k) + ms(u)
}
