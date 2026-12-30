//! Win32 front end: tray icon, global shortcuts and window plumbing.
//!
//! All windows share one procedure and one `App` in a thread-local. Win32 can
//! call the procedure re-entrantly, so anything that spins its own message
//! loop (menus, dialogs) is queued in `Ctx::modal` and runs unborrowed.

mod camera;
mod gallery;
pub mod gfx;
pub mod grab;
mod icons;
mod long;
pub mod media;
mod news;
pub mod ocr;
mod overlay;
mod panel;
mod pin;
mod record;
mod setup;
pub mod sheet;
pub mod sound;
pub mod sys;
pub mod tape;
pub mod update;

use crate::core::editor::{Color, Style};
use crate::core::features::Hidden;
use crate::core::history::*;
use crate::core::image::Image;
use crate::core::lang::{tr, Lang};
use crate::trf;
use crate::core::ocr::Word;
use crate::core::record::Options;
use crate::core::qr;
use gallery::Gallery;
use gfx::Gfx;
use long::Long;
use news::News;
use overlay::{Origin, Session};
use panel::{Panel, Prefs};
use record::Recorder;
use setup::Choice;
use pin::Pin;
use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use sys::Settings;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_EVENT: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_REPAINT: u32 = WM_APP + 3;
const WM_SHOW_PANEL: u32 = WM_APP + 4;
/// Another window came to the front.
const WM_FOREGROUND: u32 = WM_APP + 5;
/// Some games fill the screen only after coming to the front, so look again.
const GAME_TIMER: usize = 2;
const GAME_CHECK_MS: u32 = 5000;
const MAIN_CLASS: PCWSTR = w!("SnapClipMain");
const WINDOW_CLASS: PCWSTR = w!("SnapClipWindow");
/// Only registered during a long screenshot.
const HOTKEY_DONE: usize = 3;
const HOTKEY_CANCEL: usize = 4;
const THUMB: (u32, u32) = (336, 210);

/// Results sent back from worker threads.
enum Event {
    Encoded { origin: Origin, stamp: Stamp, then: Then, png: std::result::Result<Vec<u8>, String>, dib: Vec<u8>, thumb: Image },
    /// A picture of the history is ready for the clipboard.
    ItemCopied(std::result::Result<(Arc<Vec<u8>>, Vec<u8>), String>),
    /// The same picture in fewer bytes.
    Compacted { id: u64, revision: u32, png: Vec<u8> },
    PinCopied { pin: isize, png: std::result::Result<Vec<u8>, String>, dib: Vec<u8> },
    PinSaved { pin: isize, result: std::result::Result<String, String> },
    Saved { result: std::result::Result<String, String>, in_editor: bool },
    /// Thumbnails with the ids and revisions of their items.
    Thumbs(Vec<(u64, u32, Image)>),
    /// The history can go on in another folder.
    HistoryCopied(std::result::Result<Copies, MoveError>),
    ItemOcr { id: u64, revision: u32, result: std::result::Result<Vec<Word>, String> },
    EditOcr { gen: u64, result: std::result::Result<Vec<Word>, String> },
    EditQr { gen: u64, codes: Vec<qr::Code> },
    Update(update::Progress),
    CameraFailed(String),
    Recorded(std::result::Result<std::path::PathBuf, String>),
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
static MAIN: AtomicIsize = AtomicIsize::new(0);

fn post(e: Event) {
    EVENTS.lock().unwrap().push(e);
    let hwnd = HWND(MAIN.load(Ordering::Relaxed) as *mut _);
    let _ = unsafe { PostMessageW(Some(hwnd), WM_EVENT, WPARAM(0), LPARAM(0)) };
}

/// What happens to a finished picture besides joining the history.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Copy,
    /// Already pinned; the clipboard stays as it is.
    Pinned,
    Edit,
}

/// Work that runs a nested message loop.
enum Modal {
    TrayMenu,
    ClearHistory(HWND),
    /// Asks for the folder unless it is the default one.
    MoveHistory { owner: HWND, default: bool },
    PinMenu(HWND),
    PickColor { owner: HWND, initial: Color },
    RecordMenu { owner: HWND, choice: Choice, at: crate::core::geom::P },
}

