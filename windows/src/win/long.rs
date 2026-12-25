//! Long screenshots: the user scrolls the live window, or lets us do it, and
//! frames are joined on the fly. A thin frame marks the area; next to it float
//! a bare preview of the result so far and three buttons.

use super::gfx::*;
use super::panel::{Hit, View};
use super::sys::{self, Monitor};
use super::{create_window, icons, set_cursor, Cmd, Ctx};
use crate::core::geom::*;
use crate::core::history::Stamp;
use crate::core::image::Image;
use crate::core::lang::Text;
use crate::core::layout;
use crate::core::stitch::{Step, Stitcher};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::*;

const TICK: usize = 1;
/// Ticks without movement before the page counts as settled.
const SETTLED: u32 = 4;
/// Window size including room for shadows. It is lower where space is short.
const SIZE: (f32, f32) = (200.0, 496.0);
const MIN_HEIGHT: f32 = 200.0;
const PREVIEW_W: f32 = 176.0;
/// Everything in the window that is not the preview.
const AROUND: f32 = 76.0;
/// Space for the hint under the buttons, needed only below the area.
const HINT_H: f32 = 34.0;
const BUTTON: f32 = 40.0;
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
    /// Height of the preview window in display-independent units.
    height: f32,
    /// Below the area: start at its edge and grow downwards.
    hangs: bool,
    frame: HWND,
    view: View,
    stitch: Stitcher,
    /// The latest capture.
    seen: Image,
    pub stamp: Stamp,
    /// Shown above the preview while there is something to say.
    msg: Option<(Text, bool)>,
    preview: Image,
    /// The buttons could not be kept out of the picture and are hidden.
    pub keys_only: bool,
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

/// A thin border around the area, which itself stays free for the mouse.
pub(super) fn ring(area: RECT, k: f32) -> Option<HWND> {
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
        let _ = ShowWindow(frame, SW_SHOWNOACTIVATE);
    }
    Some(frame)
}

pub(super) fn paint_ring(hwnd: HWND, msg: u32, color: u32) -> Option<LRESULT> {
    if msg != WM_PAINT {
        return None;
    }
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        // GDI has red and blue the other way round.
        let brush = CreateSolidBrush(COLORREF((color & 0xFF) << 16 | color & 0xFF00 | color >> 16));
        FillRect(dc, &ps.rcPaint, brush);
        let _ = DeleteObject(brush.into());
        let _ = EndPaint(hwnd, &ps);
    }
    Some(LRESULT(0))
}

const HINT: Option<(Text, bool)> = Some((Text("滚动页面，回车完成", "Scroll, then press Enter"), false));
const AUTO: Option<(Text, bool)> = Some((Text("自动滚动中，移开鼠标停止", "Move the mouse to stop"), false));

impl Long {
    /// `first` is the frozen picture of `area`, so the result starts with
    /// exactly what was selected.
    pub fn start(first: Image, area: RECT, mon: &Monitor, stamp: Stamp, cx: &Ctx) -> Option<Long> {
        let k = mon.scale;
        let max = MAX_ROWS.min(MAX_PIXELS / first.w as usize);
        let stitch = Stitcher::new(&first, (20.0 * k) as u32, max);

        let frame = ring(area, k)?;

        // Shadows may lie over the gap, so the visible parts end up closer.
        let (b, inside) = layout::beside(
            sys::rect_of(area), sys::rect_of(mon.work), SIZE.0 * k, SIZE.1 * k, MIN_HEIGHT * k, 4.0 * k,
        );
        let rc = RECT { left: b.x as i32, top: b.y as i32, right: b.right() as i32, bottom: b.bottom() as i32 };
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
        let Ok(bar) = create_window(ex, WS_POPUP, rc, None) else {
            unsafe {
                let _ = DestroyWindow(frame);
            }
            return None;
        };
        let mut long = Long {
            area, k, height: b.h / k, hangs: b.y >= area.bottom as f32, frame, view: View::new(bar), stitch, seen: first, stamp, msg: HINT,
            preview: Image::new(1, 1), keys_only: false, auto: None, full: false,
        };
        long.update_preview();
        long.redraw(cx);
        unsafe {
            // No room next to the area: keep the preview out of the picture.
            // Before Windows 10 2004 that is impossible, so do without it.
            long.keys_only = inside && SetWindowDisplayAffinity(bar, WDA_EXCLUDEFROMCAPTURE).is_err();
            if !long.keys_only {
                let _ = ShowWindow(bar, SW_SHOWNOACTIVATE);
            }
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
            if let Some(img) = self.look() {
                self.stitch.push(&img);
            }
        }
        let empty = Stitcher::new(&Image::new(1, 1), 0, 1);
        (std::mem::replace(&mut self.stitch, empty).finish(), self.stamp)
    }

