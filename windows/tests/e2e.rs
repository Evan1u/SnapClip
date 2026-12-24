//! Drives the real SnapClip.exe with synthetic input and checks the clipboard.
//! It takes over mouse, keyboard and clipboard, so it only runs on request:
//!
//!     cargo test --test e2e -- --ignored --nocapture
//!
//! Screenshots of every step go to `target/e2e` (override: SNAPCLIP_E2E_DIR).
#![cfg(windows)]

use snapclip::core::editor::*;
use snapclip::core::geom::*;
use snapclip::core::image::Image;
use snapclip::core::layout;
use snapclip::win::gfx::Gfx;
use snapclip::win::sys;
use std::cell::RefCell;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::ProcessStatus::*;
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

fn overlay() -> Option<(HWND, RECT)> {
    let h = unsafe { FindWindowW(OVERLAY, None) }.ok()?;
    let mut rc = RECT::default();
    unsafe {
        GetWindowRect(h, &mut rc).ok()?;
        IsWindowVisible(h).as_bool().then_some((h, rc))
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

fn tool(bar: R, i: usize) -> P {
    p(bar.x + 10.0 + 42.0 * i as f32 + 19.0, bar.y + 28.0)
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

#[test]
#[ignore = "takes over mouse, keyboard and clipboard"]
fn whole_workflow() {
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
    let shots = Shots(dir, mon.rect);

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
    let t = Instant::now();
    chord(&[VK_MENU, VK_SHIFT, VK_4]);
    wait("selection overlay", || overlay().is_some());
    println!("hotkey to overlay (incl. key delays): {} ms", t.elapsed().as_millis());
    assert_eq!(sys::rect_of(overlay().unwrap().1), screen);
    shots.take("01-frozen");
    let sel = r(90.0, 80.0, 770.0, 400.0);
    hover(p(sel.x, sel.y));
    mouse(MOUSEEVENTF_LEFTDOWN, p(sel.x, sel.y));
    mouse(MOUSE_EVENT_FLAGS(0), p(400.0, 300.0));
    mouse(MOUSE_EVENT_FLAGS(0), p(sel.right(), sel.bottom()));
    shots.take("02-selecting");
    mouse(MOUSEEVENTF_LEFTUP, p(sel.right(), sel.bottom()));
    let bar = layout::toolbar(sel, screen, 599.0, 56.0);
    hover(tool(bar, 6));
    shots.take("03-editor");

    // 2. Annotate.
    click(tool(bar, 1));
    drag(p(120.0, 330.0), p(300.0, 420.0));
    click(tool(bar, 2));
    drag(p(330.0, 330.0), p(460.0, 420.0));
    click(tool(bar, 4));
    drag(p(500.0, 420.0), p(600.0, 330.0));
    click(tool(bar, 5));
    click(p(640.0, 380.0));
    type_text("你好 SnapClip");
    chord(&[VK_RETURN]);
    type_text("第二行x");
    chord(&[VK_BACK]);
    shots.take("04-typing");
    click(tool(bar, 6));
    drag(p(215.0, 212.0), p(400.0, 212.0));
    hover(p(420.0, 260.0));
    let drawn = shots.take("05-annotated");
    assert_eq!(drawn.pixel(300, 212), [0, 0, 0, 255], "blackout visible");
    assert_eq!(drawn.pixel(200, 330), [0x48, 0x65, 0xE9, 255], "rectangle visible");

    // 3. Undo and redo by keyboard.
    chord(&[VK_CONTROL, VK_Z]);
    let undone = shots.take("06-undone");
    assert_ne!(undone.pixel(300, 212), [0, 0, 0, 255], "undo removes the blackout");
    chord(&[VK_CONTROL, VK_Y]);
    assert_eq!(shots.take("07-redone").pixel(300, 212), [0, 0, 0, 255], "redo brings it back");

    // 4. QR code: preview first, nothing opens by itself.
    click(tool(bar, 9));
    pump(1500);
    click(p(680.0, 200.0));
    shots.take("08-qr");

    // 5. OCR where the system supports it.
    click(tool(bar, 8));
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
    std::fs::write(shots.0.join("10-result.png"), out.to_png().unwrap()).unwrap();

    // 7. Window mode.
    chord(&[VK_MENU, VK_SHIFT, VK_4]);
    wait("overlay", || overlay().is_some());
    chord(&[VK_SPACE]);
    hover(p(480.0, 300.0));
    shots.take("11-window-mode");
    click(p(480.0, 300.0));
    chord(&[VK_RETURN]);
    wait("window shot", || clipboard_image().is_some_and(|i| (i.w, i.h) == (sw, sh)));

    // 8. Full screen, then cancel.
    chord(&[VK_MENU, VK_SHIFT, VK_3]);
    wait("overlay", || overlay().is_some());
    pump(200);
    shots.take("12-full-screen");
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
    let bar = layout::toolbar(img, screen, 599.0, 56.0);
    click(tool(bar, 7));
    drag(p(img.right(), img.bottom()), p(img.x + 400.0 * z, img.y + 300.0 * z));
    shots.take("14-history-crop");
    chord(&[VK_RETURN]);
    chord(&[VK_RETURN]);
    wait("cropped image", || clipboard_image().is_some_and(|i| i.w.abs_diff(400) <= 1 && i.h.abs_diff(300) <= 1));

    // 11. Settings. The stage is topmost and would cover them.
    unsafe {
        let _ = ShowWindow(stage, SW_HIDE);
    }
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
    click(at(80.0, 137.0));
    shots.take("18-settings-general");
    click(at(80.0, 175.0));
    shots.take("19-settings-privacy");
    // Put the default shortcut back through the UI.
    click(at(80.0, 137.0));
    click(at(630.0, 255.0));
    chord(&[VK_ESCAPE]);
    wait("settings to close", || overlay().is_none());
    assert_eq!(sys::Settings::load().0, sys::Settings::default());

    chord(&[VK_MENU, VK_SHIFT, VK_4]);
    wait("restored shortcut", || overlay().is_some());
    pump(300);
    chord(&[VK_ESCAPE]);
    wait("cancel", || overlay().is_none());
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
