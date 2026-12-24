//! Win32 front end: tray icon, global shortcuts and window plumbing.
//!
//! All windows share one procedure and one `App` in a thread-local. Win32 can
//! call the procedure re-entrantly, so anything that spins its own message
//! loop (menus, dialogs) is queued in `Ctx::modal` and runs unborrowed.

pub mod gfx;
mod icons;
pub mod ocr;
mod overlay;
mod panel;
pub mod sys;

use crate::core::editor::{Color, Style};
use crate::core::history::*;
use crate::core::image::Image;
use crate::core::ocr::Word;
use crate::core::qr;
use gfx::Gfx;
use overlay::{Origin, Session};
use panel::{Panel, Prefs};
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use sys::Settings;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_EVENT: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_REPAINT: u32 = WM_APP + 3;
const WM_SHOW_PANEL: u32 = WM_APP + 4;
const MAIN_CLASS: PCWSTR = w!("SnapClipMain");
const WINDOW_CLASS: PCWSTR = w!("SnapClipWindow");
const THUMB: (u32, u32) = (336, 210);

/// Results sent back from worker threads.
enum Event {
    Encoded { origin: Origin, stamp: Stamp, png: std::result::Result<Vec<u8>, String>, dib: Vec<u8>, thumb: Image },
    Saved { result: std::result::Result<String, String>, in_editor: bool },
    ItemOcr { id: u64, revision: u32, result: std::result::Result<Vec<Word>, String> },
    EditOcr { gen: u64, result: std::result::Result<Vec<Word>, String> },
    EditQr { gen: u64, codes: Vec<qr::Code> },
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static MAIN: AtomicIsize = AtomicIsize::new(0);

fn post(e: Event) {
    EVENTS.lock().unwrap().push(e);
    let hwnd = HWND(MAIN.load(Ordering::Relaxed) as *mut _);
    let _ = unsafe { PostMessageW(Some(hwnd), WM_EVENT, WPARAM(0), LPARAM(0)) };
}

/// Work that runs a nested message loop.
enum Modal {
    TrayMenu,
    PickColor { owner: HWND, initial: Color },
}

/// What windows ask the application to do.
enum Cmd {
    Capture { full: bool },
    EndSession,
    Confirm,
    SaveEdit,
    EditOcr,
    EditQr,
    CopyText(String),
    OpenLink(String),
    Item(u64, ItemCmd),
    ClearHistory,
    ShowPrefs,
    Quit,
    SetHotkey { full: bool, key: crate::core::hotkey::Hotkey },
    SuspendHotkeys(bool),
    SetSound(bool),
    SetAutostart(bool),
    RestoreDefaults,
}

#[derive(Clone, Copy, PartialEq)]
enum ItemCmd {
    Copy,
    Edit,
    Ocr,
    Save,
}

/// Shared by every window.
struct Ctx {
    gfx: Gfx,
    main: HWND,
    style: Style,
    settings: Settings,
    dark: bool,
    status: (String, bool),
    hotkey_error: Option<String>,
    autostart: bool,
    /// Bumped to invalidate results of older OCR and QR requests.
    gen: u64,
    cmds: Vec<Cmd>,
    modal: Vec<Modal>,
}

struct App {
    cx: Ctx,
    history: History,
    session: Option<Session>,
    panel: Panel,
    prefs: Option<Prefs>,
    taskbar_created: u32,
    saving: bool,
    recognizing: bool,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

fn create_window(ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, rc: RECT, owner: Option<HWND>) -> Result<HWND> {
    unsafe {
        CreateWindowExW(
            ex,
            WINDOW_CLASS,
            w!("SnapClip"),
            style,
            rc.left,
            rc.top,
            rc.right - rc.left,
            rc.bottom - rc.top,
            owner,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )
    }
}

fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn set_cursor(id: Option<PCWSTR>) {
    unsafe {
        SetCursor(id.and_then(|id| LoadCursorW(None, id).ok()));
    }
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

pub fn run() {
    if let Err(e) = start() {
        let msg = sys::wide(&format!("SnapClip 无法启动：{}", e.message()));
        unsafe { MessageBoxW(None, PCWSTR(msg.as_ptr()), w!("SnapClip"), MB_ICONERROR) };
    }
}

fn start() -> Result<()> {
    let background = std::env::args().any(|a| a == "--background");
    unsafe {
        let _mutex = CreateMutexW(None, true, w!("Local\\SnapClip.SingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let (false, Ok(h)) = (background, FindWindowW(MAIN_CLASS, None)) {
                // Let the running instance take the foreground from us.
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(Some(h), WM_SHOW_PANEL, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;

        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        for class in [MAIN_CLASS, WINDOW_CLASS] {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wndproc),
                hInstance: inst,
                hIcon: LoadIconW(Some(inst), PCWSTR(1 as _)).unwrap_or_default(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassExW(&wc);
        }
        // A normal hidden window: message-only ones miss "TaskbarCreated".
        let main = CreateWindowExW(
            WINDOW_EX_STYLE(0), MAIN_CLASS, w!("SnapClip"), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst), None,
        )?;
        MAIN.store(main.0 as isize, Ordering::Relaxed);

        let (settings, first_run) = Settings::load();
        let mut app = App {
            cx: Ctx {
                gfx: Gfx::new()?,
                main,
                style: Style::default(),
                settings,
                dark: sys::dark_mode(),
                status: ("就绪".into(), false),
                hotkey_error: None,
                autostart: sys::autostart(),
                gen: 0,
                cmds: Vec::new(),
                modal: Vec::new(),
            },
            history: History::default(),
            session: None,
            panel: Panel::default(),
            prefs: None,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            saving: false,
            recognizing: false,
        };
        app.register_hotkeys();
        app.tray(NIM_ADD);
        if first_run {
            settings.save();
        }
        APP.with(|a| *a.borrow_mut() = Some(app));
        if !background {
            let _ = PostMessageW(Some(main), WM_SHOW_PANEL, WPARAM(0), LPARAM(0));
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|a| {
            if let Some(app) = a.borrow_mut().take() {
                app.tray(NIM_DELETE);
            }
        });
    }
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let handled = APP.with(|a| match a.try_borrow_mut() {
        Ok(mut a) => a.as_mut().and_then(|app| {
            let r = app.handle(hwnd, msg, w, l);
            app.run_commands();
            r
        }),
        Err(_) => {
            // Painting while busy: validate now, repaint once we are idle.
            if msg == WM_PAINT {
                let _ = unsafe { PostMessageW(Some(hwnd), WM_REPAINT, WPARAM(0), LPARAM(0)) };
            }
            None
        }
    });
    run_modal();
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, w, l) })
}

fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| {
        a.try_borrow_mut().ok().and_then(|mut a| {
            a.as_mut().map(|app| {
                let r = f(app);
                app.run_commands();
                r
            })
        })
    })
}

