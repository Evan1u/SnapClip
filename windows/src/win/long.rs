//! Long screenshots: the user scrolls the live window, or lets us do it, and
//! frames are joined on the fly. A thin frame marks the area and a small bar
//! next to it shows the result so far.

use super::gfx::*;
use super::panel::{theme, Hit, View};
use super::sys::{self, Monitor};
use super::{create_window, icons, invalidate, set_cursor, Cmd, Ctx};
use crate::core::geom::*;
use crate::core::history::Stamp;
use crate::core::image::Image;
use crate::core::layout;
use crate::core::stitch::{Step, Stitcher};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::*;

const TICK: usize = 1;
/// Ticks without movement before the page counts as settled.
const SETTLED: u32 = 4;
const BAR: (f32, f32) = (204.0, 356.0);
const MAX_ROWS: usize = 30000;
const MAX_PIXELS: usize = 64 << 20;

struct Auto {
    notches: i32,
    still: u32,
    moved: i32,
    /// Scroll steps in a row that changed nothing.
    fails: u32,
    lost: u32,
}

pub struct Long {
    area: RECT,
    k: f32,
    frame: HWND,
    view: View,
    stitch: Stitcher,
    pub stamp: Stamp,
    msg: (&'static str, bool),
    preview: Image,
    auto: Option<Auto>,
    full: bool,
}

impl Drop for Long {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.frame);
        }
    }
}

const HINT: (&str, bool) = ("请滚动页面，完成后按回车", false);