    fn update_preview(&mut self) {
        let (w, h) = (PREVIEW_W * self.k, (self.height - AROUND - if self.hangs { HINT_H } else { 0.0 }) * self.k);
        let (_, end) = self.stitch.viewport();
        let width = (self.area.right - self.area.left) as f32;
        let rows = ((h / w * width) as usize).max(1);
        let start = end.saturating_sub(rows);
        self.preview = self.stitch.slice(start, (start + rows).min(self.stitch.rows())).thumbnail(w as u32, h as u32);
    }

    /// Captures the area. A window in the middle of repainting shows new content
    /// above old, which would be joined in the wrong place. So once something
    /// changes, wait for the next screen refresh until it holds still, but not
    /// for long: smooth scrolling and videos never do.
    fn look(&mut self) -> Option<Image> {
        let mut img = sys::capture(self.area)?;
        if img != self.seen {
            for _ in 0..3 {
                let _ = unsafe { DwmFlush() };
                let next = sys::capture(self.area)?;
                let still = next == img;
                img = next;
                if still {
                    break;
                }
            }
            self.seen = img.clone();
        }
        Some(img)
    }

    fn tick(&mut self, cx: &Ctx) {
        if self.full {
            return;
        }
        let Some(img) = self.look() else { return };
        let step = self.stitch.push(&img);
        let old = self.msg;
        match step {
            Step::Moved(_) => self.msg = None,
            Step::Lost => self.msg = Some((Text("滚太快了，请往回滚一点", "Too fast, scroll back a little"), true)),
            Step::Full => {
                self.full = true;
                self.auto = None;
                self.msg = Some((Text("已到最大长度", "Maximum length reached"), false));
            }
            Step::Still => {
                if self.msg.is_some_and(|m| m.1) {
                    self.msg = None;
                }
            }
        }
        if matches!(step, Step::Moved(_) | Step::Full) {
            self.update_preview();
        }
        self.auto_scroll(step);
        if self.msg != old || matches!(step, Step::Moved(_) | Step::Full) {
            self.redraw(cx);
        }
    }

    fn toggle_auto(&mut self) {
        if self.auto.take().is_some() {
            self.msg = None;
            return;
        }
        if self.full {
            return;
        }
        // The wheel goes to whatever is under the cursor.
        unsafe {
            let _ = SetCursorPos((self.area.left + self.area.right) / 2, (self.area.top + self.area.bottom) / 2);
        }
        self.auto = Some(Auto { notches: 1, still: 0, moved: 0, fails: 0, lost: 0 });
        self.msg = AUTO;
    }