/// What windows ask the application to do.
enum Cmd {
    Capture { full: bool },
    EndSession,
    Confirm,
    Pin,
    Long,
    LongDone,
    LongEdit,
    LongCancel,
    Record,
    RecordPause,
    RecordDone,
    RecordDiscard,
    RecordShow,
    RecordClose,
    PinCopy(HWND),
    PinSave(HWND),
    PinReset(HWND),
    PinClose(HWND),
    PinCloseAll,
    SaveEdit,
    EditOcr,
    EditQr,
    CopyText(String),
    /// A table as HTML and plain text, or as plain text alone.
    CopyTable { html: Option<String>, text: String, done: String },
    OpenLink(String),
    Item(u64, ItemCmd),
    /// From this window.
    AskToClear(HWND),
    MoveHistory { owner: HWND, default: bool },
    LoadThumbs(Vec<u64>),
    ShowLibrary,
    CloseLibrary,
    SetLimit(Limit),
    ShowPrefs,
    ShowNews,
    CloseNews,
    Quit,
    SetHotkey { full: bool, key: crate::core::hotkey::Hotkey },
    SuspendHotkeys(bool),
    SetSound(bool),
    SetAutostart(bool),
    SetAutoUpdate(bool),
    SetPauseInGames(bool),
    SetLang(Lang),
    SetHidden(Hidden),
    CheckUpdate,
    InstallUpdate,
    RestoreDefaults,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum ItemCmd {
    Copy,
    Pin,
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
    /// Options of the next recording.
    record: Options,
    dark: bool,
    status: (String, bool),
    hotkey_error: Option<String>,
    autostart: bool,
    /// How many screenshots are kept, and the bytes they take.
    stored: (usize, u64),
    place: Place,
    update: update::Updater,
    /// Bumped to invalidate results of older OCR and QR requests.
    gen: u64,
    cmds: Vec<Cmd>,
    modal: Vec<Modal>,
}

/// Where the history is, for the settings.
#[derive(Default)]
struct Place {
    path: String,
    /// Not the default folder.
    chosen: bool,
    lost: bool,
    /// The pictures are being copied to another folder.
    moving: bool,
}

struct App {
    cx: Ctx,
    history: History,
    session: Option<Session>,
    long: Option<Long>,
    recorder: Option<Recorder>,
    pins: Vec<Pin>,
    panel: Panel,
    prefs: Option<Prefs>,
    news: Option<News>,
    gallery: Option<Gallery>,
    /// Thumbnails are being read.
    loading: bool,
    /// The history is being copied to another folder.
    moving: bool,
    /// It moved while thumbnails were being read.
    moved: bool,
    /// What is new has yet to be told.
    news_due: bool,
    /// The tray icon while a new version is waiting.
    icon_with_dot: Option<HICON>,
    taskbar_created: u32,
    /// A full-screen game is in front, so the shortcuts are released.
    in_game: bool,
    saving: bool,
    recognizing: bool,
    /// Confirmed shots that have not reached the history yet.
    encoding: usize,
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
    sys::apply_language(Settings::load().0.lang);
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = update::startup(&args) {
        std::process::exit(code);
    }
    if let Err(e) = start() {
        let msg = sys::wide(&trf!("SnapClip 无法启动：{}", "SnapClip couldn't start: {}", e.message()));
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
                record: sys::load_recording(),
                dark: sys::dark_mode(),
                status: (tr("就绪", "Ready").into(), false),
                hotkey_error: None,
                autostart: sys::autostart(),
                stored: (0, 0),
                place: Place::default(),
                update: Default::default(),
                gen: 0,
                cmds: Vec::new(),
                modal: Vec::new(),
            },
            history: History::open(sys::history_folder(), settings.limit),
            session: None,
            long: None,
            recorder: None,
            pins: Vec::new(),
            panel: Panel::default(),
            prefs: None,
            news: None,
            gallery: None,
            loading: false,
            moving: false,
            moved: false,
            news_due: crate::core::news::is_due(sys::last_version().as_deref(), first_run),
            icon_with_dot: None,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            in_game: settings.pause_in_games && sys::game_in_front(),
            saving: false,
            recognizing: false,
            encoding: 0,
        };
        app.register_hotkeys();
        app.tray(NIM_ADD);
        // A silent failure here would look like a broken program.
        if let Some(e) = app.cx.hotkey_error.clone() {
            app.notify(&e, true);
        }
        SetTimer(Some(main), GAME_TIMER, GAME_CHECK_MS, None);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        app.start_updates();
        if first_run {
            settings.save();
        }
        if !app.news_due {
            sys::save_last_version(update::VERSION);
        }
        app.tell_news();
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
            if let Some(mut app) = a.borrow_mut().take() {
                app.tray(NIM_DELETE);
            }
        });
    }
    Ok(())
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    let main = HWND(MAIN.load(Ordering::Relaxed) as *mut _);
    let _ = unsafe { PostMessageW(Some(main), WM_FOREGROUND, WPARAM(0), LPARAM(0)) };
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
            Modal::ClearHistory(owner) => clear_history(owner),
            Modal::MoveHistory { owner, default } => move_history(owner, default),
            Modal::RecordMenu { owner, choice, at } => record_menu(owner, choice, at),
            Modal::PinMenu(hwnd) => pin_menu(hwnd),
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

/// The files are gone for good, so it asks first.
fn clear_history(owner: HWND) {
    let Some((count, lost)) = with_app(|a| {
        a.history.sync();
        (a.history.items.len(), a.history.is_lost())
    }) else {
        return;
    };
    let title = tr("清空历史截图", "Clear History");
    if lost {
        let text = tr("现在找不到截图的保存位置，没法清空。请接上硬盘后再试。", "The folder with the screenshots can't be found, so they can't be deleted. Connect the drive and try again.");
        ask(owner, title, text, MB_OK);
        return;
    }
    if count == 0 {
        return;
    }
    let text = trf!("要删除全部 {count} 张历史截图吗？删除后无法恢复。", "Delete all screenshots in the history ({count})? This can't be undone.");
    if ask(owner, title, &text, MB_OKCANCEL) {
        with_app(|a| {
            a.history.clear();
            a.set_status(tr("历史已清空", "History cleared"), false);
        });
    }
}

/// A warning. Cancel is the default if there is a choice.
fn ask(owner: HWND, title: &str, text: &str, buttons: MESSAGEBOX_STYLE) -> bool {
    let flags = buttons | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST | if buttons == MB_OKCANCEL { MB_DEFBUTTON2 } else { MB_DEFBUTTON1 };
    unsafe { MessageBoxW(Some(owner), &HSTRING::from(text), &HSTRING::from(title), flags) == IDOK }
}

fn move_history(owner: HWND, default: bool) {
    let Some((now, moving)) = with_app(|a| {
        a.history.sync();
        (a.history.folder().cloned(), a.moving)
    }) else {
        return;
    };
    let (Some(now), false) = (now, moving) else { return };
    let title = tr("截图仓库的保存位置", "Screenshot Library Location");
    let own = sys::history_dir();
    let to = if default {
        own.clone()
    } else {
        sys::pick_folder(owner, title, &now.path).map(|p| if p == now.path { p } else { place_in(&p) })
    };
    let Some(path) = to.filter(|p| *p != now.path) else { return };
    let chosen = own.as_ref() != Some(&path);
    if let Some(service) = cloud_service(&path).filter(|_| chosen) {
        let text = trf!(
            "这个文件夹看起来会被 {service} 同步。截图没有加密，会随它上传。\n\n仍然存到这里吗？\n{}",
            "{service} seems to sync this folder. The screenshots are not encrypted and would be uploaded.\n\nKeep them here anyway?\n{}",
            path.display()
        );
        if !ask(owner, title, &text, MB_OKCANCEL) {
            return;
        }
    }
    // The drive may have come back while the user was choosing.
    let lost = with_app(|a| {
        a.history.sync();
        a.history.is_lost()
    });
    if lost == Some(true) {
        let text = trf!(
            "现在找不到原来的位置，里面的截图没法一起搬走，会留在那里。\n{}\n\n仍然换到新位置吗？",
            "The current folder can't be found, so the screenshots in it can't move along and stay there.\n{}\n\nChange the location anyway?",
            now.path.display()
        );
        if !ask(owner, title, &text, MB_OKCANCEL) {
            return;
        }
    }
    with_app(|a| a.copy_history(HistoryFolder { path, chosen }));
}