impl Long {
    /// `first` is the frozen picture of `area`, so the result starts with
    /// exactly what was selected.
    pub fn start(first: Image, area: RECT, mon: &Monitor, stamp: Stamp) -> Option<Long> {
        let k = mon.scale;
        let max = MAX_ROWS.min(MAX_PIXELS / first.w as usize);
        let stitch = Stitcher::new(&first, (20.0 * k) as u32, max);

        let t = (2.0 * k).round() as i32;
        let rc = RECT { left: area.left - t, top: area.top - t, right: area.right + t, bottom: area.bottom + t };
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
        let frame = create_window(ex, WS_POPUP, rc, None).ok()?;
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        unsafe {
            let _ = SetLayeredWindowAttributes(frame, COLORREF(0), 255, LWA_ALPHA);
            // Only the border exists; the hole is not part of the window.
            let ring = CreateRectRgn(0, 0, w, h);
            let hole = CreateRectRgn(t, t, w - t, h - t);
            CombineRgn(Some(ring), Some(ring), Some(hole), RGN_DIFF);
            let _ = DeleteObject(hole.into());
            // The system owns the region from here on.
            SetWindowRgn(frame, Some(ring), false);
        }

        let (b, inside) = layout::beside(sys::rect_of(area), sys::rect_of(mon.work), BAR.0 * k, BAR.1 * k, 12.0 * k);
        let rc = RECT { left: b.x as i32, top: b.y as i32, right: b.right() as i32, bottom: b.bottom() as i32 };
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(bar) = create_window(ex, WS_POPUP, rc, None) else {
            unsafe {
                let _ = DestroyWindow(frame);
            }
            return None;
        };
        let mut long = Long {
            area, k, frame, view: View::new(bar), stitch, stamp, msg: HINT,
            preview: Image::new(1, 1), auto: None, full: false,
        };
        long.update_preview();
        unsafe {
            if inside {
                // No room next to the area: keep the bar out of the picture.
                let _ = SetWindowDisplayAffinity(bar, WDA_EXCLUDEFROMCAPTURE);
            }
            let _ = ShowWindow(frame, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
            SetTimer(Some(bar), TICK, 40, None);
        }
        Some(long)
    }

    pub fn is(&self, hwnd: HWND) -> bool {
        hwnd == self.frame || hwnd == self.view.hwnd
    }

    /// Takes in what is on screen now, removes the windows, returns the picture.
    pub fn finish(mut self) -> (Image, Stamp) {
        if !self.full {
            if let Some(img) = sys::capture(self.area) {
                self.stitch.push(&img);
            }
        }
        let empty = Stitcher::new(&Image::new(1, 1), 0, 1);
        (std::mem::replace(&mut self.stitch, empty).finish(), self.stamp)
    }

    fn update_preview(&mut self) {
        let (w, h) = (180.0 * self.k, 212.0 * self.k);
        let (_, end) = self.stitch.viewport();
        let width = (self.area.right - self.area.left) as f32;
        let rows = ((h / w * width) as usize).max(1);
        let start = end.saturating_sub(rows);
        self.preview = self.stitch.slice(start, (start + rows).min(self.stitch.rows())).thumbnail(w as u32, h as u32);
    }

    fn tick(&mut self) {
        if self.full {
            return;
        }
        let Some(img) = sys::capture(self.area) else { return };
        let step = self.stitch.push(&img);
        let old = self.msg;
        match step {
            Step::Moved(_) => self.msg = HINT,
            Step::Lost => self.msg = ("滚动太快，请往回滚一点", true),
            Step::Full => {
                self.full = true;
                self.auto = None;
                self.msg = ("已到最大长度，请点完成", false);
            }
            Step::Still => {
                if self.msg.1 {
                    self.msg = HINT;
                }
            }
        }
        if matches!(step, Step::Moved(_) | Step::Full) {
            self.update_preview();
            invalidate(self.view.hwnd);
        }
        self.auto_scroll(step);
        if self.msg != old {
            invalidate(self.view.hwnd);
        }
    }

    fn toggle_auto(&mut self) {
        if self.auto.take().is_some() || self.full {
            return;
        }
        // The wheel goes to whatever is under the cursor.
        unsafe {
            let _ = SetCursorPos((self.area.left + self.area.right) / 2, (self.area.top + self.area.bottom) / 2);
        }
        self.auto = Some(Auto { notches: 1, still: 0, moved: 0, fails: 0, lost: 0 });
        self.msg = ("正在自动滚动，移开鼠标停止", false);
    }

    fn auto_scroll(&mut self, step: Step) {
        let Some(a) = &mut self.auto else { return };
        let mut c = POINT::default();
        let _ = unsafe { GetCursorPos(&mut c) };
        if !sys::rect_of(self.area).contains(p(c.x as f32, c.y as f32)) {
            self.auto = None;
            self.msg = HINT;
            return;
        }
        self.msg = ("正在自动滚动，移开鼠标停止", false);
        match step {
            Step::Moved(d) => {
                a.moved += d;
                (a.still, a.lost) = (0, 0);
            }
            Step::Still => a.still += 1,
            _ => {
                (a.still, a.lost) = (0, a.lost + 1);
                if a.lost > 25 {
                    self.auto = None;
                    self.msg = ("画面接不上，请手动往回滚一点", true);
                }
                return;
            }
        }
        if a.still < SETTLED {
            return;
        }
        if a.moved == 0 {
            a.fails += 1;
            if a.fails > 3 {
                self.auto = None;
                self.msg = ("已滚动到底，请点完成", false);
                return;
            }
        } else {
            // Aim for a third of the area per step, so frames always overlap.
            let per_notch = (a.moved as f32 / a.notches as f32).max(1.0);
            let height = (self.area.bottom - self.area.top) as f32;
            a.notches = (height / 3.0 / per_notch).clamp(1.0, 8.0) as i32;
            a.fails = 0;
        }
        (a.still, a.moved) = (0, 0);
        sys::wheel(-a.notches);
    }

    pub(super) fn handle(&mut self, cx: &mut Ctx, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if hwnd == self.frame {
            if msg != WM_PAINT {
                return None;
            }
            unsafe {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let accent = CreateSolidBrush(COLORREF(0x4865E9));
                FillRect(dc, &ps.rcPaint, accent);
                let _ = DeleteObject(accent.into());
                let _ = EndPaint(hwnd, &ps);
            }
            return Some(LRESULT(0));
        }
        match msg {
            WM_PAINT => {
                let mut view = std::mem::replace(&mut self.view, View::new(HWND::default()));
                view.paint(cx, |d, hits, hover, _| self.draw(cx, d, hits, hover));
                self.view = view;
                unsafe {
                    let _ = ValidateRect(Some(hwnd), None);
                }
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            // Scrolling and typing must keep going to the captured window.
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_TIMER if w.0 == TICK => self.tick(),
            WM_SETCURSOR => set_cursor(Some(if self.view.hover.is_some() { IDC_HAND } else { IDC_ARROW })),
            WM_CLOSE => cx.cmds.push(Cmd::LongCancel),
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                match self.view.mouse(msg, l) {
                    Some(Hit::LongAuto) => self.toggle_auto(),
                    Some(Hit::LongCancel) => cx.cmds.push(Cmd::LongCancel),
                    Some(Hit::LongDone) => cx.cmds.push(Cmd::LongDone),
                    _ => {}
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn draw(&self, cx: &Ctx, d: &Painter, hits: &mut Vec<(R, Hit)>, hover: Option<Hit>) {
        let t = theme(cx);
        d.clear(t.bg);
        d.round_frame(r(0.0, 0.0, BAR.0, BAR.1), 0.0, t.line, 1.0, 1.0);
        let title = if self.auto.is_some() { "自动滚动中" } else { "长截图" };
        d.text(title, r(12.0, 8.0, 90.0, 20.0), ty(12.5).bold(), t.text, 1.0);
        let size = format!("{} × {}", self.preview_width(), self.stitch.rows());
        d.text(&size, r(82.0, 8.0, 110.0, 20.0), ty(11.0).right(), t.dim, 1.0);

        let slot = r(12.0, 34.0, 180.0, 212.0);
        d.round(slot, 6.0, t.porcelain, 1.0);
        let (w, h) = (self.preview.w as f32 / self.k, self.preview.h as f32 / self.k);
        d.image(&self.preview, r(slot.center().x - w / 2.0, slot.bottom() - h, w, h), None, true);
        d.round_frame(slot, 6.0, t.line, 1.0, 1.0);

        let (msg, err) = self.msg;
        d.text(msg, r(6.0, 250.0, BAR.0 - 12.0, 20.0), ty(11.5).center(), if err { t.strong } else { t.dim }, 1.0);
        let mut button = |b: R, hit: Hit, icon: &'static str, label: &str, main: bool| {
            let hot = hover == Some(hit);
            let bg = if main { if hot { 0xC84D36 } else { ACCENT } } else { t.porcelain };
            let ink = if main { WHITE } else { t.text };
            d.round(b, 7.0, bg, 1.0);
            if !main {
                d.round_frame(b, 7.0, if hot { ACCENT } else { t.line }, 1.0, 1.0);
            }
            let tw = cx.gfx.text_width(label, ty(12.0));
            let x = b.center().x - (tw + 18.0) / 2.0;
            d.icon(icon, r(x, b.center().y - 6.5, 13.0, 13.0), ink, 1.0, 1.4);
            d.text(label, r(x + 18.0, b.y, tw + 4.0, b.h), ty(12.0), ink, 1.0);
            hits.push((b, hit));
        };
        let auto = if self.auto.is_some() { "停止滚动" } else { "自动滚动" };
        button(r(12.0, 276.0, 180.0, 30.0), Hit::LongAuto, icons::LONG, auto, false);
        button(r(12.0, 312.0, 86.0, 32.0), Hit::LongCancel, icons::CLOSE, "取消", false);
        button(r(106.0, 312.0, 86.0, 32.0), Hit::LongDone, icons::CHECK, "完成", true);
    }

    fn preview_width(&self) -> i32 {
        self.area.right - self.area.left
    }
}
