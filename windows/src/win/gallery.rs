//! The screenshot library: every kept screenshot in a grid that scrolls.
//! Only thumbnails near the visible part are in memory.

use super::gfx::*;
use super::panel::{draw_item, theme, title_bar, Hit, View, LOST};
use super::sys;
use super::{create_window, icons, invalidate, set_cursor, Cmd, Ctx};
use crate::core::geom::*;
use crate::core::history::*;
use crate::core::lang::tr;
use crate::trf;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: (f32, f32) = (780.0, 620.0);
const MIN: (f32, f32) = (540.0, 360.0);
const HEAD: f32 = 60.0;
const MARGIN: f32 = 20.0;
const GAP: f32 = 12.0;
/// Room for the scroll bar, which can be dragged.
const BAR: f32 = 16.0;

/// Where the cards are in a window of this size.
#[derive(Clone, Copy)]
struct Grid {
    size: (f32, f32),
    columns: usize,
    card: (f32, f32),
    count: usize,
}

impl Grid {
    fn new(size: (f32, f32), count: usize) -> Grid {
        let w = size.0 - 2.0 * MARGIN;
        let columns = (((w + GAP) / (232.0 + GAP)) as usize).max(1);
        let cw = ((w + GAP) / columns as f32 - GAP).floor();
        Grid { size, columns, card: (cw, ((cw - 16.0) * 0.625).round() + 80.0), count }
    }

    fn view(&self) -> f32 {
        self.size.1 - HEAD
    }

    fn content(&self) -> f32 {
        self.count.div_ceil(self.columns) as f32 * (self.card.1 + GAP) - GAP + 2.0 * MARGIN
    }

    fn max_scroll(&self) -> f32 {
        (self.content() - self.view()).max(0.0)
    }

    /// The card at this place in the list, in window coordinates.
    fn card(&self, n: usize, scroll: f32) -> R {
        let (col, row) = (n % self.columns, n / self.columns);
        let (w, h) = self.card;
        r(MARGIN + col as f32 * (w + GAP), HEAD + MARGIN + row as f32 * (h + GAP) - scroll, w, h)
    }

    fn visible(&self, scroll: f32) -> std::ops::Range<usize> {
        let row = |y: f32| ((y - MARGIN) / (self.card.1 + GAP)).max(0.0) as usize;
        let end = (row(scroll + self.view()) + 1) * self.columns;
        (row(scroll) * self.columns).min(self.count)..end.min(self.count)
    }

    /// The handle of the scroll bar, if there is anything to scroll.
    fn thumb(&self, scroll: f32) -> Option<R> {
        let max = self.max_scroll();
        let track = self.view() - 8.0;
        let h = (track * self.view() / self.content()).max(36.0);
        (max > 0.0).then(|| r(self.size.0 - 12.0, HEAD + 4.0 + (track - h) * scroll / max, 6.0, h))
    }
}

pub struct Gallery {
    view: View,
    scroll: f32,
    /// Distance from the top of the scroll bar's handle to the mouse.
    grab: Option<f32>,
}