fn tray_menu() {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let Some((main, region, screen, pins, update)) = with_app(|a| {
            let update = a.cx.update.found.as_ref().map(|r| r.version.clone());
            (a.cx.main, a.cx.settings.region.display(), a.cx.settings.screen.display(), a.pins.len(), update)
        }) else {
            return;
        };
        let item = |id: usize, s: &str| {
            let s = sys::wide(s);
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(s.as_ptr()));
        };
        let recording = with_app(|a| a.recorder.as_ref().filter(|r| r.busy()).map(|r| (r.menu_title(), r.paused()))).flatten();
        if let Some((title, paused)) = &recording {
            let title = sys::wide(title);
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(title.as_ptr()));
            item(11, if *paused { tr("继续录屏", "Resume Recording") } else { tr("暂停录屏", "Pause Recording") });
            item(12, tr("结束并保存录屏", "Stop and Save Recording"));
        } else {
            if let Some(v) = update {
                item(6, &trf!("● 有新版本 {v}，点此更新", "● Version {v} Is Available, Update Now"));
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            }
            item(1, &trf!("截取选区或窗口\t{region}", "Capture Region or Window\t{region}"));
            item(2, &trf!("截取主显示器\t{screen}", "Capture Main Display\t{screen}"));
            if pins > 0 {
                item(5, &trf!("关闭全部贴图（{pins}）", "Close All Pins ({pins})"));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        }
        item(3, tr("设置…", "Settings…"));
        item(4, tr("退出 SnapClip", "Quit SnapClip"));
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
                5 => Some(Cmd::PinCloseAll),
                6 => Some(Cmd::InstallUpdate),
                11 => Some(Cmd::RecordPause),
                12 => Some(Cmd::RecordDone),
                _ => None,
            })
        });
    }
}

/// Devices or mouse options, below the arrow that was clicked.
fn record_menu(owner: HWND, choice: Choice, at: crate::core::geom::P) {
    let Some(options) = with_app(|a| a.cx.record.clone()) else { return };
    let (devices, chosen, on) = match choice {
        Choice::Mic => (sound::microphones(), &options.mic_id, options.mic),
        Choice::Camera => (media::cameras(), &options.camera_id, options.camera),
        Choice::Mouse => (Vec::new(), &options.mic_id, false),
    };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let item = |id: usize, s: &str, on: bool| {
            let flags = if id == 0 { MF_GRAYED } else { MF_STRING } | if on { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, flags, id, &HSTRING::from(s));
        };
        let known = devices.iter().any(|d| d.0 == *chosen);
        match choice {
            Choice::Mouse => {
                item(1, tr("录下鼠标指针", "Record the Pointer"), options.pointer);
                item(2, tr("标出鼠标点击", "Highlight Clicks"), options.clicks);
            }
            _ if devices.is_empty() => {
                item(0, if choice == Choice::Mic { tr("没有找到麦克风", "No microphone found") } else { tr("没有找到摄像头", "No camera found") }, false)
            }
            _ => {
                if choice == Choice::Mic {
                    item(1, tr("系统默认", "System Default"), on && !known);
                }
                for (i, (id, name)) in devices.iter().enumerate() {
                    // Without a choice the first camera is used.
                    let used = id == chosen || choice == Choice::Camera && !known && i == 0;
                    item(i + 2, name, on && used);
                }
            }
        }
        let mut pt = POINT { x: at.x as i32, y: at.y as i32 };
        let _ = ClientToScreen(owner, &mut pt);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD, pt.x, pt.y, None, owner, None).0 as usize;
        let _ = DestroyMenu(menu);
        if id == 0 {
            return;
        }
        with_app(|a| {
            let o = &mut a.cx.record;
            let device = id.checked_sub(2).and_then(|i| devices.get(i)).map(|d| d.0.clone()).unwrap_or_default();
            match choice {
                Choice::Mouse if id == 1 => o.pointer = !o.pointer,
                Choice::Mouse => o.clicks = !o.clicks,
                Choice::Mic => (o.mic, o.mic_id) = (true, device),
                Choice::Camera => o.camera_id = device,
            }
            if let Some(s) = &mut a.session {
                if choice == Choice::Camera {
                    s.set_camera(&mut a.cx);
                }
                s.redraw();
            }
        });
    }
}

fn pin_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let item = |id: usize, s: &str| {
            let _ = AppendMenuW(menu, if id == 0 { MF_SEPARATOR } else { MF_STRING }, id, &HSTRING::from(s));
        };
        item(1, tr("复制\tCtrl+C", "Copy\tCtrl+C"));
        item(2, tr("保存到桌面\tCtrl+S", "Save to Desktop\tCtrl+S"));
        item(3, tr("恢复原始大小", "Original Size"));
        item(0, "");
        item(4, tr("关闭\tEsc", "Close\tEsc"));
        item(5, tr("关闭全部贴图", "Close All Pins"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        with_app(|a| {
            a.cx.cmds.extend(match id.0 {
                1 => Some(Cmd::PinCopy(hwnd)),
                2 => Some(Cmd::PinSave(hwnd)),
                3 => Some(Cmd::PinReset(hwnd)),
                4 => Some(Cmd::PinClose(hwnd)),
                5 => Some(Cmd::PinCloseAll),
                _ => None,
            })
        });
    }
}