fn run_modal() {
    while let Some(m) = with_app(|a| a.cx.modal.pop()).flatten() {
        match m {
            Modal::TrayMenu => tray_menu(),
            Modal::PickColor { owner, initial } => {
                let (r, g, b) = initial.rgb();
                let mut custom = [COLORREF(0xFFFFFF); 16];
                let mut cc = CHOOSECOLORW {
                    lStructSize: size_of::<CHOOSECOLORW>() as u32,
                    hwndOwner: owner,
                    rgbResult: COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16),
                    lpCustColors: custom.as_mut_ptr(),
                    Flags: CC_FULLOPEN | CC_RGBINIT | CC_ANYCOLOR,
                    ..Default::default()
                };
                if unsafe { ChooseColorW(&mut cc) }.as_bool() {
                    let c = cc.rgbResult.0;
                    let color = Color((c & 255) << 16 | (c & 0xFF00) | (c >> 16 & 255));
                    with_app(|a| {
                        if let Some(s) = &mut a.session {
                            s.set_color(&mut a.cx, color);
                        }
                    });
                }
            }
        }
    }
}

fn tray_menu() {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let Some((main, region, screen)) =
            with_app(|a| (a.cx.main, a.cx.settings.region.display(), a.cx.settings.screen.display()))
        else {
            return;
        };
        let item = |id: usize, s: &str| {
            let s = sys::wide(s);
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(s.as_ptr()));
        };
        item(1, &format!("截取选区或窗口\t{region}"));
        item(2, &format!("截取主显示器\t{screen}"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        item(3, "设置…");
        item(4, "退出 SnapClip");
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Without this the menu would not close when clicking elsewhere.
        let _ = SetForegroundWindow(main);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, main, None);
        let _ = DestroyMenu(menu);
        with_app(|a| {
            a.cx.cmds.extend(match id.0 {
                1 => Some(Cmd::Capture { full: false }),
                2 => Some(Cmd::Capture { full: true }),
                3 => Some(Cmd::ShowPrefs),
                4 => Some(Cmd::Quit),
                _ => None,
            })
        });
    }
}

