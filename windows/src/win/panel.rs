//! Tray panel and settings window. Both are drawn in display-independent
//! units and record their clickable areas while painting.

use super::gfx::*;
use super::sys;
use super::{create_window, icons, invalidate, key_down, set_cursor, Cmd, Ctx, ItemCmd, Place};
use crate::core::editor::Font;
use crate::core::features::{Feature, Hidden, DRAWING, OTHERS};
use crate::core::geom::*;
use crate::core::history::*;
use crate::core::hotkey::{self, Hotkey};
use crate::core::image::Image;
use crate::core::lang::{english, tr, Lang, Text};
use crate::trf;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1HwndRenderTarget;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(super) struct Theme {
    pub bg: u32,
    pub surface: u32,
    pub porcelain: u32,
    pub text: u32,
    pub dim: u32,
    pub line: u32,
    pub strong: u32,
}

const LIGHT: Theme = Theme {
    bg: 0xF3F1ED,
    surface: 0xFCFBF8,
    porcelain: 0xE9E6DF,
    text: 0x363635,
    dim: 0x555452,
    line: 0xC8C4BC,
    strong: 0xC84D36,
};
const DARK: Theme = Theme {
    bg: 0x363635,
    surface: 0x555452,
    porcelain: 0x4A4947,
    text: 0xE9E6DF,
    dim: 0xC8C4BC,
    line: 0x6B6A67,
    strong: 0xFF9A84,
};

pub(super) fn theme(cx: &Ctx) -> &'static Theme {
    if cx.dark {
        &DARK
    } else {
        &LIGHT
    }
}

fn brand() -> &'static Image {
    static IMG: std::sync::OnceLock<Image> = std::sync::OnceLock::new();
    IMG.get_or_init(|| {
        let img = Image::from_png(include_bytes!("../../assets/brand.png")).unwrap_or(Image::new(1, 1));
        // Direct2D wants premultiplied alpha.
        let px = img.bgra.chunks_exact(4).flat_map(|c| {
            let m = |v: u8| (v as u32 * c[3] as u32 / 255) as u8;
            [m(c[0]), m(c[1]), m(c[2]), c[3]]
        });
        Image::from_vec(img.w, img.h, px.collect())
    })
}

pub(super) fn draw_brand(d: &Painter, b: R) {
    d.image(brand(), b, None, false);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Hit {
    Region,
    Screen,
    Clear,
    Library,
    ChangeFolder,
    DefaultFolder,
    Limit(Limit),
    Item(u64, ItemCmd),
    Prefs,
    Quit,
    Pane(usize),
    Record(bool),
    Sound,
    Autostart,
    AutoUpdate,
    PauseInGames,
    Lang(Lang),
    Feature(Feature),
    ShowAll,
    Update,
    Restore,
    LongAuto,
    LongEdit,
    LongCancel,
    LongDone,
    RecPause,
    RecDiscard,
    RecDone,
    RecShow,
    RecClose,
    News,
    NewsDone,
}

/// A software-rendered window with hover and click tracking.
pub(super) struct View {
    pub hwnd: HWND,
    rt: Option<ID2D1HwndRenderTarget>,
    pub hits: Vec<(R, Hit)>,
    pub hover: Option<Hit>,
    pub down: Option<Hit>,
}

impl Drop for View {
    fn drop(&mut self) {
        self.rt = None;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl View {
    pub fn new(hwnd: HWND) -> View {
        View { hwnd, rt: None, hits: Vec::new(), hover: None, down: None }
    }

    pub fn scale(&self) -> f32 {
        sys::scale_at(self.hwnd)
    }

    /// Of the inside, in display-independent units.
    pub fn size(&self) -> (f32, f32) {
        let mut rc = RECT::default();
        let _ = unsafe { GetClientRect(self.hwnd, &mut rc) };
        (rc.right as f32 / self.scale(), rc.bottom as f32 / self.scale())
    }

    pub fn resized(&mut self) {
        self.rt = None;
        invalidate(self.hwnd);
    }

    fn at(&self, l: LPARAM) -> Option<Hit> {
        let k = self.scale();
        let q = p((l.0 as i16) as f32 / k, ((l.0 >> 16) as i16) as f32 / k);
        self.hits.iter().rev().find(|h| h.0.contains(q)).map(|h| h.1)
    }

    pub fn paint(&mut self, cx: &Ctx, draw: impl Fn(&Painter, &mut Vec<(R, Hit)>, Option<Hit>, Option<Hit>)) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        if self.rt.is_none() {
            let dpi = self.scale() * 96.0;
            let make = |gpu| cx.gfx.window_target(self.hwnd, rc.right as u32, rc.bottom as u32, dpi, gpu);
            self.rt = make(false).or_else(|_| make(true)).ok();
        }
        let Some(rt) = &self.rt else { return };
        let mut hits = Vec::new();
        let ok = unsafe {
            rt.BeginDraw();
            if let Ok(d) = Painter::new(&cx.gfx, rt) {
                draw(&d, &mut hits, self.hover, self.down);
            }
            rt.EndDraw(None, None).is_ok()
        };
        if !ok {
            self.rt = None;
        }
        self.hits = hits;
    }

    /// Follows the window to a screen with another scale.
    pub fn move_to(&mut self, rc: RECT) {
        self.rt = None;
        let _ = unsafe {
            SetWindowPos(self.hwnd, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE)
        };
        invalidate(self.hwnd);
    }

    /// Shared mouse behaviour. Returns the clicked element.
    pub fn mouse(&mut self, msg: u32, l: LPARAM) -> Option<Hit> {
        match msg {
            WM_MOUSEMOVE => {
                let h = self.at(l);
                if h != self.hover {
                    self.hover = h;
                    invalidate(self.hwnd);
                }
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut t);
                }
            }
            WM_MOUSELEAVE => {
                self.hover = None;
                invalidate(self.hwnd);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                self.down = self.at(l);
                invalidate(self.hwnd);
            }
            WM_LBUTTONUP => {
                let d = self.down.take();
                invalidate(self.hwnd);
                return d.filter(|d| self.at(l) == Some(*d));
            }
            _ => {}
        }
        None
    }
}

// MARK: panel

const PANEL_W: f32 = 376.0;
const M: f32 = 16.0;

#[derive(Default)]
pub struct Panel {
    view: Option<View>,
    closed: Option<Instant>,
    /// How many screenshots it lists.
    shown: usize,
}