    fn auto_scroll(&mut self, step: Step) {
        let Some(a) = &mut self.auto else { return };
        let mut c = POINT::default();
        let _ = unsafe { GetCursorPos(&mut c) };
        if !sys::rect_of(self.area).contains(p(c.x as f32, c.y as f32)) {
            self.auto = None;
            self.msg = None;
            return;
        }
        self.msg = AUTO;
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
                    self.msg = Some((Text("接不上了，请往回滚一点", "Lost, scroll back a little"), true));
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
                self.msg = Some((Text("已滚动到底", "Reached the end"), false));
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
            return paint_ring(hwnd, msg, ACCENT);
        }
        match msg {
            // Scrolling and typing must keep going to the captured window.
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_TIMER if w.0 == TICK => self.tick(cx),
            WM_SETCURSOR => set_cursor(Some(if self.view.hover.is_some() { IDC_HAND } else { IDC_ARROW })),
            WM_CLOSE => cx.cmds.push(Cmd::LongCancel),
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                let old = (self.view.hover, self.view.down);
                let hit = self.view.mouse(msg, l);
                match hit {
                    Some(Hit::LongAuto) => self.toggle_auto(),
                    Some(Hit::LongEdit) => cx.cmds.push(Cmd::LongEdit),
                    Some(Hit::LongCancel) => cx.cmds.push(Cmd::LongCancel),
                    Some(Hit::LongDone) => cx.cmds.push(Cmd::LongDone),
                    _ => {}
                }
                if hit.is_some() || old != (self.view.hover, self.view.down) {
                    self.redraw(cx);
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn redraw(&mut self, cx: &Ctx) {
        let (w, h) = ((SIZE.0 * self.k).round() as u32, (self.height * self.k).round() as u32);
        let mut hits = Vec::new();
        let img = cx.gfx.render(w, h, |d| {
            d.transform(scale_offset(self.k, 0.0, 0.0));
            self.draw(cx, d, &mut hits);
            Ok(())
        });
        if let Ok(img) = img {
            sys::show_layer(self.view.hwnd, &img);
            self.view.hits = hits;
        }
    }

    /// Everything stands on its own, without a panel behind it. The preview
    /// grows upwards so that the buttons stay put, except below the area,
    /// where that would leave a wide gap.
    fn draw(&self, cx: &Ctx, d: &Painter, hits: &mut Vec<(R, Hit)>) {
        let hover = self.view.hover;
        let (bg, fg) = if cx.dark { (0x2B2B2A, 0xFFFFFF) } else { (0xFFFFFF, 0x262625) };

        // Whole pixels, or the picture would be resampled again.
        let snap = |v: f32| (v * self.k).round() / self.k;
        let (w, h) = (self.preview.w as f32 / self.k, self.preview.h as f32 / self.k);
        let row = if self.hangs { 12.0 + h + 12.0 } else { self.height - 12.0 - BUTTON };
        let b = r(snap((SIZE.0 - w) / 2.0), snap(row - 12.0 - h), w, h);
        d.shadow(b, 1.0, 0.3);
        d.image(&self.preview, b, None, true);
        hits.push((b, Hit::LongAuto));

        let hint = if hover != Some(Hit::LongAuto) {
            self.msg
        } else if self.auto.is_some() {
            Some((Text("点击停止", "Click to stop"), false))
        } else {
            self.msg.filter(|m| m.1).or(Some((Text("点击预览自动滚动", "Click to auto-scroll"), false)))
        };
        if let Some((text, err)) = hint {
            let text = text.get();
            let w = cx.gfx.text_width(text, ty(12.0)) + 20.0;
            let y = if self.hangs {
                (row + BUTTON + 8.0).min(self.height - 30.0)
            } else {
                (b.y - 34.0).max(4.0)
            };
            let pill = r((SIZE.0 - w) / 2.0, y, w, 26.0);
            d.round(pill, 7.0, 0x1E1E1D, 0.94);
            d.text(text, pill, ty(12.0).center(), if err { 0xFF8A7A } else { WHITE }, 1.0);
        }

        let gap = 12.0;
        let mut x = (SIZE.0 - 3.0 * BUTTON - 2.0 * gap) / 2.0;
        for (hit, icon) in
            [(Hit::LongEdit, icons::PENCIL), (Hit::LongCancel, icons::CLOSE), (Hit::LongDone, icons::CHECK)]
        {
            let b = r(x, row, BUTTON, BUTTON);
            let (main, hot) = (hit == Hit::LongDone, hover == Some(hit));
            d.shadow(b, 10.0, 0.2);
            let fill = match (main, hot) {
                (true, false) => ACCENT,
                (true, true) => 0xC84D36,
                _ => bg,
            };
            d.round(b, 10.0, fill, 1.0);
            if hot && !main {
                d.round(b, 10.0, fg, 0.1);
            }
            d.icon(icon, b.inset(10.0), if main { WHITE } else { fg }, 0.95, 1.6);
            hits.push((b, hit));
            x += BUTTON + gap;
        }
    }
}
