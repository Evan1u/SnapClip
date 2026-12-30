//! The window with what is new. It appears by itself after an update, so it
//! never takes the keyboard away from the program in use.

use super::gfx::*;
use super::panel::{draw_brand, theme, title_bar, Hit, View};
use super::sys;
use super::{create_window, icons, invalidate, set_cursor, Cmd, Ctx};
use crate::core::geom::*;
use crate::core::lang::tr;
use crate::core::news::{NOTES, VERSION};
use crate::trf;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: (f32, f32) = (460.0, 450.0);
const ICONS: [&str; NOTES.len()] = [icons::STACK, icons::SHIELD, icons::SLIDERS];

pub struct News {
    view: View,
}

impl News {
    /// `asked` tells whether the user wanted to see it.
    pub(super) fn open(cx: &Ctx, asked: bool) -> Option<News> {
        let mut c = POINT::default();
        let _ = unsafe { GetCursorPos(&mut c) };
        let m = sys::monitor_at(c)?;
        let style = WS_CAPTION | WS_SYSMENU;
        let mut rc = RECT { left: 0, top: 0, right: (SIZE.0 * m.scale) as i32, bottom: (SIZE.1 * m.scale) as i32 };
        unsafe {
            let _ = AdjustWindowRectExForDpi(&mut rc, style, false, WINDOW_EX_STYLE(0), (96.0 * m.scale) as u32);
        }
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let x = (m.work.left + m.work.right - w) / 2;
        let y = (m.work.top + m.work.bottom - h) / 2;
        let hwnd = create_window(WINDOW_EX_STYLE(0), style, RECT { left: x, top: y, right: x + w, bottom: y + h }, None).ok()?;
        let news = News { view: View::new(hwnd) };
        news.refresh(cx);
        if asked {
            news.focus();
        } else {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                // In front of the other windows once, but not for good.
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
            }
        }
        Some(news)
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

    /// Language or colors may have changed.
    pub(super) fn refresh(&self, cx: &Ctx) {
        unsafe {
            let _ = SetWindowTextW(self.view.hwnd, &HSTRING::from(tr("SnapClip 更新内容", "What's New in SnapClip")));
        }
        title_bar(self.view.hwnd, cx);
        invalidate(self.view.hwnd);
    }

    pub(super) fn handle(&mut self, cx: &mut Ctx, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PAINT => {
                self.view.paint(cx, |d, hits, hover, _| draw(cx, d, hits, hover));
                unsafe {
                    let _ = ValidateRect(Some(self.view.hwnd), None);
                }
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_DPICHANGED => self.view.move_to(unsafe { *(l.0 as *const RECT) }),
            WM_CLOSE => cx.cmds.push(Cmd::CloseNews),
            WM_KEYDOWN if [VK_ESCAPE, VK_RETURN].iter().any(|k| w.0 == k.0 as usize) => cx.cmds.push(Cmd::CloseNews),
            WM_SETCURSOR if l.0 as u32 & 0xFFFF == HTCLIENT => {
                set_cursor(Some(if self.view.hover.is_some() { IDC_HAND } else { IDC_ARROW }))
            }
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                if self.view.mouse(msg, l) == Some(Hit::NewsDone) {
                    cx.cmds.push(Cmd::CloseNews);
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

fn draw(cx: &Ctx, d: &Painter, hits: &mut Vec<(R, Hit)>, hover: Option<Hit>) {
    let t = theme(cx);
    d.clear(t.bg);
    draw_brand(d, r(28.0, 24.0, 44.0, 44.0));
    d.text(&trf!("SnapClip {VERSION} 更新了", "SnapClip {VERSION} Is Here"), r(86.0, 24.0, SIZE.0 - 110.0, 24.0), ty(17.0).bold(), t.text, 1.0);
    d.text(tr("这个版本有这些新内容：", "This is new in this version:"), r(86.0, 49.0, SIZE.0 - 110.0, 18.0), ty(12.0), t.dim, 1.0);
    let b = r(28.0, 88.0, SIZE.0 - 56.0, 284.0);
    d.round(b, 12.0, t.surface, 1.0);
    d.round_frame(b, 12.0, t.line, 1.0, 1.0);
    let x = b.x + 56.0;
    let w = b.right() - 18.0 - x;
    let mut y = b.y + 16.0;
    for ((title, body), icon) in NOTES.into_iter().zip(ICONS) {
        d.icon(icon, r(b.x + 19.0, y + 1.0, 20.0, 20.0), ACCENT, 1.0, 1.6);
        d.text(title.get(), r(x, y, w, 20.0), ty(13.0).bold(), t.text, 1.0);
        let style = ty(12.0).wrap();
        let h = cx.gfx.measure(body.get(), style, w).1;
        d.text(body.get(), r(x, y + 23.0, w, h), style, t.dim, 1.0);
        y += 23.0 + h + 16.0;
    }
    let done = r(b.right() - 112.0, SIZE.1 - 58.0, 112.0, 36.0);
    d.round(done, 8.0, if hover == Some(Hit::NewsDone) { 0xC84D36 } else { ACCENT }, 1.0);
    d.text(tr("知道了", "Got It"), done, ty(13.0).bold().center(), WHITE, 1.0);
    hits.push((done, Hit::NewsDone));
}