impl Panel {
    pub fn is(&self, hwnd: HWND) -> bool {
        self.view.as_ref().is_some_and(|v| v.hwnd == hwnd)
    }

    pub fn is_open(&self) -> bool {
        self.view.is_some()
    }

    pub fn hide(&mut self) {
        if self.view.take().is_some() {
            self.closed = Some(Instant::now());
        }
    }

    /// Also waits until the compositor has removed the panel from the screen.
    pub fn hide_before_capture(&mut self) {
        if self.view.is_some() {
            self.hide();
            for _ in 0..2 {
                let _ = unsafe { DwmFlush() };
            }
        }
    }

    pub fn toggle(&mut self, cx: &mut Ctx, h: &History) {
        // Clicking the tray icon first deactivates, and so closes, the panel.
        let just_closed = self.closed.is_some_and(|t| t.elapsed().as_millis() < 250);
        if self.view.is_some() {
            self.hide();
        } else if !just_closed {
            self.show(cx, h);
        }
    }

    pub fn show(&mut self, cx: &mut Ctx, h: &History) {
        if self.view.is_none() {
            let (rc, shown) = panel_rect(cx, h);
            self.shown = shown;
            let Ok(hwnd) = create_window(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, WS_POPUP, rc, None) else { return };
            unsafe {
                let on = BOOL::from(true);
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const _ as *const _, 4);
                let round = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as *const _, 4);
            }
            self.view = Some(View::new(hwnd));
        }
        let hwnd = self.view.as_ref().unwrap().hwnd;
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    pub fn relayout(&mut self, cx: &mut Ctx, h: &History) {
        let Some(v) = &mut self.view else { return };
        let (rc, shown) = panel_rect(cx, h);
        self.shown = shown;
        let mut old = RECT::default();
        unsafe {
            let _ = GetWindowRect(v.hwnd, &mut old);
        }
        if old != rc {
            v.rt = None;
            let _ = unsafe {
                SetWindowPos(v.hwnd, None, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, SWP_NOZORDER | SWP_NOACTIVATE)
            };
        }
        invalidate(v.hwnd);
    }

    pub(super) fn handle(&mut self, cx: &mut Ctx, h: &History, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let v = self.view.as_mut()?;
        match msg {
            WM_PAINT => {
                let shown = self.shown;
                v.paint(cx, |d, hits, hover, down| draw_panel(cx, h, shown, d, hits, hover, down));
                cx.cmds.push(Cmd::LoadThumbs(h.items.iter().take(shown).map(|i| i.id).collect()));
                unsafe {
                    let _ = ValidateRect(Some(v.hwnd), None);
                }
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_ACTIVATE if w.0 & 0xFFFF == WA_INACTIVE as usize => self.hide(),
            WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => self.hide(),
            WM_CLOSE => self.hide(),
            WM_SETCURSOR => set_cursor(Some(if v.hover.is_some() { IDC_HAND } else { IDC_ARROW })),
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                let c = match v.mouse(msg, l) {
                    Some(Hit::Region) => Cmd::Capture { full: false },
                    Some(Hit::Screen) => Cmd::Capture { full: true },
                    Some(Hit::Library) => Cmd::ShowLibrary,
                    Some(Hit::Item(id, c)) => Cmd::Item(id, c),
                    Some(Hit::Prefs) => Cmd::ShowPrefs,
                    Some(Hit::Quit) => Cmd::Quit,
                    Some(Hit::Update) => Cmd::InstallUpdate,
                    _ => return Some(LRESULT(0)),
                };
                cx.cmds.push(c);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

fn item_height(i: &Item) -> f32 {
    if matches!(i.ocr, OcrState::Failed(_)) {
        104.0
    } else {
        86.0
    }
}

/// Shown instead of an empty history.
pub(super) const LOST: (Text, Text) = (
    Text("找不到截图的保存位置", "Can't find the screenshots"),
    Text("请接上硬盘，或在设置里更换位置。", "Connect the drive, or change the location in Settings."),
);

/// Height of the line about a new version, with the gap below.
const BANNER: f32 = 46.0;
fn panel_height(cx: &Ctx, h: &History, shown: usize) -> f32 {
    let list = if h.items.is_empty() {
        124.0
    } else {
        h.items.iter().take(shown).map(|i| item_height(i) + 8.0).sum::<f32>()
    };
    let banner = if cx.update.found.is_some() { BANNER } else { 0.0 };
    banner + M + 40.0 + M + 48.0 + 8.0 + 48.0 + M + 20.0 + 8.0 + list + 8.0 + 33.0 + 10.0
}

/// Next to the tray icon, inside the work area of its monitor, and how many
/// screenshots fit in it.
fn panel_rect(cx: &Ctx, h: &History) -> (RECT, usize) {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: cx.main,
        uID: 1,
        ..Default::default()
    };
    let at = match unsafe { Shell_NotifyIconGetRect(&id) } {
        Ok(rc) => POINT { x: (rc.left + rc.right) / 2, y: (rc.top + rc.bottom) / 2 },
        // Bottom right corner of the primary screen.
        Err(_) => unsafe { POINT { x: GetSystemMetrics(SM_CXSCREEN) - 1, y: GetSystemMetrics(SM_CYSCREEN) - 1 } },
    };
    let Some(m) = sys::monitor_at(at) else { return (RECT::default(), 0) };
    let work = sys::rect_of(m.work).inset(10.0 * m.scale);
    let mut shown = h.items.len().min(IN_PANEL);
    while shown > 1 && panel_height(cx, h, shown) * m.scale > work.h {
        shown -= 1;
    }
    let (w, h) = ((PANEL_W * m.scale).round(), (panel_height(cx, h, shown) * m.scale).round());
    let b = r(at.x as f32 - w / 2.0, at.y as f32 - h / 2.0, w, h)
        .shifted_into(work);
    (RECT { left: b.x as i32, top: b.y as i32, right: b.right() as i32, bottom: b.bottom() as i32 }, shown)
}

fn draw_panel(cx: &Ctx, h: &History, shown: usize, d: &Painter, hits: &mut Vec<(R, Hit)>, hover: Option<Hit>, down: Option<Hit>) {
    let t = theme(cx);
    let w = PANEL_W - 2.0 * M;
    d.clear(t.bg);

    let mut top = M;
    if let Some(release) = &cx.update.found {
        let b = r(M, top, w, BANNER - 10.0);
        let hot = hover == Some(Hit::Update) && !cx.update.busy;
        d.round(b, 9.0, ACCENT, if hot { 0.3 } else { 0.16 });
        d.disc(p(b.x + 16.0, b.center().y), 4.0, ACCENT, 1.0);
        let label = if cx.update.busy { tr("正在更新…", "Updating…").into() } else { trf!("有新版本 {}，点此更新", "Version {} is available. Update now", release.version) };
        d.text(&label, r(b.x + 30.0, b.y, b.w - 40.0, b.h), ty(12.5).bold(), t.text, 1.0);
        hits.push((b, Hit::Update));
        top += BANNER;
    }
    draw_brand(d, r(M, top, 40.0, 40.0));
    d.text("SnapClip", r(M + 52.0, top - 2.0, 200.0, 24.0), ty(18.0).bold(), t.text, 1.0);
    let (msg, err) = &cx.status;
    d.disc(p(M + 55.0, top + 31.0), 3.0, if *err { t.strong } else { ACCENT }, 1.0);
    d.text(msg, r(M + 64.0, top + 22.0, w - 64.0, 18.0), ty(11.5), if *err { t.strong } else { t.dim }, 1.0);

    let mut y = top + 40.0 + M;
    for (hit, icon, title, sub, key) in [
        (Hit::Region, icons::REGION, tr("截取选区或窗口", "Capture Region or Window"), tr("拖动框选，或点一下窗口", "Drag, or click a window"), cx.settings.region),
        (Hit::Screen, icons::DISPLAY, tr("截取主显示器", "Capture Main Display"), tr("在原位置编辑整个主屏幕", "Edit the entire main display"), cx.settings.screen),
    ] {
        let b = r(M, y, w, 48.0);
        let hot = hover == Some(hit);
        let bg = match (hot, down == Some(hit)) {
            (_, true) => LIGHT.text,
            (true, _) => if cx.dark { 0x2B2B2A } else { LIGHT.dim },
            _ => t.porcelain,
        };
        let ink = if hot { 0xE9E6DF } else { t.text };
        d.round(b, 12.0, bg, 1.0);
        d.round_frame(b, 12.0, if hot { ACCENT } else { t.line }, 0.8, 1.0);
        d.icon(icon, r(b.x + 13.0, b.y + 14.0, 20.0, 20.0), ink, 1.0, 1.7);
        d.text(title, r(b.x + 46.0, b.y + 5.0, 180.0, 20.0), ty(13.0).bold(), ink, 1.0);
        d.text(sub, r(b.x + 46.0, b.y + 24.0, 180.0, 17.0), ty(11.0), ink, 0.72);
        let label = key.display();
        let kw = cx.gfx.text_width(&label, ty(11.0).font(Font::Mono)) + 16.0;
        let cap = r(b.right() - 12.0 - kw, b.y + 12.0, kw, 24.0);
        d.round(cap, 6.0, ink, 0.1);
        d.text(&label, cap, ty(11.0).font(Font::Mono).center(), ink, 1.0);
        hits.push((b, hit));
        y += 56.0;
    }
    y += M - 8.0;

    d.icon(icons::STACK, r(M + 2.0, y + 3.0, 14.0, 14.0), t.dim, 1.0, 1.3);
    d.text(tr("最近截图", "Recent"), r(M + 22.0, y, 100.0, 20.0), ty(11.5).bold(), t.dim, 1.0);
    let label = tr("截图仓库", "Library");
    let lw = cx.gfx.text_width(label, ty(11.5).bold()) + 20.0;
    let b = r(PANEL_W - M - lw, y - 3.0, lw, 26.0);
    let hot = hover == Some(Hit::Library);
    d.round(b, 8.0, t.porcelain, 1.0);
    d.round_frame(b, 8.0, if hot { ACCENT } else { t.line }, 0.8, 1.0);
    d.text(label, b, ty(11.5).bold().center(), if hot { ACCENT } else { t.text }, 1.0);
    hits.push((b, Hit::Library));
    if !h.items.is_empty() {
        let count = trf!("共 {} 张", "{}", h.items.len());
        d.text(&count, r(b.x - 90.0, y, 80.0, 20.0), ty(11.5).right(), t.dim, 1.0);
    }
    y += 28.0;

    if h.items.is_empty() {
        let b = r(M, y, w, 116.0);
        d.round(b, 12.0, t.surface, 1.0);
        d.round_frame(b, 12.0, t.line, 1.0, 1.0);
        d.icon(icons::REGION, r(b.center().x - 14.0, b.y + 16.0, 28.0, 28.0), ACCENT, 1.0, 1.8);
        let (title, sub) = if h.is_lost() {
            LOST
        } else {
            (Text("等待第一张截图", "No screenshots yet"), Text("截图会自动复制，并保留在这里。", "Screenshots are copied automatically and kept here."))
        };
        d.text(title.get(), r(b.x, b.y + 50.0, b.w, 22.0), ty(13.0).bold().center(), t.text, 1.0);
        d.text(sub.get(), r(b.x, b.y + 74.0, b.w, 20.0), ty(11.5).center(), t.dim, 1.0);
        y += 124.0;
    }
    let now = sys::now();
    for (n, item) in h.items.iter().take(shown).enumerate() {
        let b = r(M, y, w, item_height(item));
        draw_item(cx, d, hits, hover, item, n, b, false, now);
        y += b.h + 8.0;
    }
    y += 8.0;
    d.rect(r(M, y, w, 1.0), t.line, 1.0);
    let prefs_w = cx.gfx.text_width(tr("设置…", "Settings…"), ty(11.5).bold());
    let (a, b) = (r(M, y + 4.0, 27.0 + prefs_w, 30.0), r(PANEL_W - M - 54.0, y + 4.0, 54.0, 30.0));
    for (b, hit, icon, label) in [(a, Hit::Prefs, icons::GEAR, tr("设置…", "Settings…")), (b, Hit::Quit, icons::POWER, tr("退出", "Quit"))] {
        let ink = if hover == Some(hit) { ACCENT } else { t.dim };
        d.icon(icon, r(b.x + 2.0, b.y + 8.0, 14.0, 14.0), ink, 1.0, 1.3);
        d.text(label, r(b.x + 23.0, b.y, b.w - 23.0, 30.0), ty(11.5).bold(), ink, 1.0);
        hits.push((b, hit));
    }
}

/// A screenshot with its buttons, as a row in the panel or, `stacked`, as a
/// card in the library.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_item(cx: &Ctx, d: &Painter, hits: &mut Vec<(R, Hit)>, hover: Option<Hit>, item: &Item, n: usize, b: R, stacked: bool, now: Stamp) {
    let t = theme(cx);
    let hot = matches!(hover, Some(Hit::Item(id, _)) if id == item.id);
    d.round(b, 12.0, t.surface, 1.0);
    d.round_frame(b, 12.0, if hot { t.dim } else { t.line }, if hot { 0.7 } else { 1.0 }, 1.0);

    // The thumbnail, and where the text beside or below it starts.
    let (th, x, y, w) = if stacked {
        let w = b.w - 16.0;
        let th = r(b.x + 8.0, b.y + 8.0, w, (w * 0.625).round());
        (th, th.x, th.bottom() + 8.0, w)
    } else {
        (r(b.x + 8.0, b.y + 8.0, 112.0, 70.0), b.x + 132.0, b.y + 12.0, 206.0)
    };
    let copy = Hit::Item(item.id, ItemCmd::Copy);
    d.rect(th, t.bg, 1.0);
    if let Some(thumb) = &item.thumb {
        // Fill the frame, cropping whatever does not fit.
        let (iw, ih) = (thumb.w as f32, thumb.h as f32);
        let f = (iw / th.w).min(ih / th.h);
        let src = r((iw - th.w * f) / 2.0, (ih - th.h * f) / 2.0, th.w * f, th.h * f);
        d.image(thumb, th, Some(src), true);
    }
    d.round_frame(th.inset(-3.0), 8.0, t.surface, 1.0, 4.0);
    d.round_frame(th, 6.0, if hover == Some(copy) { ACCENT } else { t.line }, 1.0, 1.0);
    let c = p(th.right() - 14.0, th.bottom() - 14.0);
    d.disc(c, 10.0, LIGHT.text, 0.82);
    d.icon(icons::COPY, r(c.x - 5.5, c.y - 5.5, 11.0, 11.0), 0xE9E6DF, 1.0, 1.1);
    hits.push((th, copy));

    let title = trf!("截图 {:02}", "Shot {:02}", n + 1);
    let title_w = cx.gfx.text_width(&title, ty(11.5).bold()).max(48.0) + 10.0;
    d.text(&title, r(x, y, title_w, 18.0), ty(11.5).bold(), ACCENT, 1.0);
    d.text(&item.captured_at.label(now), r(x + title_w, y, 84.0, 18.0), ty(11.5), t.dim, 1.0);
    // Pinning sits in the title row; the buttons below fill the width.
    let pin = r(x + w - 58.0, y - 3.0, 54.0, 24.0);
    let hit = Hit::Item(item.id, ItemCmd::Pin);
    let ink = if hover == Some(hit) { ACCENT } else { t.dim };
    d.icon(icons::PIN, r(pin.x + 6.0, pin.y + 6.0, 12.0, 12.0), ink, 1.0, 1.2);
    d.text(tr("贴图", "Pin"), r(pin.x + 22.0, pin.y, 32.0, 24.0), ty(11.5).bold(), ink, 1.0);
    hits.push((pin, hit));
    let ocr = match item.ocr {
        OcrState::Working => tr("识别中…", "Reading…"),
        OcrState::Done(_) => tr("再次复制", "Copy Again"),
        _ => tr("复制文字", "Copy Text"),
    };
    // English needs more room for copying text and less for the others.
    let side = if english() { 54.0 } else { 58.0 };
    let mut bx = x;
    for (cmd, icon, label, bw) in [
        (ItemCmd::Edit, icons::PENCIL, tr("编辑", "Edit"), side),
        (ItemCmd::Ocr, icons::OCR, ocr, w - 8.0 - 2.0 * side),
        (ItemCmd::Save, icons::SAVE, tr("保存", "Save"), side),
    ] {
        let btn = r(bx, y + 28.0, bw, 28.0);
        let hit = Hit::Item(item.id, cmd);
        let lit = hover == Some(hit);
        d.round(btn, 7.0, if lit { ACCENT } else { t.porcelain }, if lit { 0.2 } else { 1.0 });
        d.round_frame(btn, 7.0, t.line, 0.8, 1.0);
        let ink = if cx.dark { 0xFF9A84 } else { ACCENT };
        d.icon(icon, r(btn.x + 8.0, btn.y + 8.0, 12.0, 12.0), ink, 1.0, 1.2);
        d.text(label, r(btn.x + 24.0, btn.y, bw - 26.0, 28.0), ty(11.5).bold(), ink, 1.0);
        hits.push((btn, hit));
        bx += bw + 4.0;
    }
    // The library shows the message at the top instead.
    if let (OcrState::Failed(e), false) = (&item.ocr, stacked) {
        d.text(e, r(b.x + 10.0, b.y + 81.0, b.w - 20.0, 18.0), ty(11.0), t.strong, 1.0);
    }
}

// MARK: settings

const PREFS: (f32, f32) = (720.0, 552.0);
const SIDE: f32 = 208.0;
const PANES: [(&str, Text); 5] = [
    (icons::KEYBOARD, Text("快捷键", "Shortcuts")),
    (icons::TOOLS, Text("功能", "Features")),
    (icons::SLIDERS, Text("通用", "General")),
    (icons::STACK, Text("历史截图", "History")),
    (icons::SHIELD, Text("隐私", "Privacy")),
];

fn feature_icon(f: Feature) -> &'static str {
    match f {
        Feature::Rect => icons::RECT,
        Feature::Ellipse => icons::ELLIPSE,
        Feature::Line => icons::LINE,
        Feature::Arrow => icons::ARROW,
        Feature::Step => icons::STEP,
        Feature::Pen => icons::PEN,
        Feature::Text => icons::TEXT,
        Feature::Mosaic => icons::MOSAIC,
        Feature::Spot => icons::SPOT,
        Feature::Crop => icons::CROP,
        Feature::Ocr => icons::OCR,
        Feature::Qr => icons::QR,
        Feature::Long => icons::LONG,
        Feature::Pin => icons::PIN,
        Feature::Record => icons::CAMERA,
        Feature::Save => icons::SAVE,
    }
}