impl App {
    fn handle(&mut self, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if msg == WM_REPAINT {
            invalidate(hwnd);
            return Some(LRESULT(0));
        }
        if hwnd == self.cx.main {
            return self.handle_main(msg, w, l);
        }
        if let Some(s) = &mut self.session {
            if let Some(i) = s.monitor_of(hwnd) {
                return s.handle(&mut self.cx, i, msg, w, l);
            }
        }
        if self.panel.is(hwnd) {
            return self.panel.handle(&mut self.cx, &self.history, msg, w, l);
        }
        if let Some(p) = &mut self.prefs {
            if p.is(hwnd) {
                if msg == WM_CLOSE {
                    self.close_prefs();
                    return Some(LRESULT(0));
                }
                return p.handle(&mut self.cx, msg, w, l);
            }
        }
        None
    }

    fn handle_main(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_HOTKEY => self.cx.cmds.push(Cmd::Capture { full: w.0 == 2 }),
            WM_EVENT => {
                let events = std::mem::take(&mut *EVENTS.lock().unwrap());
                for e in events {
                    self.on_event(e);
                }
            }
            WM_TRAY => match l.0 as u32 & 0xFFFF {
                WM_LBUTTONUP => {
                    if self.session.is_none() {
                        self.cx.autostart = sys::autostart();
                        self.panel.toggle(&mut self.cx, &self.history);
                    }
                }
                WM_RBUTTONUP if self.session.is_none() => self.cx.modal.push(Modal::TrayMenu),
                _ => return None,
            },
            WM_SHOW_PANEL => {
                if self.session.is_none() {
                    self.panel.show(&mut self.cx, &self.history);
                }
            }
            WM_SETTINGCHANGE => {
                self.cx.dark = sys::dark_mode();
                self.refresh();
                return None;
            }
            // Frozen frames no longer match the screens.
            WM_DISPLAYCHANGE => {
                if self.session.is_some() {
                    self.end_session();
                    self.notify("显示器设置已变化，请重试。", true);
                }
            }
            WM_ENDSESSION => return None,
            m if m == self.taskbar_created => self.tray(NIM_ADD),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn run_commands(&mut self) {
        while !self.cx.cmds.is_empty() {
            for c in std::mem::take(&mut self.cx.cmds) {
                self.command(c);
            }
        }
    }

    fn command(&mut self, c: Cmd) {
        match c {
            Cmd::Capture { full } => self.capture(full),
            Cmd::EndSession => self.end_session(),
            Cmd::Confirm => self.confirm(),
            Cmd::SaveEdit => {
                if let Some((img, _, stamp)) = self.session.as_mut().and_then(|s| s.finish(&mut self.cx)) {
                    self.edit_status("正在保存…", false);
                    std::thread::spawn(move || {
                        let result = img.to_png().and_then(|png| save_to_desktop(&png, stamp));
                        post(Event::Saved { result, in_editor: true });
                    });
                }
            }
            Cmd::EditOcr => {
                if let Some((img, _, _)) = self.session.as_mut().and_then(|s| s.finish(&mut self.cx)) {
                    self.cx.gen += 1;
                    let gen = self.cx.gen;
                    self.edit_status("正在识别文字…", false);
                    std::thread::spawn(move || post(Event::EditOcr { gen, result: ocr::recognize(&img) }));
                }
            }
            Cmd::EditQr => {
                if let Some((img, _, _)) = self.session.as_mut().and_then(|s| s.finish(&mut self.cx)) {
                    self.cx.gen += 1;
                    let gen = self.cx.gen;
                    self.edit_status("正在识别二维码…", false);
                    std::thread::spawn(move || post(Event::EditQr { gen, codes: qr::detect(&img) }));
                }
            }
            Cmd::CopyText(text) => {
                let n = text.chars().count();
                match sys::copy_text(self.cx.main, &text) {
                    Ok(()) => self.edit_status(&format!("已复制 {n} 个字符"), false),
                    Err(_) => self.edit_status("无法把文字写入剪贴板。", true),
                }
            }
            Cmd::OpenLink(url) => {
                if qr::link_host(&url).is_some() && sys::open_url(url.trim()) {
                    self.end_session();
                } else {
                    self.edit_status("无法打开链接。", true);
                }
            }
            Cmd::Item(id, c) => self.item_command(id, c),
            Cmd::ClearHistory => {
                self.history.clear();
                self.set_status("历史已清空", false);
            }
            Cmd::ShowPrefs => {
                self.panel.hide();
                self.cx.autostart = sys::autostart();
                match &self.prefs {
                    Some(p) => p.focus(),
                    None => self.prefs = Prefs::open(&self.cx),
                }
            }
            Cmd::Quit => {
                self.end_session();
                self.unregister_hotkeys();
                unsafe { PostQuitMessage(0) };
            }
            Cmd::SetHotkey { full, key } => self.set_hotkey(full, key),
            Cmd::SuspendHotkeys(on) => {
                if on {
                    self.unregister_hotkeys();
                } else {
                    self.register_hotkeys();
                }
                self.refresh();
            }
            Cmd::SetSound(on) => {
                self.cx.settings.sound = on;
                self.cx.settings.save();
                if on {
                    sys::play_shutter();
                }
                self.refresh();
            }
            Cmd::SetAutostart(on) => {
                if !sys::set_autostart(on) {
                    self.set_status("无法修改登录启动设置。", true);
                }
                self.cx.autostart = sys::autostart();
                self.refresh();
            }
            Cmd::RestoreDefaults => {
                self.unregister_hotkeys();
                self.cx.settings = Settings::default();
                self.cx.settings.save();
                self.register_hotkeys();
                if self.cx.hotkey_error.is_none() {
                    self.set_status("已恢复默认设置", false);
                }
            }
        }
    }

    // MARK: capture

    fn capture(&mut self, full: bool) {
        if self.session.is_some() {
            return;
        }
        self.panel.hide_before_capture();
        match Session::start(&mut self.cx, full) {
            Some(s) => self.session = Some(s),
            None => self.notify("截图失败，请重试。", true),
        }
    }

    fn end_session(&mut self) {
        self.cx.gen += 1;
        // Dropping the session destroys its windows and frees all frames.
        self.session = None;
    }

    fn confirm(&mut self) {
        let Some(s) = &mut self.session else { return };
        let untouched = s.untouched_item();
        let Some((img, origin, stamp)) = s.finish(&mut self.cx) else { return };
        self.end_session();
        if let Some(id) = untouched {
            return self.item_command(id, ItemCmd::Copy);
        }
        std::thread::spawn(move || {
            let dib = sys::to_dib(&img);
            let thumb = img.thumbnail(THUMB.0, THUMB.1);
            post(Event::Encoded { origin, stamp, png: img.to_png(), dib, thumb });
        });
    }

    fn on_event(&mut self, e: Event) {
        match e {
            Event::Encoded { origin, stamp, png, dib, thumb } => {
                let png = match png {
                    Ok(p) => p,
                    Err(e) => return self.notify(&format!("无法生成截图：{e}"), true),
                };
                let copied = sys::copy_image(self.cx.main, &png, &dib);
                // Keep the shot even if copying failed, so it can be retried.
                let replaced = matches!(origin, Origin::Item(id) if self.history.replace(id, png.clone(), thumb.clone()));
                if !replaced {
                    self.history.insert(png, thumb, stamp);
                }
                match copied {
                    Ok(()) => {
                        if self.cx.settings.sound {
                            sys::play_shutter();
                        }
                        self.set_status("已复制截图", false);
                    }
                    Err(_) => self.notify("截图没能写入剪贴板，可在面板里点缩略图重试。", true),
                }
            }
            Event::Saved { result, in_editor } => {
                self.saving = false;
                let (msg, err) = match result {
                    Ok(name) => (format!("已保存到桌面：{name}"), false),
                    Err(e) => (format!("保存失败：{e}"), true),
                };
                if in_editor && self.session.is_some() {
                    self.edit_status(&msg, err);
                } else {
                    self.set_status(&msg, err);
                }
            }
            Event::ItemOcr { id, revision, result } => {
                self.recognizing = false;
                match result {
                    Ok(words) => {
                        let text = crate::core::ocr::join(&words);
                        // Results for evicted or edited items are discarded.
                        if self.history.set_ocr(id, revision, OcrState::Done(text.clone())) {
                            self.copy_ocr(&text);
                        }
                    }
                    Err(e) => {
                        if self.history.set_ocr(id, revision, OcrState::Failed(e.clone())) {
                            self.set_status(&e, true);
                        }
                    }
                }
                self.panel.relayout(&mut self.cx, &self.history);
            }
            Event::EditOcr { gen, result } if gen == self.cx.gen => {
                if let Some(s) = &mut self.session {
                    s.show_ocr(result);
                }
            }
            Event::EditQr { gen, codes } if gen == self.cx.gen => {
                if let Some(s) = &mut self.session {
                    s.show_qr(codes);
                }
            }
            _ => {}
        }
    }

    // MARK: history

    fn item_command(&mut self, id: u64, c: ItemCmd) {
        let Some(item) = self.history.get(id).cloned() else { return };
        match c {
            ItemCmd::Copy => {
                let done = Image::from_png(&item.png)
                    .is_ok_and(|img| sys::copy_image(self.cx.main, &item.png, &sys::to_dib(&img)).is_ok());
                self.set_status(if done { "已复制截图" } else { "无法写入剪贴板，请重试。" }, !done);
            }
            ItemCmd::Edit => {
                self.panel.hide_before_capture();
                self.session = Image::from_png(&item.png)
                    .ok()
                    .and_then(|img| Session::edit(&mut self.cx, img, id, item.captured_at));
                if self.session.is_none() {
                    self.notify("无法读取这张截图。", true);
                }
            }
            ItemCmd::Ocr => {
                if let OcrState::Done(text) = &item.ocr {
                    return self.copy_ocr(text);
                }
                if self.recognizing {
                    return;
                }
                self.recognizing = true;
                self.history.set_ocr(id, item.revision, OcrState::Working);
                self.set_status("正在识别文字…", false);
                std::thread::spawn(move || {
                    let result = Image::from_png(&item.png).and_then(|img| ocr::recognize(&img));
                    post(Event::ItemOcr { id, revision: item.revision, result });
                });
            }
            ItemCmd::Save => {
                if std::mem::replace(&mut self.saving, true) {
                    return;
                }
                std::thread::spawn(move || {
                    let result = save_to_desktop(&item.png, item.captured_at);
                    post(Event::Saved { result, in_editor: false });
                });
            }
        }
    }

    fn copy_ocr(&mut self, text: &str) {
        match sys::copy_text(self.cx.main, text) {
            Ok(()) => self.set_status(&format!("已复制 {} 个字符", text.chars().count()), false),
            Err(_) => self.set_status("无法把文字写入剪贴板。", true),
        }
    }

    // MARK: feedback

    fn set_status(&mut self, msg: &str, error: bool) {
        self.cx.status = (msg.to_string(), error);
        self.refresh();
    }

    fn edit_status(&mut self, msg: &str, error: bool) {
        match &mut self.session {
            Some(s) => s.set_status(msg, error),
            None => self.set_status(msg, error),
        }
    }

    /// Status plus a tray balloon, for problems while no window is open.
    fn notify(&mut self, msg: &str, error: bool) {
        self.set_status(msg, error);
        let mut d = self.tray_data();
        d.uFlags |= NIF_INFO;
        d.dwInfoFlags = if error { NIIF_WARNING } else { NIIF_INFO };
        copy_wide(&mut d.szInfoTitle, "SnapClip");
        copy_wide(&mut d.szInfo, msg);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    fn refresh(&mut self) {
        self.panel.relayout(&mut self.cx, &self.history);
        if let Some(p) = &self.prefs {
            p.redraw();
        }
    }

    fn close_prefs(&mut self) {
        if let Some(p) = self.prefs.take() {
            if p.recording() {
                self.register_hotkeys();
            }
        }
    }

    // MARK: tray

    fn tray_data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.cx.main,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            ..Default::default()
        };
        copy_wide(&mut d.szTip, &format!("SnapClip（{} 截图）", self.cx.settings.region.display()));
        unsafe {
            let size = GetSystemMetrics(SM_CXSMICON);
            if let Ok(inst) = GetModuleHandleW(None) {
                if let Ok(h) = LoadImageW(Some(inst.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED) {
                    d.hIcon = HICON(h.0);
                }
            }
        }
        d
    }

    fn tray(&self, action: NOTIFY_ICON_MESSAGE) {
        unsafe {
            let _ = Shell_NotifyIconW(action, &self.tray_data());
        }
    }

    // MARK: hotkeys

    fn unregister_hotkeys(&self) {
        unsafe {
            let _ = UnregisterHotKey(Some(self.cx.main), 1);
            let _ = UnregisterHotKey(Some(self.cx.main), 2);
        }
    }

    /// Registers both shortcuts; on conflict the other one still works.
    fn register_hotkeys(&mut self) {
        self.unregister_hotkeys();
        let s = self.cx.settings;
        let failed: Vec<String> = [(1, s.region), (2, s.screen)]
            .into_iter()
            .filter(|(id, k)| {
                let mods = HOT_KEY_MODIFIERS(k.mods) | MOD_NOREPEAT;
                unsafe { RegisterHotKey(Some(self.cx.main), *id, mods, k.vk).is_err() }
            })
            .map(|(_, k)| k.display())
            .collect();
        let was = self.cx.hotkey_error.take();
        if !failed.is_empty() {
            let msg = format!("快捷键 {} 已被其他程序占用，请换一组。", failed.join("、"));
            self.cx.status = (msg.clone(), true);
            self.cx.hotkey_error = Some(msg);
        } else if was.is_some() {
            self.cx.status = ("就绪".into(), false);
        }
    }

    fn set_hotkey(&mut self, full: bool, key: crate::core::hotkey::Hotkey) {
        let old = self.cx.settings;
        let slot = if full { &mut self.cx.settings.screen } else { &mut self.cx.settings.region };
        *slot = key;
        if self.cx.settings.region == self.cx.settings.screen {
            self.cx.settings = old;
            self.register_hotkeys();
            self.cx.hotkey_error = Some("两组快捷键不能相同。".into());
            return self.refresh();
        }
        self.register_hotkeys();
        if let Some(e) = self.cx.hotkey_error.clone() {
            // Go back to the combination that worked.
            self.cx.settings = old;
            self.register_hotkeys();
            self.cx.hotkey_error = Some(e);
        } else {
            self.cx.settings.save();
            self.tray(NIM_MODIFY);
            self.cx.status = (format!("快捷键已改为 {}", key.display()), false);
        }
        self.refresh();
    }
}

fn save_to_desktop(png: &[u8], stamp: Stamp) -> std::result::Result<String, String> {
    let dir = sys::desktop_dir().ok_or("找不到桌面文件夹")?;
    sys::save_png(&dir, png, stamp)
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (d, c) in dst[..n].iter_mut().zip(s.encode_utf16()) {
        *d = c;
    }
}