impl App {
    fn handle(&mut self, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if msg == WM_REPAINT {
            if let Some(b) = self.recorder.as_ref().and_then(|r| r.bubble.as_ref()).filter(|b| b.hwnd == hwnd) {
                b.show();
                return Some(LRESULT(0));
            }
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
        if let Some(s) = self.long.as_mut().filter(|s| s.is(hwnd)) {
            return s.handle(&mut self.cx, hwnd, msg, w, l);
        }
        if let Some(r) = self.recorder.as_mut().filter(|r| r.is(hwnd)) {
            return r.handle(&mut self.cx, hwnd, msg, w, l);
        }
        if let Some(pin) = self.pins.iter_mut().find(|p| p.hwnd == hwnd) {
            return pin.handle(&mut self.cx, msg, w, l);
        }
        if self.panel.is(hwnd) {
            return self.panel.handle(&mut self.cx, &self.history, msg, w, l);
        }
        if let Some(g) = self.gallery.as_mut().filter(|g| g.is(hwnd)) {
            return g.handle(&mut self.cx, &self.history, msg, w, l);
        }
        if let Some(n) = self.news.as_mut().filter(|n| n.is(hwnd)) {
            return n.handle(&mut self.cx, msg, w, l);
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
            WM_HOTKEY => self.cx.cmds.push(match w.0 {
                HOTKEY_DONE => Cmd::LongDone,
                HOTKEY_CANCEL => Cmd::LongCancel,
                n => Cmd::Capture { full: n == 2 },
            }),
            WM_EVENT => {
                let events = std::mem::take(&mut *EVENTS.lock().unwrap());
                for e in events {
                    self.on_event(e);
                }
            }
            WM_TRAY => match l.0 as u32 & 0xFFFF {
                WM_LBUTTONUP => {
                    if !self.capturing() {
                        self.cx.autostart = sys::autostart();
                        self.history.sync();
                        self.panel.toggle(&mut self.cx, &self.history);
                    }
                }
                WM_RBUTTONUP if !self.capturing() || self.recording() => self.cx.modal.push(Modal::TrayMenu),
                _ => return None,
            },
            WM_SHOW_PANEL => {
                if !self.capturing() {
                    self.history.sync();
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
                if self.recording() {
                    self.cx.cmds.push(Cmd::RecordDone);
                } else if self.capturing() {
                    self.end_session();
                    self.end_long();
                    self.notify(tr("显示器设置已变化，请重试。", "The display setup changed. Try again."), true);
                }
            }
            WM_FOREGROUND => self.check_game(),
            WM_TIMER if w.0 == GAME_TIMER => {
                self.check_game();
                self.tell_news();
            }
            WM_TIMER => self.update_timer(),
            WM_ENDSESSION => {
                if w.0 != 0 {
                    self.finish_recording_now();
                }
                return None;
            }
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
            Cmd::Pin => self.pin_session(),
            Cmd::Long => self.start_long(),
            Cmd::LongCancel => self.end_long(),
            Cmd::LongDone | Cmd::LongEdit => {
                if let Some(long) = self.long.take() {
                    self.release_long_keys();
                    let (img, stamp) = long.finish();
                    let then = if matches!(c, Cmd::LongEdit) { Then::Edit } else { Then::Copy };
                    self.keep(img, Origin::New, stamp, then);
                }
            }
            Cmd::Record => self.start_recording(),
            Cmd::RecordPause => {
                if let Some(r) = &mut self.recorder {
                    r.toggle_pause(&self.cx);
                }
            }
            Cmd::RecordDone => {
                if let Some(r) = &mut self.recorder {
                    r.finish(&self.cx);
                }
            }
            Cmd::RecordDiscard => {
                if let Some(r) = self.recorder.take() {
                    r.discard();
                }
                self.set_status(tr("已放弃录屏", "Recording discarded"), false);
            }
            Cmd::RecordShow => {
                if let Some(record::State::Saved(path)) = self.recorder.take().map(Recorder::into_state) {
                    sys::show_in_folder(&path);
                }
            }
            Cmd::RecordClose => self.recorder = None,
            Cmd::PinCopy(h) => {
                if let Some(pin) = self.pins.iter().find(|p| p.hwnd == h) {
                    let (img, pin) = (pin.img.clone(), h.0 as isize);
                    std::thread::spawn(move || post(Event::PinCopied { pin, png: img.to_png(), dib: sys::to_dib(&img) }));
                }
            }
            Cmd::PinSave(h) => {
                if let Some(pin) = self.pins.iter().find(|p| p.hwnd == h) {
                    let (img, stamp, pin) = (pin.img.clone(), pin.stamp, h.0 as isize);
                    std::thread::spawn(move || {
                        let result = img.to_png().and_then(|png| save_to_desktop(&png, stamp));
                        post(Event::PinSaved { pin, result });
                    });
                }
            }
            Cmd::PinReset(h) => self.pins.iter_mut().filter(|p| p.hwnd == h).for_each(Pin::reset),
            Cmd::PinClose(h) => self.pins.retain(|p| p.hwnd != h),
            Cmd::PinCloseAll => self.pins.clear(),
            Cmd::SaveEdit => {
                // A second click would write the same picture again.
                if self.saving {
                    return;
                }
                if let Some((img, _, stamp)) = self.session.as_mut().and_then(|s| s.finish(&mut self.cx)) {
                    self.saving = true;
                    self.edit_status(tr("正在保存…", "Saving…"), false);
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
                    self.edit_status(tr("正在识别文字…", "Recognizing text…"), false);
                    std::thread::spawn(move || post(Event::EditOcr { gen, result: ocr::recognize(&img) }));
                }
            }
            Cmd::EditQr => {
                if let Some((img, _, _)) = self.session.as_mut().and_then(|s| s.finish(&mut self.cx)) {
                    self.cx.gen += 1;
                    let gen = self.cx.gen;
                    self.edit_status(tr("正在识别二维码…", "Scanning for QR codes…"), false);
                    std::thread::spawn(move || post(Event::EditQr { gen, codes: qr::detect(&img) }));
                }
            }
            Cmd::CopyText(text) => {
                let n = text.chars().count();
                match sys::copy_text(self.cx.main, &text) {
                    Ok(()) => self.edit_status(&trf!("已复制 {n} 个字符", "Characters copied: {n}"), false),
                    Err(_) => self.edit_status(tr("无法把文字写入剪贴板。", "Couldn't copy the text to the clipboard."), true),
                }
            }
            Cmd::CopyTable { html, text, done } => {
                let copied = match &html {
                    Some(html) => sys::copy_table(self.cx.main, html, &text),
                    None => sys::copy_text(self.cx.main, &text),
                };
                match copied {
                    Ok(()) => self.edit_status(&done, false),
                    Err(_) => self.edit_status(tr("无法把表格写入剪贴板。", "Couldn't copy the table to the clipboard."), true),
                }
            }
            Cmd::OpenLink(url) => {
                if qr::link_host(&url).is_some() && sys::open_url(url.trim()) {
                    self.end_session();
                } else {
                    self.edit_status(tr("无法打开链接。", "Couldn't open the link."), true);
                }
            }
            Cmd::Item(id, c) => self.item_command(id, c),
            Cmd::AskToClear(owner) => self.cx.modal.push(Modal::ClearHistory(owner)),
            Cmd::MoveHistory { owner, default } => self.cx.modal.push(Modal::MoveHistory { owner, default }),
            Cmd::LoadThumbs(ids) => self.load_thumbs(&ids),
            Cmd::ShowLibrary => {
                self.panel.hide();
                self.history.sync();
                match &self.gallery {
                    Some(g) => g.focus(),
                    None => self.gallery = Gallery::open(&self.cx),
                }
                self.refresh();
            }
            Cmd::CloseLibrary => self.gallery = None,
            Cmd::SetLimit(limit) => {
                self.cx.settings.limit = limit;
                self.cx.settings.save();
                self.history.limit = limit;
                self.refresh();
            }
            Cmd::ShowPrefs => {
                self.panel.hide();
                self.cx.autostart = sys::autostart();
                self.history.sync();
                match &self.prefs {
                    Some(p) => p.focus(),
                    None => self.prefs = Prefs::open(&self.cx),
                }
                self.refresh();
            }
            Cmd::ShowNews => match &self.news {
                Some(n) => n.focus(),
                None => self.news = News::open(&self.cx, true),
            },
            Cmd::CloseNews => self.news = None,
            Cmd::Quit => {
                self.end_session();
                self.end_long();
                self.finish_recording_now();
                self.pins.clear();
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
                    self.set_status(tr("无法修改登录启动设置。", "Couldn't change the launch at login setting."), true);
                }
                self.cx.autostart = sys::autostart();
                self.refresh();
            }
            Cmd::SetPauseInGames(on) => {
                self.cx.settings.pause_in_games = on;
                self.cx.settings.save();
                self.check_game();
                self.refresh();
            }
            Cmd::SetAutoUpdate(on) => self.set_auto_update(on),
            Cmd::SetLang(lang) => {
                self.cx.settings.lang = lang;
                self.cx.settings.save();
                sys::apply_language(lang);
                self.tray(NIM_MODIFY);
                if let Some(p) = &self.prefs {
                    p.set_title();
                }
                self.cx.status = (tr("就绪", "Ready").into(), false);
                // Reports a taken shortcut again, now in the new language.
                self.register_hotkeys();
                self.refresh();
            }
            Cmd::SetHidden(hidden) => {
                self.cx.settings.hidden = hidden;
                self.cx.settings.save();
                self.refresh();
            }
            Cmd::CheckUpdate => self.check_update(),
            Cmd::InstallUpdate => self.install_update(),
            Cmd::RestoreDefaults => {
                self.unregister_hotkeys();
                self.cx.settings = Settings {
                    auto_update: self.cx.settings.auto_update,
                    pause_in_games: self.cx.settings.pause_in_games,
                    lang: self.cx.settings.lang,
                    hidden: self.cx.settings.hidden,
                    limit: self.cx.settings.limit,
                    ..Settings::default()
                };
                self.cx.settings.save();
                self.register_hotkeys();
                if self.cx.hotkey_error.is_none() {
                    self.set_status(tr("已恢复默认设置", "Default settings restored"), false);
                }
            }
        }
    }

    // MARK: capture

    /// A selection, an editor or a long screenshot is open.
    fn capturing(&self) -> bool {
        self.session.is_some() || self.long.is_some() || self.recording()
    }

    fn recording(&self) -> bool {
        self.recorder.as_ref().is_some_and(Recorder::busy)
    }

    fn capture(&mut self, full: bool) {
        // The same shortcut ends a recording.
        if self.recording() {
            return self.cx.cmds.push(Cmd::RecordDone);
        }
        if self.capturing() {
            return;
        }
        // The message about the last recording must not be in the picture.
        self.recorder = None;
        self.panel.hide_before_capture();
        match Session::start(&mut self.cx, full) {
            Some(s) => self.session = Some(s),
            None => self.notify(tr("截图失败，请重试。", "The screenshot failed. Try again."), true),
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
        self.keep(img, origin, stamp, Then::Copy);
    }

    /// Adds a finished picture to the history, encoding it in the background.
    fn keep(&mut self, img: Image, origin: Origin, stamp: Stamp, then: Then) {
        self.encoding += 1;
        std::thread::spawn(move || {
            let (png, dib, thumb) = std::thread::scope(|s| {
                let png = s.spawn(|| img.to_png());
                let dib = if then == Then::Copy { sys::to_dib(&img) } else { Vec::new() };
                let thumb = img.preview(THUMB.0, THUMB.1);
                (png.join().unwrap_or_else(|_| Err(String::new())), dib, thumb)
            });
            post(Event::Encoded { origin, stamp, then, png, dib, thumb });
        });
    }

    /// Shrinks a stored picture while nobody waits for it.
    fn compact(&self, id: u64) {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let Some(item) = self.history.get(id).filter(|i| i.is_saved()) else { return };
        let (revision, picture) = (item.revision, item.picture.clone());
        std::thread::spawn(move || {
            let _one = ONE_AT_A_TIME.lock();
            sys::yield_to_others();
            if let Ok(png) = picture.load().and_then(|img| img.to_small_png()) {
                post(Event::Compacted { id, revision, png });
            }
        });
    }

    fn pin_session(&mut self) {
        let Some(s) = &mut self.session else { return };
        let untouched = s.untouched_item().is_some();
        let Some((img, origin, stamp)) = s.finish(&mut self.cx) else { return };
        let Some((mut at, mon)) = s.on_desktop() else { return };
        self.end_session();
        if at.h > sys::rect_of(mon.rect).h {
            at = pin::centered(&img, &mon);
        }
        if !untouched {
            self.keep(img.clone(), origin, stamp, Then::Pinned);
        }
        self.add_pin(img, at, stamp);
    }

    fn add_pin(&mut self, img: Image, at: crate::core::geom::R, stamp: Stamp) {
        match Pin::open(img, at, stamp) {
            Some(p) => self.pins.push(p),
            None => self.notify(tr("无法创建贴图窗口。", "Couldn't create the pin window."), true),
        }
    }

    fn start_long(&mut self) {
        let Some(s) = &mut self.session else { return };
        let Some((area, mon, stamp)) = s.long_area() else { return };
        let Some((first, ..)) = s.finish(&mut self.cx) else { return };
        self.end_session();
        // Wait until the frozen picture has left the screen.
        for _ in 0..3 {
            let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
        }
        self.long = Long::start(first, area, &mon, stamp, &self.cx);
        if self.long.is_none() {
            return self.notify(tr("无法开始长截图，请重试。", "Couldn't start the long screenshot. Try again."), true);
        }
        if self.long.as_ref().is_some_and(|l| l.keys_only) {
            self.notify(tr("正在长截图：滚动页面，回车完成，Esc 取消。", "Long screenshot: scroll the page, press Enter to finish or Esc to cancel."), false);
        }
        // The keyboard stays with the scrolled window, so borrow two keys.
        unsafe {
            let _ = RegisterHotKey(Some(self.cx.main), HOTKEY_DONE as i32, MOD_NOREPEAT, VK_RETURN.0 as u32);
            let _ = RegisterHotKey(Some(self.cx.main), HOTKEY_CANCEL as i32, MOD_NOREPEAT, VK_ESCAPE.0 as u32);
        }
    }

    fn start_recording(&mut self) {
        let Some((area, mon, stamp, camera)) = self.session.as_mut().and_then(Session::take_recording) else { return };
        let Some(folder) = sys::desktop_dir() else {
            return self.notify(tr("找不到桌面文件夹", "The desktop folder is missing"), true);
        };
        sys::save_recording_options(&self.cx.record);
        self.end_session();
        // Wait until the frozen picture has left the screen.
        for _ in 0..3 {
            let _ = unsafe { windows::Win32::Graphics::Dwm::DwmFlush() };
        }
        self.recorder = Recorder::start(area, &mon, stamp, camera, folder, &self.cx);
        match &self.recorder {
            None => self.notify(tr("无法开始录屏，请重试。", "Couldn't start the recording. Try again."), true),
            Some(r) if r.keys_only => {
                let msg = trf!(
                    "正在录屏：按 {} 结束，或右键点托盘图标。",
                    "Recording: press {} to stop, or right-click the tray icon.",
                    self.cx.settings.region.display()
                );
                self.notify(&msg, false)
            }
            Some(_) => self.set_status(tr("正在录屏", "Recording the screen"), false),
        }
    }

    fn on_recorded(&mut self, result: std::result::Result<std::path::PathBuf, String>) {
        match &result {
            Ok(path) => {
                let copied = sys::copy_file(self.cx.main, path).is_ok();
                if self.cx.settings.sound {
                    sys::play_shutter();
                }
                let name = sys::file_name(path);
                self.set_status(&trf!("已保存到桌面：{name}", "Saved to the desktop: {name}"), !copied);
            }
            Err(e) => self.set_status(&tape::explain(e), true),
        }
        if let Some(r) = &mut self.recorder {
            r.finished(&self.cx, result);
        }
    }

    /// Before the program or Windows ends.
    fn finish_recording_now(&mut self) {
        if let Some(r) = self.recorder.take().filter(Recorder::busy) {
            r.finish_now(&self.cx);
        }
    }

    fn end_long(&mut self) {
        if self.long.take().is_some() {
            self.release_long_keys();
        }
    }

    fn release_long_keys(&self) {
        unsafe {
            let _ = UnregisterHotKey(Some(self.cx.main), HOTKEY_DONE as i32);
            let _ = UnregisterHotKey(Some(self.cx.main), HOTKEY_CANCEL as i32);
        }
    }

    fn on_event(&mut self, e: Event) {
        match e {
            Event::Encoded { origin, stamp, then, png, dib, thumb } => {
                self.encoding -= 1;
                let png = match png {
                    Ok(p) => p,
                    Err(e) => return self.notify(&trf!("无法生成截图：{e}", "Couldn't create the screenshot: {e}"), true),
                };
                let copied = if then == Then::Copy { sys::copy_image(self.cx.main, &png, &dib) } else { Ok(()) };
                // Keep the shot even if copying failed, so it can be retried.
                let was_failing = self.history.has_unsaved();
                let replaced = matches!(origin, Origin::Item(id) if self.history.replace(id, png.clone(), thumb.clone()));
                let added = (!replaced).then(|| self.history.insert(png, thumb, stamp));
                if let (Some(id), _) | (None, Origin::Item(id)) = (added, origin) {
                    self.compact(id);
                }
                if self.history.has_unsaved() && !was_failing {
                    self.notify(if self.history.is_lost() {
                        tr("找不到截图仓库的保存位置，这张没能存进去。接上硬盘后会补存，在那之前退出会丢失。", "The screenshot library's folder can't be found. Connect the drive to save this screenshot. Until then, it is lost if you quit.")
                    } else {
                        tr("截图没能存进历史文件夹，可能是磁盘满了。它还在“最近截图”里，退出后会丢失。", "The screenshot couldn't be written to the history folder. The disk may be full. It stays in Recent until you quit.")
                    }, true);
                }
                if let Some(id) = added {
                    if then == Then::Edit {
                        // Something else may have started in the meantime.
                        if !self.capturing() {
                            self.item_command(id, ItemCmd::Edit);
                        }
                        return self.set_status(tr("已保存到最近截图", "Saved to Recent"), false);
                    }
                }
                match copied {
                    Ok(()) if then == Then::Pinned => self.set_status(tr("已贴在屏幕上", "Pinned to the screen"), false),
                    Ok(()) => {
                        if self.cx.settings.sound {
                            sys::play_shutter();
                        }
                        self.set_status(tr("已复制截图", "Screenshot copied"), false);
                    }
                    Err(_) => self.notify(tr("截图没能写入剪贴板，可在面板里点缩略图重试。", "Couldn't copy the screenshot. Click its thumbnail in the panel to try again."), true),
                }
            }
            Event::ItemCopied(data) => {
                self.encoding -= 1;
                let done = data.is_ok_and(|(png, dib)| sys::copy_image(self.cx.main, &png, &dib).is_ok());
                self.set_status(if done { tr("已复制截图", "Screenshot copied") } else { tr("无法写入剪贴板，请重试。", "Couldn't write to the clipboard. Try again.") }, !done);
            }
            // Copies for another folder are being made of the old file.
            Event::Compacted { .. } if self.moving => {}
            Event::Compacted { id, revision, png } => self.history.compact(id, revision, png),
            Event::PinCopied { pin, png, dib } => {
                let done = png.is_ok_and(|png| sys::copy_image(self.cx.main, &png, &dib).is_ok());
                self.tell_pin(pin, if done { tr("已复制", "Copied") } else { tr("复制失败，请重试", "Couldn't copy. Try again.") });
            }
            Event::PinSaved { pin, result } => match result {
                Ok(_) => self.tell_pin(pin, tr("已保存到桌面", "Saved to the desktop")),
                Err(e) => self.notify(&trf!("保存失败：{e}", "Couldn't save: {e}"), true),
            },
            Event::Update(p) => self.on_update(p),
            Event::Recorded(result) => self.on_recorded(result),
            Event::CameraFailed(e) => {
                if let Some(s) = &mut self.session {
                    s.camera_failed(&mut self.cx, &e);
                } else if let Some(r) = &mut self.recorder {
                    r.bubble = None;
                }
            }
            Event::Saved { result, in_editor } => {
                self.saving = false;
                let (msg, err) = match result {
                    Ok(name) => (trf!("已保存到桌面：{name}", "Saved to the desktop: {name}"), false),
                    Err(e) => (trf!("保存失败：{e}", "Couldn't save: {e}"), true),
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
                self.refresh();
            }
            Event::Thumbs(thumbs) => {
                self.loading = false;
                // Files that moved away in between look unreadable.
                if std::mem::take(&mut self.moved) {
                    return self.refresh();
                }
                for (id, revision, thumb) in thumbs {
                    self.history.set_thumb(id, revision, thumb);
                }
                // Painting asks for the ones still missing.
                self.refresh();
            }
            Event::HistoryCopied(copies) => self.finish_moving(copies),
            Event::EditOcr { gen, result } if gen == self.cx.gen => {
                if let Some(s) = &mut self.session {
                    s.show_ocr(&self.cx, result);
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

    fn copy_history(&mut self, to: HistoryFolder) {
        if std::mem::replace(&mut self.moving, true) {
            return;
        }
        if self.history.is_lost() {
            self.history.leave_lost();
        }
        let from = self.history.folder().map(|f| f.path.clone());
        let files = self.history.saved_files();
        self.set_status(tr("正在搬移历史截图…", "Moving the history…"), false);
        std::thread::spawn(move || post(Event::HistoryCopied(Copies::make(from.as_deref(), to, files))));
    }

    fn finish_moving(&mut self, copies: std::result::Result<Copies, MoveError>) {
        self.moving = false;
        match copies.and_then(|c| self.history.move_to(c, sys::save_history_folder)) {
            Ok(Moved { found, left }) => {
                self.moved = self.loading;
                // Joining another history must not delete anything.
                let fits = Limit::at_least(self.history.items.len());
                if found > 0 && self.history.limit != Limit(0) && (fits == Limit(0) || fits.0 > self.history.limit.0) {
                    self.history.limit = fits;
                    self.cx.settings.limit = fits;
                    self.cx.settings.save();
                }
                if left > 0 {
                    self.notify(&trf!("保存位置已更换，但原位置有 {left} 张没能删掉。", "The location was changed, but some files in the old folder couldn't be deleted ({left})."), true);
                } else if found > 0 {
                    self.set_status(&trf!("保存位置已更换，并入了那里原有的 {found} 张", "Location changed. Screenshots already there: {found}"), false);
                } else {
                    self.set_status(tr("截图仓库的保存位置已更换", "Library location changed"), false);
                }
            }
            Err(MoveError::Same) => self.set_status(tr("截图已经在这个位置", "The screenshots are already there"), false),
            Err(MoveError::Failed(e)) => self.notify(&trf!("没能换到新位置，截图还在原处。{e}", "Couldn't change the location. The screenshots are still in the old one. {e}"), true),
        }
    }

    /// Reads a few of the missing thumbnails. What is visible by then asks
    /// for the next ones, so scrolling past many pictures costs nothing.
    fn load_thumbs(&mut self, ids: &[u64]) {
        let missing = ids.iter().filter_map(|id| self.history.get(*id)).filter(|i| i.thumb.is_none());
        let some: Vec<_> = missing.take(3).map(|i| (i.id, i.revision, i.picture.clone())).collect();
        if self.loading || some.is_empty() {
            return;
        }
        self.loading = true;
        std::thread::spawn(move || {
            let read = |(id, revision, picture): (u64, u32, Picture)| {
                // An unreadable one stays blank instead of being tried again.
                let thumb = picture.load().map_or(Image::new(1, 1), |img| img.preview(THUMB.0, THUMB.1));
                (id, revision, thumb)
            };
            let threads: Vec<_> = some.into_iter().map(|i| std::thread::spawn(move || read(i))).collect();
            post(Event::Thumbs(threads.into_iter().filter_map(|t| t.join().ok()).collect()));
        });
    }

    fn item_command(&mut self, id: u64, c: ItemCmd) {
        let Some(item) = self.history.get(id).cloned() else { return };
        match c {
            ItemCmd::Copy => {
                self.encoding += 1;
                std::thread::spawn(move || {
                    let data = item.picture.read().and_then(|png| Ok((png.clone(), sys::to_dib(&Image::from_png(&png)?))));
                    post(Event::ItemCopied(data));
                });
            }
            ItemCmd::Pin => {
                self.panel.hide();
                let mut c = POINT::default();
                let _ = unsafe { GetCursorPos(&mut c) };
                match (item.picture.load(), sys::monitor_at(c)) {
                    (Ok(img), Some(m)) => {
                        let at = pin::centered(&img, &m);
                        self.add_pin(img, at, item.captured_at);
                    }
                    _ => self.notify(tr("无法读取这张截图。", "Couldn't read this screenshot."), true),
                }
            }
            ItemCmd::Edit => {
                self.panel.hide_before_capture();
                self.session = item
                    .picture
                    .load()
                    .ok()
                    .and_then(|img| Session::edit(&mut self.cx, img, id, item.captured_at));
                if self.session.is_none() {
                    self.notify(tr("无法读取这张截图。", "Couldn't read this screenshot."), true);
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
                self.set_status(tr("正在识别文字…", "Recognizing text…"), false);
                std::thread::spawn(move || {
                    let result = item.picture.load().and_then(|img| ocr::recognize(&img));
                    post(Event::ItemOcr { id, revision: item.revision, result });
                });
            }
            ItemCmd::Save => {
                if std::mem::replace(&mut self.saving, true) {
                    return;
                }
                std::thread::spawn(move || {
                    let result = item.picture.read().and_then(|png| save_to_desktop(&png, item.captured_at));
                    post(Event::Saved { result, in_editor: false });
                });
            }
        }
    }

    fn copy_ocr(&mut self, text: &str) {
        match sys::copy_text(self.cx.main, text) {
            Ok(()) => self.set_status(&trf!("已复制 {} 个字符", "Characters copied: {}", text.chars().count()), false),
            Err(_) => self.set_status(tr("无法把文字写入剪贴板。", "Couldn't copy the text to the clipboard."), true),
        }
    }

    fn idle(&self) -> bool {
        !self.capturing() && self.encoding == 0 && !self.saving && !self.recognizing && !self.moving
    }

    /// Restarting closes every window, so automatic updates wait for a moment
    /// when nobody would notice.
    fn nothing_to_lose(&self) -> bool {
        self.idle() && self.pins.is_empty() && !self.history.has_unsaved() && self.prefs.is_none() && self.gallery.is_none() && !self.panel.is_open()
    }

    // MARK: feedback

    fn tell_pin(&mut self, pin: isize, msg: &str) {
        if let Some(p) = self.pins.iter_mut().find(|p| p.hwnd.0 as isize == pin) {
            p.say(msg);
        }
    }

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

    /// After an update, once nothing else is going on.
    fn tell_news(&mut self) {
        if !self.news_due || self.in_game || self.capturing() {
            return;
        }
        self.news_due = false;
        self.news = News::open(&self.cx, false);
        sys::save_last_version(update::VERSION);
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
        self.cx.stored = (self.history.items.len(), self.history.bytes());
        let folder = self.history.folder();
        self.cx.place = Place {
            path: folder.map(|f| f.path.display().to_string()).unwrap_or_default(),
            chosen: folder.is_some_and(|f| f.chosen),
            lost: self.history.is_lost(),
            moving: self.moving,
        };
        if let Some(g) = &self.gallery {
            g.refresh(&self.cx);
        }
        self.panel.relayout(&mut self.cx, &self.history);
        if let Some(p) = &self.prefs {
            p.redraw();
        }
        if let Some(n) = &self.news {
            n.refresh(&self.cx);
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

    fn tray_data(&mut self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.cx.main,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            ..Default::default()
        };
        let tip = if self.in_game {
            tr("SnapClip（游戏中，快捷键已停用）", "SnapClip (shortcuts off during the game)").into()
        } else if let Some(release) = &self.cx.update.found {
            trf!("SnapClip（有新版本 {}）", "SnapClip (version {} is available)", release.version)
        } else {
            trf!("SnapClip（{} 截图）", "SnapClip ({} to capture)", self.cx.settings.region.display())
        };
        copy_wide(&mut d.szTip, &tip);
        unsafe {
            let size = GetSystemMetrics(SM_CXSMICON);
            if let Ok(inst) = GetModuleHandleW(None) {
                if let Ok(h) = LoadImageW(Some(inst.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_SHARED) {
                    d.hIcon = HICON(h.0);
                    if self.cx.update.found.is_some() {
                        if self.icon_with_dot.is_none() {
                            self.icon_with_dot = sys::icon_with_dot(d.hIcon, size, gfx::ACCENT);
                        }
                        d.hIcon = self.icon_with_dot.unwrap_or(d.hIcon);
                    }
                }
            }
        }
        d
    }

    fn tray(&mut self, action: NOTIFY_ICON_MESSAGE) {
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

    /// Releases the shortcuts while a full-screen game is in front.
    fn check_game(&mut self) {
        let game = self.cx.settings.pause_in_games && sys::game_in_front();
        if self.in_game == game {
            return;
        }
        self.in_game = game;
        self.tray(NIM_MODIFY);
        // Recording a shortcut registers them when it ends.
        if self.prefs.as_ref().is_some_and(|p| p.recording()) {
            return;
        }
        self.register_hotkeys();
        // Another program may have taken them during the game.
        if let Some(e) = self.cx.hotkey_error.clone() {
            self.notify(&e, true);
        }
    }

    /// Registers both shortcuts; on conflict the other one still works.
    fn register_hotkeys(&mut self) {
        self.unregister_hotkeys();
        if self.in_game {
            self.cx.hotkey_error = None;
            return;
        }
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
            let msg = trf!(
                "快捷键 {} 已被其他程序（比如飞书、微信）占用，请在设置里换一组，或在那个程序里改掉。",
                "Another app already uses {}. Pick a different shortcut in Settings, or change it in that app.",
                failed.join(tr("、", " and "))
            );
            self.cx.status = (msg.clone(), true);
            self.cx.hotkey_error = Some(msg);
        } else if was.is_some() {
            self.cx.status = (tr("就绪", "Ready").into(), false);
        }
    }

    fn set_hotkey(&mut self, full: bool, key: crate::core::hotkey::Hotkey) {
        let old = self.cx.settings;
        let slot = if full { &mut self.cx.settings.screen } else { &mut self.cx.settings.region };
        *slot = key;
        if self.cx.settings.region == self.cx.settings.screen {
            self.cx.settings = old;
            self.register_hotkeys();
            self.cx.hotkey_error = Some(tr("两组快捷键不能相同。", "The two shortcuts can't be the same.").into());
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
            self.cx.status = (trf!("快捷键已改为 {}", "Shortcut changed to {}", key.display()), false);
        }
        self.refresh();
    }
}

fn save_to_desktop(png: &[u8], stamp: Stamp) -> std::result::Result<String, String> {
    let dir = sys::desktop_dir().ok_or(tr("找不到桌面文件夹", "the desktop folder is missing"))?;
    sys::save_png(&dir, png, stamp)
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    for (d, c) in dst[..n].iter_mut().zip(s.encode_utf16()) {
        *d = c;
    }
}