/// Paints the title bar in the color of the window.
pub(super) fn title_bar(hwnd: HWND, cx: &Ctx) {
    let dark = BOOL::from(cx.dark);
    let bg = theme(cx).bg;
    let bgr = (bg & 255) << 16 | (bg & 0xFF00) | bg >> 16;
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &bgr as *const _ as *const _, 4);
    }
}

pub struct Prefs {
    view: View,
    pane: usize,
    /// Which shortcut is being recorded; true is the full-screen one.
    record: Option<bool>,
}

impl Prefs {
    pub(super) fn open(cx: &Ctx) -> Option<Prefs> {
        let mut c = POINT::default();
        let _ = unsafe { GetCursorPos(&mut c) };
        let m = sys::monitor_at(c)?;
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rc = RECT { left: 0, top: 0, right: (PREFS.0 * m.scale) as i32, bottom: (PREFS.1 * m.scale) as i32 };
        unsafe {
            let _ = AdjustWindowRectExForDpi(&mut rc, style, false, WINDOW_EX_STYLE(0), (96.0 * m.scale) as u32);
        }
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let x = (m.work.left + m.work.right - w) / 2;
        let y = (m.work.top + m.work.bottom - h) / 2;
        let hwnd = create_window(WINDOW_EX_STYLE(0), style, RECT { left: x, top: y, right: x + w, bottom: y + h }, None).ok()?;
        let p = Prefs { view: View::new(hwnd), pane: 0, record: None };
        p.set_title();
        title_bar(hwnd, cx);
        p.focus();
        Some(p)
    }