impl Gallery {
    pub(super) fn open(cx: &Ctx) -> Option<Gallery> {
        let mut c = POINT::default();
        let _ = unsafe { GetCursorPos(&mut c) };
        let m = sys::monitor_at(c)?;
        let mut rc = RECT { left: 0, top: 0, right: (SIZE.0 * m.scale) as i32, bottom: (SIZE.1 * m.scale) as i32 };
        unsafe {
            let _ = AdjustWindowRectExForDpi(&mut rc, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0), (96.0 * m.scale) as u32);
        }
        let w = (rc.right - rc.left).min(m.work.right - m.work.left);
        let h = (rc.bottom - rc.top).min(m.work.bottom - m.work.top);
        let x = (m.work.left + m.work.right - w) / 2;
        let y = (m.work.top + m.work.bottom - h) / 2;
        let hwnd = create_window(WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW, RECT { left: x, top: y, right: x + w, bottom: y + h }, None).ok()?;
        let g = Gallery { view: View::new(hwnd), scroll: 0.0, grab: None };
        g.refresh(cx);
        g.focus();
        Some(g)
    }

    pub fn is(&self, hwnd: HWND) -> bool {
        self.view.hwnd == hwnd
    }

    pub fn focus(&self) {
        unsafe {
            if IsIconic(self.view.hwnd).as_bool() {
                let _ = ShowWindow(self.view.hwnd, SW_RESTORE);
            }
            let _ = ShowWindow(self.view.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.view.hwnd);
        }
    }

    /// Pictures, language or colors may have changed.
    pub(super) fn refresh(&self, cx: &Ctx) {
        unsafe {
            let _ = SetWindowTextW(self.view.hwnd, &HSTRING::from(tr("截图仓库", "Screenshot Library")));
        }
        title_bar(self.view.hwnd, cx);
        invalidate(self.view.hwnd);
    }

    fn scroll_to(&mut self, y: f32, grid: Grid) {
        self.scroll = y.clamp(0.0, grid.max_scroll());
        invalidate(self.view.hwnd);
    }

    pub(super) fn handle(&mut self, cx: &mut Ctx, h: &History, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let grid = Grid::new(self.view.size(), h.items.len());
        let y = ((l.0 >> 16) as i16) as f32 / self.view.scale();
        match msg {
            WM_PAINT => {
                self.scroll = self.scroll.clamp(0.0, grid.max_scroll());
                let scroll = self.scroll;
                self.view.paint(cx, |d, hits, hover, _| draw(cx, h, grid, scroll, d, hits, hover));
                unsafe {
                    let _ = ValidateRect(Some(self.view.hwnd), None);
                }
                cx.cmds.push(Cmd::LoadThumbs(h.items[grid.visible(scroll)].iter().map(|i| i.id).collect()));
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_SIZE => {
                self.view.resized();
                return None;
            }
            WM_GETMINMAXINFO => {
                let k = self.view.scale();
                let info = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize = POINT { x: (MIN.0 * k) as i32, y: (MIN.1 * k) as i32 };
            }
            WM_DPICHANGED => self.view.move_to(unsafe { *(l.0 as *const RECT) }),
            WM_CLOSE => cx.cmds.push(Cmd::CloseLibrary),
            WM_MOUSEWHEEL => {
                let notches = (w.0 >> 16) as u16 as i16 as f32 / WHEEL_DELTA as f32;
                self.scroll_to(self.scroll - notches * 90.0, grid);
            }
            WM_KEYDOWN => {
                let page = grid.view() - 40.0;
                let to = match VIRTUAL_KEY(w.0 as u16) {
                    VK_ESCAPE => {
                        cx.cmds.push(Cmd::CloseLibrary);
                        return Some(LRESULT(0));
                    }
                    VK_UP => self.scroll - 60.0,
                    VK_DOWN => self.scroll + 60.0,
                    VK_PRIOR => self.scroll - page,
                    VK_NEXT | VK_SPACE => self.scroll + page,
                    VK_HOME => 0.0,
                    VK_END => f32::MAX,
                    _ => return None,
                };
                self.scroll_to(to, grid);
            }
            WM_SETCURSOR if l.0 as u32 & 0xFFFF == HTCLIENT => {
                set_cursor(Some(if self.view.hover.is_some() { IDC_HAND } else { IDC_ARROW }))
            }
            WM_LBUTTONDOWN if (l.0 as i16) as f32 / self.view.scale() >= grid.size.0 - BAR && y > HEAD => {
                let Some(thumb) = grid.thumb(self.scroll) else { return Some(LRESULT(0)) };
                // Beside the handle, it jumps to the mouse first.
                let inside = y >= thumb.y && y <= thumb.bottom();
                self.grab = Some(if inside { y - thumb.y } else { thumb.h / 2.0 });
                unsafe { SetCapture(self.view.hwnd) };
                self.drag_bar(y, grid);
            }
            WM_MOUSEMOVE if self.grab.is_some() => self.drag_bar(y, grid),
            WM_LBUTTONUP if self.grab.is_some() => {
                self.grab = None;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => self.grab = None,
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => match self.view.mouse(msg, l) {
                Some(Hit::Item(id, c)) => cx.cmds.push(Cmd::Item(id, c)),
                Some(Hit::Clear) => cx.cmds.push(Cmd::AskToClear(self.view.hwnd)),
                _ => {}
            },
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn drag_bar(&mut self, y: f32, grid: Grid) {
        let (Some(grab), Some(thumb)) = (self.grab, grid.thumb(0.0)) else { return };
        let way = grid.view() - 8.0 - thumb.h;
        self.scroll_to((y - grab - thumb.y) / way.max(1.0) * grid.max_scroll(), grid);
    }
}

fn draw(cx: &Ctx, h: &History, grid: Grid, scroll: f32, d: &Painter, hits: &mut Vec<(R, Hit)>, hover: Option<Hit>) {
    let t = theme(cx);
    let (w, height) = grid.size;
    d.clear(t.bg);

    let label = tr("清空…", "Clear…");
    let clear_w = cx.gfx.text_width(label, ty(12.0).bold()) + 2.0;
    let clear = r(w - MARGIN - 26.0 - clear_w, 15.0, 26.0 + clear_w, 30.0);
    let summary = trf!("共 {} 张，占用 {}", "Screenshots: {}, using {}", h.items.len(), size_text(h.bytes()));
    d.text(&summary, r(MARGIN, 10.0, w - 200.0, 22.0), ty(14.0).bold(), t.text, 1.0);
    let (msg, err) = &cx.status;
    d.disc(p(MARGIN + 4.0, 42.0), 3.0, if *err { t.strong } else { ACCENT }, 1.0);
    let line = r(MARGIN + 14.0, 33.0, clear.x - MARGIN - 24.0, 18.0);
    d.clip(line, || d.text(msg, line, ty(11.5), if *err { t.strong } else { t.dim }, 1.0));
    if !h.items.is_empty() {
        let ink = if hover == Some(Hit::Clear) { ACCENT } else { t.dim };
        d.icon(icons::TRASH, r(clear.x + 2.0, clear.y + 8.0, 14.0, 14.0), ink, 1.0, 1.3);
        d.text(label, r(clear.x + 22.0, clear.y, clear_w + 4.0, 30.0), ty(12.0).bold(), ink, 1.0);
        hits.push((clear, Hit::Clear));
    }
    d.rect(r(0.0, HEAD - 1.0, w, 1.0), t.line, 1.0);

    let area = r(0.0, HEAD, w, height - HEAD);
    if h.items.is_empty() {
        let c = area.center();
        d.icon(icons::STACK, r(c.x - 18.0, c.y - 44.0, 36.0, 36.0), ACCENT, 1.0, 1.6);
        let title = if h.is_lost() { LOST.0.get() } else { tr("还没有截图", "No screenshots yet") };
        d.text(title, r(0.0, c.y + 2.0, w, 24.0), ty(14.0).bold().center(), t.text, 1.0);
        if h.is_lost() {
            d.text(LOST.1.get(), r(0.0, c.y + 28.0, w, 20.0), ty(12.0).center(), t.dim, 1.0);
        }
        return;
    }
    let now = sys::now();
    let mut found = Vec::new();
    d.clip(area, || {
        for n in grid.visible(scroll) {
            draw_item(cx, d, &mut found, hover, &h.items[n], n, grid.card(n, scroll), true, now);
        }
    });
    hits.extend(found.into_iter().filter_map(|(b, hit)| Some((b.intersect(area)?, hit))));
    if let Some(b) = grid.thumb(scroll) {
        d.round(b, 3.0, t.dim, 0.5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_visible() {
        let g = Grid::new(SIZE, 1000);
        assert_eq!(g.columns, 3);
        for scroll in [0.0, 333.0, 5000.0, g.max_scroll()] {
            let seen = g.visible(scroll);
            assert!(seen.len() <= 15, "{seen:?}");
            for n in 0..1000 {
                let c = g.card(n, scroll);
                if c.bottom() > HEAD && c.y < SIZE.1 {
                    assert!(seen.contains(&n), "{n} at {scroll}");
                }
            }
        }
        // The last row ends a margin above the bottom.
        assert_eq!(g.card(999, g.max_scroll()).bottom(), SIZE.1 - MARGIN);
        let bar = g.thumb(g.max_scroll()).unwrap();
        assert!((bar.bottom() - (SIZE.1 - 4.0)).abs() < 0.01);
        assert!(Grid::new(SIZE, 3).thumb(0.0).is_none());
        assert_eq!(Grid::new(SIZE, 0).visible(0.0), 0..0);
    }
}
