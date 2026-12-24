//! Screenshots pinned above all other windows.
//!
//! Painted with plain GDI straight from the pixels, so a pin costs no more
//! memory than its image and nothing at all while it just sits there.

use super::sys::{self, Monitor};
use super::{create_window, key_down, set_cursor, Cmd, Ctx, Modal};
use crate::core::geom::*;
use crate::core::history::Stamp;
use crate::core::image::Image;
use crate::core::lang::tr;
use crate::trf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const ZOOM: (f32, f32) = (0.2, 5.0);
const LABEL_TIMER: usize = 1;
/// Side of the clickable corner of the close button, in units.
const CLOSE: f32 = 22.0;
/// COLORREF of the accent colour and of the border without focus.
const FOCUSED: COLORREF = COLORREF(0x4865E9);
const PLAIN: COLORREF = COLORREF(0x8A8A8A);

pub struct Pin {
    pub hwnd: HWND,
    pub img: Image,
    pub stamp: Stamp,
    /// Exact picture rectangle on the desktop, without the border.
    at: R,
    min_zoom: f32,
    alpha: f32,
    grab: Option<P>,
    label: String,
    focused: bool,
    /// Mouse over the close button, and pressed on it.
    hover: bool,
    press: bool,
}

impl Drop for Pin {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn cursor() -> P {
    let mut c = POINT::default();
    let _ = unsafe { GetCursorPos(&mut c) };
    p(c.x as f32, c.y as f32)
}

/// The window is one pixel larger on every side, for the border.
fn outer(at: R) -> RECT {
    let b = r(at.x.round(), at.y.round(), at.w.round().max(1.0), at.h.round().max(1.0)).inset(-1.0);
    RECT { left: b.x as i32, top: b.y as i32, right: b.right() as i32, bottom: b.bottom() as i32 }
}

/// Original size in the middle of the monitor, smaller if it does not fit.
pub fn centered(img: &Image, m: &Monitor) -> R {
    let work = sys::rect_of(m.work);
    let (w, h) = (img.w as f32, img.h as f32);
    let f = (work.w * 0.8 / w).min(work.h * 0.8 / h).min(1.0);
    let c = work.center();
    r((c.x - w * f / 2.0).round(), (c.y - h * f / 2.0).round(), w * f, h * f)
}

impl Pin {
    pub fn open(img: Image, at: R, stamp: Stamp) -> Option<Pin> {
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        let hwnd = create_window(ex, WS_POPUP, outer(at), None).ok()?;
        let min_zoom = ZOOM.0.min(at.w / img.w as f32);
        let pin = Pin {
            hwnd,
            img,
            stamp,
            at,
            min_zoom,
            alpha: 1.0,
            grab: None,
            label: String::new(),
            focused: true,
            hover: false,
            press: false,
        };
        unsafe {
            let on = BOOL::from(true);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &on as *const _ as *const _, 4);
            let _ = SetWindowTextW(hwnd, &HSTRING::from(tr("SnapClip 贴图", "SnapClip Pin")));
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Some(pin)
    }

    fn zoom(&self) -> f32 {
        self.at.w / self.img.w as f32
    }

    /// Shows a short message on the picture.
    pub fn say(&mut self, text: &str) {
        self.label = text.to_string();
        self.redraw();
        unsafe { SetTimer(Some(self.hwnd), LABEL_TIMER, 1100, None) };
    }