    pub fn set_title(&self) {
        unsafe {
            let _ = SetWindowTextW(self.view.hwnd, &HSTRING::from(tr("SnapClip 设置", "SnapClip Settings")));
        }
    }

    pub fn is(&self, hwnd: HWND) -> bool {
        self.view.hwnd == hwnd
    }

    pub fn focus(&self) {
        unsafe {
            let _ = ShowWindow(self.view.hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(self.view.hwnd);
        }
    }

    pub fn redraw(&self) {
        invalidate(self.view.hwnd);
    }

    pub fn recording(&self) -> bool {
        self.record.is_some()
    }

    fn stop_recording(&mut self, cx: &mut Ctx) {
        if self.record.take().is_some() {
            cx.cmds.push(Cmd::SuspendHotkeys(false));
        }
    }

    pub(super) fn handle(&mut self, cx: &mut Ctx, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PAINT => {
                let (pane, record) = (self.pane, self.record);
                self.view.paint(cx, |d, hits, hover, _| draw_prefs(cx, pane, record, d, hits, hover));
                unsafe {
                    let _ = ValidateRect(Some(self.view.hwnd), None);
                }
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SETTINGCHANGE => {
                title_bar(self.view.hwnd, cx);
                return None;
            }
            WM_DPICHANGED => {
                self.view.move_to(unsafe { *(l.0 as *const RECT) });
            }
            WM_KILLFOCUS => self.stop_recording(cx),
            // Print Screen only ever arrives as a key-up.
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP if self.record.is_some() => {
                let vk = w.0 as u32;
                if msg == WM_KEYUP && vk != VK_SNAPSHOT.0 as u32 {
                    return Some(LRESULT(0));
                }
                if vk == VK_ESCAPE.0 as u32 {
                    self.stop_recording(cx);
                    return Some(LRESULT(0));
                }
                let mut mods = 0;
                for (keys, bit) in [
                    ([VK_CONTROL, VK_CONTROL], hotkey::CTRL),
                    ([VK_MENU, VK_MENU], hotkey::ALT),
                    ([VK_SHIFT, VK_SHIFT], hotkey::SHIFT),
                    ([VK_LWIN, VK_RWIN], hotkey::WIN),
                ] {
                    if keys.iter().any(|k| key_down(*k)) {
                        mods |= bit;
                    }
                }
                let key = Hotkey { mods, vk };
                if key.is_valid() {
                    let full = self.record.take()?;
                    cx.cmds.push(Cmd::SetHotkey { full, key });
                }
            }
            WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => {
                let _ = unsafe { PostMessageW(Some(self.view.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            WM_SETCURSOR if l.0 as u32 & 0xFFFF == HTCLIENT => {
                set_cursor(Some(if self.view.hover.is_some() { IDC_HAND } else { IDC_ARROW }))
            }
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                let hit = self.view.mouse(msg, l);
                if msg == WM_LBUTTONUP {
                    let was = self.record;
                    self.stop_recording(cx);
                    match hit {
                        Some(Hit::Pane(i)) => self.pane = i,
                        Some(Hit::Record(full)) if was != Some(full) => {
                            self.record = Some(full);
                            cx.hotkey_error = None;
                            cx.cmds.push(Cmd::SuspendHotkeys(true));
                        }
                        Some(Hit::Sound) => cx.cmds.push(Cmd::SetSound(!cx.settings.sound)),
                        Some(Hit::Autostart) => cx.cmds.push(Cmd::SetAutostart(!cx.autostart)),
                        Some(Hit::Lang(l)) if l != cx.settings.lang => cx.cmds.push(Cmd::SetLang(l)),
                        Some(Hit::Feature(f)) => cx.cmds.push(Cmd::SetHidden(cx.settings.hidden.toggled(f))),
                        Some(Hit::Limit(n)) => cx.cmds.push(Cmd::SetLimit(n)),
                        Some(Hit::Library) => cx.cmds.push(Cmd::ShowLibrary),
                        Some(Hit::Clear) => cx.cmds.push(Cmd::AskToClear(self.view.hwnd)),
                        Some(Hit::ChangeFolder) => cx.cmds.push(Cmd::MoveHistory { owner: self.view.hwnd, default: false }),
                        Some(Hit::DefaultFolder) => cx.cmds.push(Cmd::MoveHistory { owner: self.view.hwnd, default: true }),
                        Some(Hit::ShowAll) => cx.cmds.push(Cmd::SetHidden(Hidden::default())),
                        Some(Hit::AutoUpdate) => cx.cmds.push(Cmd::SetAutoUpdate(!cx.settings.auto_update)),
                        Some(Hit::PauseInGames) => cx.cmds.push(Cmd::SetPauseInGames(!cx.settings.pause_in_games)),
                        Some(Hit::Update) if cx.update.found.is_some() => cx.cmds.push(Cmd::InstallUpdate),
                        Some(Hit::Update) => cx.cmds.push(Cmd::CheckUpdate),
                        Some(Hit::News) => cx.cmds.push(Cmd::ShowNews),
                        Some(Hit::Restore) => cx.cmds.push(Cmd::RestoreDefaults),
                        _ => {}
                    }
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// Leaves out folders after the drive until it fits.
fn short_path(path: &str, fits: impl Fn(&str) -> bool) -> String {
    let parts: Vec<_> = path.split('\\').collect();
    let mut short = path.to_string();
    for skip in 2..parts.len() {
        if fits(&short) {
            break;
        }
        short = format!("{}\\…\\{}", parts[0], parts[skip..].join("\\"));
    }
    short
}

fn draw_prefs(cx: &Ctx, pane: usize, record: Option<bool>, d: &Painter, hits: &mut Vec<(R, Hit)>, hover: Option<Hit>) {
    let t = theme(cx);
    d.clear(t.bg);
    draw_brand(d, r(16.0, 18.0, 44.0, 44.0));
    d.text("SnapClip", r(72.0, 17.0, 130.0, 24.0), ty(17.0).bold(), t.text, 1.0);
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    let vw = cx.gfx.text_width(version, ty(11.5)) + 8.0;
    d.text(version, r(72.0, 42.0, vw, 18.0), ty(11.5), t.dim, 1.0);
    let news = tr("更新内容", "What's New");
    let link = r(72.0 + vw, 42.0, cx.gfx.text_width(news, ty(11.5).bold()) + 2.0, 18.0);
    d.text(news, link, ty(11.5).bold(), t.strong, if hover == Some(Hit::News) { 0.7 } else { 1.0 });
    hits.push((link, Hit::News));
    for (i, (icon, name)) in PANES.into_iter().enumerate() {
        let b = r(12.0, 82.0 + i as f32 * 38.0, SIDE - 24.0, 34.0);
        let on = i == pane;
        if on {
            d.round(b, 8.0, if cx.dark { t.line } else { t.dim }, 1.0);
        } else if hover == Some(Hit::Pane(i)) {
            d.round(b, 8.0, t.porcelain, 1.0);
        }
        let ink = if on { 0xE9E6DF } else { t.text };
        d.icon(icon, r(b.x + 11.0, b.y + 9.0, 16.0, 16.0), ink, 1.0, 1.4);
        d.text(name.get(), r(b.x + 38.0, b.y, 120.0, 34.0), ty(13.0).bold(), ink, 1.0);
        hits.push((b, Hit::Pane(i)));
    }
    let card = r(12.0, PREFS.1 - 92.0, SIDE - 24.0, 76.0);
    d.round(card, 12.0, t.surface, 1.0);
    d.round_frame(card, 12.0, t.line, 1.0, 1.0);
    let (msg, err) = &cx.status;
    d.disc(p(card.x + 16.0, card.y + 19.0), 3.5, if *err { t.strong } else { ACCENT }, 1.0);
    d.text(if *err { tr("需要处理", "Needs Attention") } else { tr("运行正常", "Running") }, r(card.x + 26.0, card.y + 9.0, 130.0, 20.0), ty(12.0).bold(), if *err { t.strong } else { t.text }, 1.0);
    let body = r(card.x + 12.0, card.y + 32.0, card.w - 24.0, 36.0);
    d.clip(body, || d.text(msg, body, ty(11.5).wrap(), t.dim, 1.0));
    d.rect(r(SIDE, 0.0, 1.0, PREFS.1), t.line, 1.0);

    let x = SIDE + 28.0;
    let w = PREFS.0 - x - 28.0;
    let section = |y: f32, title: &str, h: f32| {
        d.text(title, r(x + 4.0, y, w, 20.0), ty(12.0).bold(), t.dim, 1.0);
        let b = r(x, y + 26.0, w, h);
        d.round(b, 12.0, t.surface, 1.0);
        d.round_frame(b, 12.0, t.line, 1.0, 1.0);
        b
    };
    // `right` is the width taken by the control at the end of the row.
    let row = |b: R, i: usize, title: &str, sub: &str, right: f32| {
        let y = b.y + i as f32 * 62.0;
        if i > 0 {
            d.rect(r(b.x + 1.0, y, b.w - 2.0, 1.0), t.line, 0.55);
        }
        d.text(title, r(b.x + 16.0, y + 11.0, 280.0, 20.0), ty(13.0).bold(), t.text, 1.0);
        d.text(sub, r(b.x + 16.0, y + 32.0, b.w - right - 32.0, 18.0), ty(11.5), t.dim, 1.0);
        y
    };
    let switch = |b: R, y: f32, on: bool| {
        let s = r(b.right() - 60.0, y + 19.0, 44.0, 24.0);
        d.round(s, 12.0, if on { ACCENT } else { t.line }, 1.0);
        d.disc(p(if on { s.right() - 12.0 } else { s.x + 12.0 }, s.center().y), 9.0, WHITE, 1.0);
    };
    match pane {
        0 => {
            let b = section(24.0, tr("截图快捷键", "Screenshot Shortcuts"), 124.0);
            for (i, (full, title, sub, key)) in [
                (false, tr("选区或窗口", "Region or Window"), tr("拖动框选，或点一下鼠标下的窗口。", "Drag to select, or click the window under the mouse."), cx.settings.region),
                (true, tr("主显示器", "Main Display"), tr("冻结主显示器，在原位置编辑整屏。", "Freeze the main display and edit it in place."), cx.settings.screen),
            ]
            .into_iter()
            .enumerate()
            {
                let y = row(b, i, title, sub, 142.0);
                let on = record == Some(full);
                let cap = r(b.right() - 146.0, y + 15.0, 130.0, 32.0);
                let hot = hover == Some(Hit::Record(full));
                d.round(cap, 7.0, if on { ACCENT } else { t.bg }, if on { 0.16 } else { 1.0 });
                d.round_frame(cap, 7.0, if on || hot { ACCENT } else { t.line }, 1.0, if on { 1.5 } else { 1.0 });
                let label = if on { tr("按下新组合…", "Press shortcut…").to_string() } else { key.display() };
                let ty = if on { ty(12.0) } else { ty(12.0).font(Font::Mono) };
                d.text(&label, cap, ty.center(), if on { ACCENT } else { t.text }, 1.0);
                hits.push((cap, Hit::Record(full)));
            }
            let note = tr("单击快捷键框后按下新组合，按 Esc 取消。需要包含 Ctrl、Alt、Shift 或 Win；PrtSc 可以单独使用。", "Click a shortcut, then press the new keys. Press Esc to cancel. Include Ctrl, Alt, Shift or Win; PrtSc also works on its own.");
            let (text, ink) = match &cx.hotkey_error {
                Some(e) => (e.as_str(), t.strong),
                None => (note, t.dim),
            };
            d.text(text, r(x + 4.0, b.bottom() + 12.0, w - 8.0, 44.0), ty(12.0).wrap(), ink, 1.0);
            let b = section(246.0, tr("游戏", "Games"), 62.0);
            let y = row(b, 0, tr("全屏游戏时停用快捷键", "Turn Off in Full-Screen Games"), tr("退出或切出游戏后自动恢复。", "Shortcuts return when you leave the game."), 56.0);
            switch(b, y, cx.settings.pause_in_games);
            hits.push((r(b.x, y, b.w, 62.0), Hit::PauseInGames));
        }
        1 => {
            // Two columns, with a line below each row but the last.
            const ROW: f32 = 38.0;
            let mut y = 24.0;
            for (title, features) in [(tr("标注工具", "Drawing Tools"), &DRAWING[..]), (tr("其他功能", "Other Features"), &OTHERS[..])] {
                let b = section(y, title, features.len().div_ceil(2) as f32 * ROW);
                for (i, &f) in features.iter().enumerate() {
                    let c = r(b.x + (i % 2) as f32 * b.w / 2.0, b.y + (i / 2) as f32 * ROW, b.w / 2.0, ROW);
                    if i > 1 {
                        d.rect(r(c.x + 1.0, c.y, c.w - 2.0, 1.0), t.line, 0.55);
                    }
                    let on = cx.settings.hidden.shows(f);
                    let alpha = if on { 1.0 } else { 0.55 };
                    d.icon(feature_icon(f), r(c.x + 16.0, c.y + 11.0, 16.0, 16.0), t.text, alpha, 1.4);
                    d.text(f.name().get(), r(c.x + 42.0, c.y, c.w - 106.0, ROW), ty(13.0), t.text, alpha);
                    switch(c, c.y - 12.0, on);
                    hits.push((c, Hit::Feature(f)));
                }
                d.rect(r(b.center().x, b.y + 1.0, 1.0, b.h - 2.0), t.line, 0.55);
                y = b.bottom() + 16.0;
            }
            let note = tr("关闭的功能不会出现在截图工具栏和屏幕顶部的切换条上，对应按键也会停用。选择、撤销、取消和完成始终显示。", "Hidden features leave the toolbar and the bar at the top of the screen, and their keys stop working. Select, Undo, Cancel and Done always stay.");
            let changed = cx.settings.hidden != Hidden::default();
            let label = tr("全部显示", "Show All");
            let bw = cx.gfx.text_width(label, ty(12.0)) + 24.0;
            d.text(note, r(x + 4.0, y - 4.0, w - bw - 24.0, 56.0), ty(12.0).wrap(), t.dim, 1.0);
            if changed {
                let btn = r(x + w - bw, y, bw, 32.0);
                let hot = hover == Some(Hit::ShowAll);
                d.round(btn, 7.0, if hot { t.porcelain } else { t.bg }, 1.0);
                d.round_frame(btn, 7.0, if hot { ACCENT } else { t.line }, 1.0, 1.0);
                d.text(label, btn, ty(12.0).center(), t.text, 1.0);
                hits.push((btn, Hit::ShowAll));
            }
        }
        2 => {
            let b = section(24.0, tr("行为", "Behavior"), 186.0);
            for (i, (hit, on, title, sub)) in [
                (Hit::Sound, cx.settings.sound, tr("播放截图音效", "Play Sound"), tr("截图复制成功后播放快门声。", "Play a shutter sound after copying.")),
                (Hit::Autostart, cx.autostart, tr("登录时启动", "Launch at Login"), tr("登录 Windows 后自动在托盘运行。", "Start in the tray when you sign in to Windows.")),
            ]
            .into_iter()
            .enumerate()
            {
                let y = row(b, i, title, sub, 56.0);
                switch(b, y, on);
                hits.push((r(b.x, y, b.w, 62.0), hit));
            }
            let y = row(b, 2, tr("语言", "Language"), tr("切换后立即生效。", "Changes take effect right away."), 210.0);
            let mut right = b.right() - 16.0;
            for l in Lang::ALL.into_iter().rev() {
                let on = l == cx.settings.lang;
                let bw = cx.gfx.text_width(l.name(), ty(12.0).bold()) + 18.0;
                let btn = r(right - bw, y + 15.0, bw, 32.0);
                let hot = hover == Some(Hit::Lang(l));
                d.round(btn, 7.0, if on { ACCENT } else { t.bg }, if on { 0.16 } else { 1.0 });
                d.round_frame(btn, 7.0, if on || hot { ACCENT } else { t.line }, 1.0, if on { 1.5 } else { 1.0 });
                let style = if on { ty(12.0).bold() } else { ty(12.0) };
                d.text(l.name(), btn, style.center(), t.text, 1.0);
                hits.push((btn, Hit::Lang(l)));
                right -= bw + 6.0;
            }
            let b = section(260.0, tr("默认设置", "Defaults"), 62.0);
            let y = row(b, 0, tr("恢复快捷键与音效", "Restore Shortcuts and Sound"), tr("不影响登录启动和截图历史。", "Your other settings and history stay."), 108.0);
            let label = tr("恢复默认", "Restore");
            let bw = cx.gfx.text_width(label, ty(12.0)) + 42.0;
            let btn = r(b.right() - 16.0 - bw, y + 15.0, bw, 32.0);
            let hot = hover == Some(Hit::Restore);
            d.round(btn, 7.0, if hot { t.porcelain } else { t.bg }, 1.0);
            d.round_frame(btn, 7.0, if hot { ACCENT } else { t.line }, 1.0, 1.0);
            d.icon(icons::RESET, r(btn.x + 11.0, btn.y + 9.5, 13.0, 13.0), t.text, 1.0, 1.3);
            d.text(label, r(btn.x + 30.0, btn.y, 64.0, 32.0), ty(12.0), t.text, 1.0);
            hits.push((btn, Hit::Restore));

            let b = section(370.0, tr("更新", "Updates"), 124.0);
            let y = row(b, 0, tr("自动更新", "Automatic Updates"), tr("跟随 GitHub 上发布的新版本，空闲时安装。", "Install new versions from GitHub when idle."), 56.0);
            switch(b, y, cx.settings.auto_update);
            hits.push((r(b.x, y, b.w, 62.0), Hit::AutoUpdate));
            let label = if cx.update.found.is_some() { tr("更新并重启", "Update and Restart") } else { tr("检查更新", "Check for Updates") };
            let bw = (cx.gfx.text_width(label, ty(12.0)) + 24.0).max(96.0);
            let y = row(b, 1, &trf!("当前版本 v{}", "Current Version v{}", env!("CARGO_PKG_VERSION")), cx.update.status.get(), bw + 12.0);
            let btn = r(b.right() - 16.0 - bw, y + 15.0, bw, 32.0);
            let hot = hover == Some(Hit::Update) && !cx.update.busy;
            d.round(btn, 7.0, if hot { t.porcelain } else { t.bg }, 1.0);
            d.round_frame(btn, 7.0, if hot { ACCENT } else { t.line }, 1.0, 1.0);
            d.text(label, btn, ty(12.0).center(), t.text, if cx.update.busy { 0.5 } else { 1.0 });
            hits.push((btn, Hit::Update));
        }
        3 => {
            let b = section(24.0, tr("历史截图", "History"), 186.0);
            let buttons = |hits: &mut Vec<(R, Hit)>, y: f32, all: &[(Hit, &str)]| {
                let mut right = b.right() - 16.0;
                for &(hit, label) in all {
                    let bw = cx.gfx.text_width(label, ty(12.0)) + 24.0;
                    let btn = r(right - bw, y + 15.0, bw, 32.0);
                    let hot = hover == Some(hit);
                    d.round(btn, 7.0, if hot { t.porcelain } else { t.bg }, 1.0);
                    d.round_frame(btn, 7.0, if hot { ACCENT } else { t.line }, 1.0, 1.0);
                    d.text(label, btn, ty(12.0).center(), t.text, 1.0);
                    hits.push((btn, hit));
                    right -= bw + 8.0;
                }
            };
            let y = row(b, 0, tr("保留张数", "Keep"), tr("超出后删掉最旧的。", "The oldest ones go first."), 260.0);
            let mut right = b.right() - 16.0;
            for n in Limit::ALL.into_iter().rev() {
                let on = n == cx.settings.limit;
                let name = if n.0 == 0 { tr("不限", "All").to_string() } else { n.0.to_string() };
                let bw = cx.gfx.text_width(&name, ty(12.0).bold()) + 20.0;
                let btn = r(right - bw, y + 15.0, bw, 32.0);
                let hot = hover == Some(Hit::Limit(n));
                d.round(btn, 7.0, if on { ACCENT } else { t.bg }, if on { 0.16 } else { 1.0 });
                d.round_frame(btn, 7.0, if on || hot { ACCENT } else { t.line }, 1.0, if on { 1.5 } else { 1.0 });
                d.text(&name, btn, if on { ty(12.0).bold() } else { ty(12.0) }.center(), t.text, 1.0);
                hits.push((btn, Hit::Limit(n)));
                right -= bw + 6.0;
            }
            let (count, bytes) = cx.stored;
            let y = row(b, 1, &trf!("已保存 {count} 张", "Screenshots: {count}"), &trf!("占用 {}", "Using {}", size_text(bytes)), 220.0);
            let clear = (Hit::Clear, tr("清空…", "Clear…"));
            let open = (Hit::Library, tr("打开截图仓库", "Open Library"));
            buttons(hits, y, &[clear, open][(count == 0) as usize..]);
            let place = &cx.place;
            let right = if place.chosen { 210.0 } else { 100.0 };
            let path = short_path(&place.path, |s| cx.gfx.text_width(s, ty(11.5)) <= b.w - right - 34.0 - if place.lost { 60.0 } else { 0.0 });
            let sub = match place {
                Place { moving: true, .. } => tr("正在搬移截图…", "Moving the screenshots…").to_string(),
                Place { lost: true, .. } => trf!("找不到 {path}", "Not found: {path}"),
                _ => path,
            };
            let y = row(b, 2, tr("保存位置", "Location"), &sub, right);
            let change = (Hit::ChangeFolder, tr("更改…", "Change…"));
            let reset = (Hit::DefaultFolder, tr("恢复默认", "Use Default"));
            if !place.moving {
                buttons(hits, y, &[change, reset][..1 + place.chosen as usize]);
            }
            let note = tr("截图是没有加密的图片文件，退出后还在。更换位置时，已有的截图会一起搬过去。调小张数后，下次截图时才会删掉多出的。", "Screenshots are image files, not encrypted, and stay after you quit. They move along when you change the location. After you lower the number, extra ones are deleted at the next screenshot.");
            d.text(note, r(x + 4.0, b.bottom() + 12.0, w - 8.0, 44.0), ty(12.0).wrap(), t.dim, 1.0);
        }
        _ => {
            let b = section(24.0, tr("本机处理", "On This PC"), 186.0);
            let history = if cx.place.chosen {
                (tr("历史截图在你选的文件夹", "History Is in the Folder You Chose"), tr("没有加密；同步或共享的文件夹里，别人也可能看到。", "Not encrypted. If it is synced or shared, others may see it."))
            } else {
                (tr("历史截图只在本机", "History Stays on This PC"), tr("存在当前用户的本地文件夹里，可以随时清空。", "In your local user folder. You can clear it at any time."))
            };
            for (i, (title, sub)) in [
                (tr("只为更新联网", "Online Only for Updates"), tr("只访问 GitHub，可关闭；没有账号、上传或统计。", "Only GitHub, and you can turn it off. No account, uploads or tracking.")),
history,
                (tr("链接由你决定", "You Decide About Links"), tr("二维码内容先预览，只有你点击后才打开网页。", "QR codes show a preview first. Pages open only when you click.")),
            ]
            .into_iter()
            .enumerate()
            {
                row(b, i, title, sub, 0.0);
            }
            let default = "%LOCALAPPDATA%\\SnapClip\\History";
            let path = if cx.place.chosen { short_path(&cx.place.path, |s| cx.gfx.text_width(s, ty(12.0)) <= 260.0) } else { default.into() };
            let note = trf!("历史截图在 {path}，没有加密。点保存的截图和录屏存到桌面。设置在注册表 HKCU\\Software\\SnapClip。", "The history is in {path}, not encrypted. Saved screenshots and recordings go to the desktop, settings to the registry under HKCU\\Software\\SnapClip.");
            d.text(&note, r(x + 4.0, b.bottom() + 12.0, w - 8.0, 44.0), ty(12.0).wrap(), t.dim, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_paths() {
        let path = r"D:\Work\2026\Pictures\SnapClip";
        assert_eq!(short_path(path, |_| true), path);
        assert_eq!(short_path(path, |s| s.chars().count() <= 25), r"D:\…\Pictures\SnapClip");
        assert_eq!(short_path(path, |_| false), r"D:\…\SnapClip");
        assert_eq!(short_path(r"D:\", |_| false), r"D:\");
    }
}