    fn redraw(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// Close button in window pixels: just inside the top left corner. Very
    /// small pins go without, there would be nothing left to drag.
    fn close_box(&self) -> Option<RECT> {
        let k = sys::scale_at(self.hwnd);
        if self.at.w < 32.0 * k || self.at.h < CLOSE * k {
            return None;
        }
        let (o, n) = (1 + (2.0 * k) as i32, (CLOSE * k).round() as i32);
        Some(RECT { left: o, top: o, right: o + n, bottom: o + n })
    }

    fn over_close(&self) -> bool {
        let (c, w) = (cursor(), outer(self.at));
        let (x, y) = (c.x as i32 - w.left, c.y as i32 - w.top);
        self.close_box().is_some_and(|b| (b.left..b.right).contains(&x) && (b.top..b.bottom).contains(&y))
    }

    fn set_hover(&mut self, on: bool) {
        if self.hover != on {
            self.hover = on;
            if let Some(b) = self.close_box() {
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&b), false);
                }
            }
        }
    }

    fn place(&self) {
        let b = outer(self.at);
        unsafe {
            let _ = SetWindowPos(self.hwnd, None, b.left, b.top, b.right - b.left, b.bottom - b.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    /// Scales around a desktop point, which stays over the same spot.
    pub fn set_zoom(&mut self, zoom: f32, about: P) {
        let side = self.img.w.max(self.img.h) as f32;
        let zoom = zoom.min(ZOOM.1).min(12000.0 / side).max(self.min_zoom).max(16.0 / side);
        let f = zoom / self.zoom();
        self.at = r(
            about.x - (about.x - self.at.x) * f,
            about.y - (about.y - self.at.y) * f,
            self.img.w as f32 * zoom,
            self.img.h as f32 * zoom,
        );
        self.place();
        self.say(&format!("{}%", (zoom * 100.0).round()));
    }

    pub fn reset(&mut self) {
        self.alpha = 1.0;
        self.apply_alpha();
        self.set_zoom(1.0, self.at.center());
    }

    fn apply_alpha(&self) {
        unsafe {
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), (self.alpha * 255.0).round() as u8, LWA_ALPHA);
        }
    }

    pub(super) fn handle(&mut self, cx: &mut Ctx, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let ctrl = key_down(VK_CONTROL);
        match msg {
            WM_PAINT => self.paint(),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SETCURSOR => {
                let on_close = self.grab.is_none() && self.over_close();
                set_cursor(Some(if on_close { IDC_HAND } else { IDC_SIZEALL }));
            }
            WM_ACTIVATE => {
                self.focused = w.0 & 0xFFFF != WA_INACTIVE as usize;
                self.redraw();
                return None;
            }
            WM_LBUTTONDOWN => {
                let c = cursor();
                self.press = self.over_close();
                self.grab = (!self.press).then(|| p(c.x - self.at.x, c.y - self.at.y));
                unsafe { SetCapture(self.hwnd) };
            }
            WM_MOUSEMOVE => {
                if let Some(g) = self.grab {
                    let c = cursor();
                    (self.at.x, self.at.y) = (c.x - g.x, c.y - g.y);
                    self.place();
                } else {
                    self.set_hover(self.over_close());
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = unsafe { TrackMouseEvent(&mut t) };
                }
            }
            WM_MOUSELEAVE => self.set_hover(false),
            WM_LBUTTONUP => {
                if self.press && self.over_close() {
                    cx.cmds.push(Cmd::PinClose(self.hwnd));
                }
                self.press = false;
                self.grab = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => (self.grab, self.press) = (None, false),
            WM_MOUSEWHEEL => {
                let notches = (w.0 >> 16) as u16 as i16 as f32 / WHEEL_DELTA as f32;
                if w.0 as u32 & MK_CONTROL_BIT != 0 {
                    self.alpha = (self.alpha + notches * 0.1).clamp(0.2, 1.0);
                    self.apply_alpha();
                    self.say(&trf!("不透明度 {}%", "Opacity {}%", (self.alpha * 100.0).round()));
                } else {
                    // Passing 100% stops there, where the picture is sharp.
                    let (old, mut new) = (self.zoom(), self.zoom() * 1.1f32.powf(notches));
                    if (old - 1.0) * (new - 1.0) < 0.0 && (old - 1.0).abs() > 0.001 {
                        new = 1.0;
                    }
                    self.set_zoom(new, cursor());
                }
            }
            WM_LBUTTONDBLCLK | WM_CLOSE => cx.cmds.push(Cmd::PinClose(self.hwnd)),
            WM_RBUTTONUP => cx.modal.push(Modal::PinMenu(self.hwnd)),
            WM_KEYDOWN => match VIRTUAL_KEY(w.0 as u16) {
                VK_ESCAPE => cx.cmds.push(Cmd::PinClose(self.hwnd)),
                VK_C if ctrl => cx.cmds.push(Cmd::PinCopy(self.hwnd)),
                VK_S if ctrl => cx.cmds.push(Cmd::PinSave(self.hwnd)),
                _ => return None,
            },
            WM_TIMER if w.0 == LABEL_TIMER => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), LABEL_TIMER);
                }
                self.label.clear();
                self.redraw();
            }
            _ => return None,
        }
        let _ = l;
        Some(LRESULT(0))
    }

    fn paint(&self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut rc);
            let border = CreateSolidBrush(if self.focused { FOCUSED } else { PLAIN });
            FrameRect(dc, &rc, border);
            let _ = DeleteObject(border.into());
            if !self.label.is_empty() {
                self.paint_label(dc);
            }
            if let Some(b) = self.close_box() {
                self.paint_close(dc, &rc, b);
            }
            self.paint_picture(dc, &rc);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    unsafe fn paint_picture(&self, dc: HDC, rc: &RECT) {
        unsafe {
            let (w, h) = (rc.right - 2, rc.bottom - 2);
            let same = (w, h) == (self.img.w as i32, self.img.h as i32);
            SetStretchBltMode(dc, if same { COLORONCOLOR } else { HALFTONE });
            let _ = SetBrushOrgEx(dc, 0, 0, None);
            let head = BITMAPINFO { bmiHeader: sys::dib_header(self.img.w as i32, -(self.img.h as i32)), ..Default::default() };
            StretchDIBits(
                dc, 1, 1, w, h, 0, 0, self.img.w as i32, self.img.h as i32,
                Some(self.img.bgra.as_ptr() as *const _), &head, DIB_RGB_COLORS, SRCCOPY,
            );
        }
    }

    /// A bare translucent cross. Put together off screen so that it does not
    /// flicker while the pin is resized.
    unsafe fn paint_close(&self, dc: HDC, rc: &RECT, b: RECT) {
        unsafe {
            let n = b.right - b.left;
            let (back, cross) = (CreateCompatibleDC(Some(dc)), CreateCompatibleDC(Some(dc)));
            let canvas = CreateCompatibleBitmap(dc, n, n);
            let head = BITMAPINFO { bmiHeader: sys::dib_header(n, -n), ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let sprite = CreateDIBSection(None, &head, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
            if !canvas.is_invalid() && !bits.is_null() {
                let px = cross_pixels(n as usize, sys::scale_at(self.hwnd));
                std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
                let old = (SelectObject(back, canvas.into()), SelectObject(cross, sprite.into()));
                let _ = SetViewportOrgEx(back, -b.left, -b.top, None);
                self.paint_picture(back, rc);
                let _ = SetViewportOrgEx(back, 0, 0, None);
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: if self.hover { 255 } else { 140 },
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = GdiAlphaBlend(back, 0, 0, n, n, cross, 0, 0, n, n, blend);
                let _ = BitBlt(dc, b.left, b.top, n, n, Some(back), 0, 0, SRCCOPY);
                ExcludeClipRect(dc, b.left, b.top, b.right, b.bottom);
                SelectObject(back, old.0);
                SelectObject(cross, old.1);
            }
            let _ = DeleteObject(canvas.into());
            let _ = DeleteObject(sprite.into());
            let _ = DeleteDC(back);
            let _ = DeleteDC(cross);
        }
    }

    /// Drawn before the picture, which then leaves this area out.
    unsafe fn paint_label(&self, dc: HDC) {
        unsafe {
            let k = sys::scale_at(self.hwnd);
            let font = CreateFontW(
                -(13.0 * k) as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY, 0, w!("Microsoft YaHei UI"),
            );
            let old = SelectObject(dc, font.into());
            let mut text: Vec<u16> = self.label.encode_utf16().collect();
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &text, &mut size);
            let (px, py, m) = ((8.0 * k) as i32, (4.0 * k) as i32, 1 + (6.0 * k) as i32);
            let x = self.close_box().map_or(m, |b| b.right + (4.0 * k) as i32);
            let mut b = RECT { left: x, top: m, right: x + size.cx + 2 * px, bottom: m + size.cy + 2 * py };
            let dark = CreateSolidBrush(COLORREF(0x1D1E1E));
            FillRect(dc, &b, dark);
            let _ = DeleteObject(dark.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0xFFFFFF));
            DrawTextW(dc, &mut text, &mut b, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            ExcludeClipRect(dc, b.left, b.top, b.right, b.bottom);
        }
    }
}

/// White cross with a soft dark halo, so that it shows on any picture.
/// Premultiplied BGRA.
fn cross_pixels(n: usize, k: f32) -> Vec<u8> {
    let (mid, arm, half) = (n as f32 / 2.0, 4.5 * k, 0.8 * k);
    let mut px = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = ((x as f32 + 0.5 - mid).abs(), (y as f32 + 0.5 - mid).abs());
            // Both strokes are mirror images: one quarter is enough.
            let t = ((dx + dy) / 2.0).min(arm);
            let dist = (dx - t).hypot(dy - t);
            let white = (half - dist + 0.5).clamp(0.0, 1.0);
            let halo = 0.7 * (-((dist - half).max(0.0) / (1.6 * k)).powi(2)).exp();
            let c = (white * 255.0).round() as u8;
            px.extend([c, c, c, ((white + (1.0 - white) * halo) * 255.0).round() as u8]);
        }
    }
    px
}

const MK_CONTROL_BIT: u32 = 8;
