//! Frozen-screen selection and the in-place editor.

use super::gfx::*;
use super::sys::{self, Monitor};
use super::camera::Camera;
use super::setup::{Mode, ModeBar, Setup};
use super::sheet::Sheet;
use super::{icons, invalidate, key_down, set_cursor, Cmd, Ctx, Modal};
use crate::core::editor::*;
use crate::core::features::{Feature, Hidden};
use crate::core::geom::*;
use crate::core::history::Stamp;
use crate::core::image::Image;
use crate::core::lang::{english, tr, Text};
use crate::trf;
use crate::core::ocr::{self, Word};
use crate::core::text_edit::{Motion, TextEdit};
use crate::core::{layout, qr, table, table_export};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::ID2D1HwndRenderTarget;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const MIN_SELECTION: f32 = 10.0;
const CLICK: f32 = 6.0;
const CARET_TIMER: usize = 1;
/// Pixels across and down in the magnifier. Odd, so that one is in the middle.
const LOUPE: (i32, i32) = (21, 15);
/// Size of a magnified pixel, and of the text lines below.
const LOUPE_CELL: f32 = 8.0;
const LOUPE_TEXT: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    New,
    Item(u64),
}

struct Target {
    rt: ID2D1HwndRenderTarget,
    frame: Tiles,
    /// Only when editing a history item.
    src: Option<Tiles>,
    pix: Pixelated,
}

struct Screen {
    hwnd: HWND,
    mon: Monitor,
    frame: Image,
    target: Option<Target>,
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.target = None;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

enum Phase {
    /// All in pixels of the screen with that number: the drag in progress, what
    /// a click would take, and the mouse.
    Select { drag: Option<(usize, P, P)>, hover: Option<(usize, R)>, at: Option<(usize, P)> },
    Edit(Box<Edit>),
    /// The area is chosen and the options are shown.
    Record(Box<Setup>),
}

pub struct Session {
    screens: Vec<Screen>,
    windows: Vec<RECT>,
    phase: Phase,
    stamp: Stamp,
    bar: ModeBar,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Btn {
    Tool(Tool),
    Undo,
    Long,
    Pin,
    Save,
    Cancel,
    Confirm,
    Stroke(u32),
    Color(Color),
    Palette,
    Font(Font),
    Smaller,
    Larger,
    Brush(u32),
    Mode(MosaicMode),
    Shape(Shape),
    /// Slider for the veil around highlights.
    Dim,
    CopyAll,
    CopySelected,
    CopyTable,
    CopyMarkdown,
    QrCopy,
    QrOpen,
    /// Swallows clicks on the bar background.
    Bar,
    /// The background of the OCR panel, which moves it.
    Panel,
}

struct TextBox {
    buf: TextEdit,
    pos: P,
    id: Option<u64>,
    font: Font,
    size: f32,
    color: Color,
    angle: f32,
    /// Uncommitted IME text shown at the caret.
    comp: String,
    selecting: bool,
}

struct Edit {
    screen: usize,
    ed: Editor,
    src: Image,
    origin: Origin,
    /// View position = model position * zoom + offset.
    zoom: f32,
    offset: P,
    hits: Vec<(R, Btn)>,
    hover: Option<Btn>,
    down: Option<Btn>,
    mouse: P,
    text: Option<TextBox>,
    caret_on: bool,
    status: Option<(String, bool)>,
    words: Vec<Word>,
    word_sel: Option<(usize, usize)>,
    word_drag: bool,
    sheet: Option<Sheet>,
    /// Upper left corner of the OCR panel after it was dragged.
    panel_at: Option<P>,
    /// From the corner of the OCR panel to the mouse, while it is dragged.
    panel_grab: P,
    codes: Vec<qr::Code>,
    code: Option<usize>,
}

fn is_click(a: P, b: P, scale: f32) -> bool {
    (a.x - b.x).abs() <= CLICK * scale && (a.y - b.y).abs() <= CLICK * scale
}

fn pt(l: LPARAM) -> P {
    p((l.0 as i16) as f32, ((l.0 >> 16) as i16) as f32)
}

impl Session {
    fn open(cx: &mut Ctx) -> Option<Session> {
        let mons = sys::monitors();
        let windows = sys::windows_front_to_back();
        let mut screens = Vec::new();
        for mon in mons {
            let frame = sys::capture(mon.rect)?;
            screens.push((mon, frame));
        }
        let screens = screens
            .into_iter()
            .map(|(mon, frame)| {
                let hwnd = super::create_window(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, WS_POPUP, mon.rect, None).ok()?;
                unsafe {
                    // Hidden from the compositor until the first frame is
                    // drawn, so there is never a flash of an empty window.
                    let on = BOOL::from(true);
                    for attr in [DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED] {
                        let _ = DwmSetWindowAttribute(hwnd, attr, &on as *const _ as *const _, 4);
                    }
                    // Otherwise a Chinese IME swallows Space and letters.
                    let _ = ImmAssociateContextEx(hwnd, HIMC::default(), 0);
                }
                Some(Screen { hwnd, mon, frame, target: None })
            })
            .collect::<Option<Vec<_>>>()?;
        if screens.is_empty() {
            return None;
        }
        cx.gen += 1;
        Some(Session {
            screens,
            windows,
            phase: Phase::Select { drag: None, hover: None, at: None },
            stamp: sys::now(),
            bar: ModeBar::new(),
        })
    }

    pub fn start(cx: &mut Ctx, full: bool) -> Option<Session> {
        let mut s = Session::open(cx)?;
        if full {
            let i = s.screens.iter().position(|m| m.mon.primary).unwrap_or(0);
            let f = &s.screens[i].frame;
            s.begin_edit(cx, i, r(0.0, 0.0, f.w as f32, f.h as f32));
        } else {
            let mut c = POINT::default();
            let _ = unsafe { GetCursorPos(&mut c) };
            let i = s.screen_under_cursor();
            let m = s.screens[i].mon.rect;
            s.point_at(i, p((c.x - m.left) as f32, (c.y - m.top) as f32));
        }
        s.present(cx);
        Some(s)
    }

    pub fn edit(cx: &mut Ctx, img: Image, id: u64, stamp: Stamp) -> Option<Session> {
        let mut s = Session::open(cx)?;
        s.stamp = stamp;
        let i = s.screen_under_cursor();
        let sc = &s.screens[i];
        let k = sc.mon.scale;
        let (sw, sh) = (sc.frame.w as f32, sc.frame.h as f32);
        // Leave room for the toolbar and style bar.
        let wide = ((sw * 0.86) / img.w as f32).min(1.0);
        let fit = wide.min((sh - 260.0 * k) / img.h as f32);
        // Long screenshots fill the width and scroll instead.
        let zoom = if fit < wide * 0.4 { wide } else { fit }.max(0.02);
        let bounds = r(0.0, 0.0, img.w as f32, img.h as f32);
        let offset = p(
            ((sw - bounds.w * zoom) / 2.0).round(),
            ((sh - bounds.h * zoom) / 2.0 - 30.0 * k).max(12.0 * k).round(),
        );
        let scrolls = bounds.h * zoom > sh;
        let ed = Editor::new(bounds, bounds, k / zoom, cx.style);
        let mut e = Edit::new(i, ed, img, Origin::Item(id), zoom, offset);
        if scrolls {
            e.status = Some((tr("滚轮可以上下移动长图", "Use the mouse wheel to move up and down").into(), false));
        }
        s.phase = Phase::Edit(Box::new(e));
        s.present(cx);
        Some(s)
    }

    fn begin_edit(&mut self, cx: &Ctx, screen: usize, sel: R) {
        let sc = &self.screens[screen];
        let bounds = r(0.0, 0.0, sc.frame.w as f32, sc.frame.h as f32);
        let ed = Editor::new(bounds, sel, sc.mon.scale, cx.style);
        self.phase = Phase::Edit(Box::new(Edit::new(screen, ed, sc.frame.clone(), Origin::New, 1.0, p(0.0, 0.0))));
        self.redraw();
    }

    fn begin_recording(&mut self, cx: &mut Ctx, screen: usize, area: R) {
        let sc = &self.screens[screen];
        let bounds = r(0.0, 0.0, sc.frame.w as f32, sc.frame.h as f32);
        self.phase = Phase::Record(Box::new(Setup::new(cx, screen, area, bounds, sc.mon.scale)));
        self.redraw();
    }

    /// Continues with a selected area in the way the bar says.
    fn selected(&mut self, cx: &mut Ctx, screen: usize, area: R) {
        if self.bar.mode == Mode::Record {
            return self.begin_recording(cx, screen, area);
        }
        self.begin_edit(cx, screen, area);
        match self.bar.mode {
            Mode::Long => cx.cmds.push(Cmd::Long),
            Mode::Text => self.recognize(cx),
            _ => {}
        }
    }

    fn recognize(&mut self, cx: &mut Ctx) {
        if let Phase::Edit(e) = &mut self.phase {
            let hwnd = self.screens[e.screen].hwnd;
            e.switch(cx, hwnd, Tool::Ocr);
        }
    }

    /// A click on the bar. An area that is already chosen stays.
    fn choose(&mut self, cx: &mut Ctx, mode: Mode) {
        self.bar.mode = mode;
        match &mut self.phase {
            Phase::Select { .. } => {}
            Phase::Edit(e) => {
                let (i, area) = (e.screen, e.ed.crop);
                let hwnd = self.screens[i].hwnd;
                match mode {
                    Mode::Shot => e.switch(cx, hwnd, Tool::Select),
                    Mode::Text => e.switch(cx, hwnd, Tool::Ocr),
                    Mode::Long => cx.cmds.push(Cmd::Long),
                    Mode::Record => self.begin_recording(cx, i, area),
                }
            }
            Phase::Record(s) if mode != Mode::Record => {
                let (i, area) = (s.screen, s.area);
                self.selected(cx, i, area);
            }
            Phase::Record(_) => {}
        }
        self.redraw();
    }

    /// The screen that shows the bar. It goes away once there is work that
    /// changing the kind of capture would lose.
    fn bar_screen(&self) -> Option<usize> {
        match &self.phase {
            Phase::Select { drag: Some((_, a, b)), .. } if a != b => None,
            Phase::Select { at, .. } => at.map(|a| a.0),
            Phase::Edit(e) if e.can_go_long() => Some(e.screen),
            Phase::Edit(_) => None,
            Phase::Record(s) => Some(s.screen),
        }
    }

    /// Mouse messages for the bar never reach what is below it.
    fn handle_bar(&mut self, cx: &mut Ctx, i: usize, msg: u32, l: LPARAM) -> bool {
        let hwnd = self.screens[i].hwnd;
        let idle = match &self.phase {
            Phase::Select { drag, .. } => drag.is_none(),
            Phase::Edit(e) => e.ed.gesture.is_none() && e.down.is_none(),
            Phase::Record(s) => s.idle(),
        };
        if !self.bar.busy() && (!idle || self.bar.area.is_none() || self.bar_screen() != Some(i)) {
            self.bar.over = false;
            return false;
        }
        match msg {
            WM_SETCURSOR if self.bar.over => set_cursor(Some(IDC_ARROW)),
            WM_MOUSEMOVE => {
                let was = self.bar.over;
                if !self.bar.moved(pt(l)) {
                    if was {
                        invalidate(hwnd);
                    }
                    return false;
                }
                match &mut self.phase {
                    // The magnifier would cover the bar.
                    Phase::Select { hover, .. } => *hover = None,
                    Phase::Edit(e) => (e.hover, e.mouse) = (None, pt(l)),
                    Phase::Record(s) => s.left(),
                }
                set_cursor(Some(IDC_ARROW));
                invalidate(hwnd);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if !self.bar.pressed(pt(l)) {
                    return false;
                }
                unsafe { SetCapture(hwnd) };
            }
            WM_LBUTTONUP if self.bar.busy() => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some(m) = self.bar.released(pt(l)) {
                    self.choose(cx, m);
                }
                invalidate(hwnd);
            }
            _ => return false,
        }
        true
    }

    /// What to record, if the options are open.
    pub fn take_recording(&mut self) -> Option<(RECT, Monitor, Stamp, Option<Camera>)> {
        let Phase::Record(s) = &mut self.phase else { return None };
        let m = self.screens[s.screen].mon;
        let b = s.area.offset(m.rect.left as f32, m.rect.top as f32);
        let rc = RECT { left: b.x as i32, top: b.y as i32, right: b.right() as i32, bottom: b.bottom() as i32 };
        Some((rc, m, self.stamp, s.camera.take()))
    }

    pub fn set_camera(&mut self, cx: &mut Ctx) {
        if let Phase::Record(s) = &mut self.phase {
            s.set_camera(cx, self.screens[s.screen].hwnd, true);
        }
        self.redraw();
    }

    pub fn camera_failed(&mut self, cx: &mut Ctx, e: &str) {
        if let Phase::Record(s) = &mut self.phase {
            s.camera_failed(cx, e);
        }
        self.redraw();
    }

    pub fn redraw(&self) {
        for s in &self.screens {
            invalidate(s.hwnd);
        }
    }

    fn screen_under_cursor(&self) -> usize {
        let mut c = POINT::default();
        let _ = unsafe { GetCursorPos(&mut c) };
        self.screens
            .iter()
            .position(|s| sys::rect_of(s.mon.rect).contains(p(c.x as f32, c.y as f32)))
            .unwrap_or(0)
    }

    fn present(&mut self, cx: &mut Ctx) {
        for i in 0..self.screens.len() {
            unsafe {
                let _ = ShowWindow(self.screens[i].hwnd, SW_SHOWNOACTIVATE);
            }
            self.paint(cx, i);
            unsafe {
                let off = BOOL::from(false);
                let _ = DwmSetWindowAttribute(self.screens[i].hwnd, DWMWA_CLOAK, &off as *const _ as *const _, 4);
            }
        }
        let active = match &self.phase {
            Phase::Edit(e) => e.screen,
            Phase::Record(s) => s.screen,
            Phase::Select { .. } => self.screen_under_cursor(),
        };
        let hwnd = self.screens[active].hwnd;
        unsafe {
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
    }

    pub fn monitor_of(&self, hwnd: HWND) -> Option<usize> {
        self.screens.iter().position(|s| s.hwnd == hwnd)
    }

    // MARK: called by the application

    /// Commits pending edits and renders the current result.
    pub fn finish(&mut self, cx: &mut Ctx) -> Option<(Image, Origin, Stamp)> {
        let Phase::Edit(e) = &mut self.phase else { return None };
        let hwnd = self.screens[e.screen].hwnd;
        e.commit_text(cx, hwnd);
        e.ed.cancel_gesture();
        if e.ed.crop_draft.is_some() {
            e.ed.set_tool(Tool::Select);
        }
        invalidate(hwnd);
        match cx.gfx.export(&e.src, e.ed.crop, &e.ed.annotations) {
            Ok(img) => Some((img, e.origin, self.stamp)),
            Err(err) => {
                self.set_status(&trf!("渲染失败：{}", "Couldn't render the image: {}", err.message()), true);
                None
            }
        }
    }

    /// Where the current picture is on the desktop, and on which monitor.
    pub fn on_desktop(&self) -> Option<(R, Monitor)> {
        let Phase::Edit(e) = &self.phase else { return None };
        let m = self.screens[e.screen].mon;
        let b = e.view_rect(e.ed.crop).offset(m.rect.left as f32, m.rect.top as f32);
        Some((b, m))
    }

    /// The area for a long screenshot, if one can start from here.
    pub fn long_area(&self) -> Option<(RECT, Monitor, Stamp)> {
        match &self.phase {
            Phase::Edit(e) if e.can_go_long() => {}
            _ => return None,
        }
        let (b, m) = self.on_desktop()?;
        let rc = RECT { left: b.x as i32, top: b.y as i32, right: b.right() as i32, bottom: b.bottom() as i32 };
        Some((rc, m, self.stamp))
    }

    pub fn untouched_item(&self) -> Option<u64> {
        match &self.phase {
            Phase::Edit(e) if e.ed.revision == 0 && e.text.is_none() && e.ed.crop_draft.is_none() => match e.origin {
                Origin::Item(id) => Some(id),
                Origin::New => None,
            },
            _ => None,
        }
    }

    pub fn set_status(&mut self, msg: &str, error: bool) {
        if let Phase::Edit(e) = &mut self.phase {
            e.status = Some((msg.to_string(), error));
        }
        self.redraw();
    }

    pub fn show_ocr(&mut self, cx: &Ctx, result: std::result::Result<Vec<Word>, String>) {
        let Phase::Edit(e) = &mut self.phase else { return };
        if e.ed.tool != Tool::Ocr {
            return;
        }
        match result {
            Ok(mut words) => {
                e.sheet = table::extract(&words, table::Boxes::Tight).map(|t| Sheet::new(&cx.gfx, t));
                for w in &mut words {
                    w.rect = w.rect.offset(e.ed.crop.x, e.ed.crop.y);
                }
                e.words = words;
                self.set_status(tr("拖动选择文字，Ctrl+C 复制", "Drag to select text, Ctrl+C to copy"), false);
            }
            Err(m) => self.set_status(&m, true),
        }
    }

    pub fn show_qr(&mut self, mut codes: Vec<qr::Code>) {
        let Phase::Edit(e) = &mut self.phase else { return };
        if e.ed.tool != Tool::Qr {
            return;
        }
        for c in &mut codes {
            for q in &mut c.quad {
                *q = q.offset(e.ed.crop.x, e.ed.crop.y);
            }
        }
        let n = codes.len();
        e.codes = codes;
        if n == 0 {
            e.ed.set_tool(Tool::Select);
            self.set_status(tr("未识别到二维码", "No QR code found"), false);
        } else {
            self.set_status(&trf!("识别到 {n} 个二维码，点击查看", "QR codes found: {n}. Click one to view it."), false);
        }
    }

    pub fn set_color(&mut self, cx: &mut Ctx, c: Color) {
        if let Phase::Edit(e) = &mut self.phase {
            e.set_color(cx, c);
        }
        self.redraw();
    }

    // MARK: messages

    pub fn handle(&mut self, cx: &mut Ctx, i: usize, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let hwnd = self.screens[i].hwnd;
        match msg {
            WM_PAINT => {
                self.paint(cx, i);
                unsafe {
                    let _ = ValidateRect(Some(hwnd), None);
                }
                return Some(LRESULT(0));
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_CLOSE => {
                cx.cmds.push(Cmd::EndSession);
                return Some(LRESULT(0));
            }
            _ => {}
        }
        if self.handle_bar(cx, i, msg, l) {
            return Some(LRESULT(0));
        }
        match self.phase {
            Phase::Select { .. } => self.handle_select(cx, i, msg, w, l),
            Phase::Edit(_) => self.handle_edit(cx, i, msg, w, l),
            Phase::Record(_) => self.handle_record(cx, i, msg, w, l),
        }
    }

    fn handle_record(&mut self, cx: &mut Ctx, i: usize, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let Phase::Record(s) = &mut self.phase else { return None };
        let hwnd = self.screens[s.screen].hwnd;
        match msg {
            WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => cx.cmds.push(Cmd::EndSession),
            WM_KEYDOWN if w.0 == VK_RETURN.0 as usize => cx.cmds.push(Cmd::Record),
            WM_RBUTTONUP => cx.cmds.push(Cmd::EndSession),
            // The other screens are only dimmed.
            WM_SETCURSOR if i != s.screen => set_cursor(Some(IDC_ARROW)),
            _ if i != s.screen => return None,
            WM_SETCURSOR => s.show_cursor(),
            WM_MOUSEMOVE => {
                s.moved(cx, pt(l));
                s.show_cursor();
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                unsafe { SetCapture(hwnd) };
                s.pressed(cx, pt(l));
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                s.released(cx, hwnd, pt(l));
            }
            _ => return None,
        }
        invalidate(hwnd);
        Some(LRESULT(0))
    }

    fn handle_select(&mut self, cx: &mut Ctx, i: usize, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let hwnd = self.screens[i].hwnd;
        let k = self.screens[i].mon.scale;
        let Phase::Select { drag, hover, .. } = &mut self.phase else { return None };
        match msg {
            WM_SETCURSOR => set_cursor(Some(IDC_CROSS)),
            WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => cx.cmds.push(Cmd::EndSession),
            // Pixel by pixel, also while dragging. Windows reports the move.
            WM_KEYDOWN => {
                let step = if key_down(VK_SHIFT) { 10 } else { 1 };
                let (dx, dy) = match VIRTUAL_KEY(w.0 as u16) {
                    VK_LEFT => (-step, 0),
                    VK_RIGHT => (step, 0),
                    VK_UP => (0, -step),
                    VK_DOWN => (0, step),
                    _ => return None,
                };
                let mut c = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut c);
                    let _ = SetCursorPos(c.x + dx, c.y + dy);
                }
            }
            WM_RBUTTONUP => cx.cmds.push(Cmd::EndSession),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                *drag = Some((i, pt(l), pt(l)));
                unsafe { SetCapture(hwnd) };
                self.point_at(i, pt(l));
            }
            WM_MOUSEMOVE => {
                if let Some((_, _, cur)) = drag {
                    *cur = pt(l);
                }
                self.point_at(i, pt(l));
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let (_, a, b) = drag.take()?;
                let click = is_click(a, b, k);
                let sel = if click {
                    hover.filter(|h| h.0 == i).map(|h| h.1)
                } else {
                    let f = &self.screens[i].frame;
                    R::spanning(a, b).intersect(r(0.0, 0.0, f.w as f32, f.h as f32))
                };
                match sel {
                    Some(s) if click || s.w >= MIN_SELECTION * k && s.h >= MIN_SELECTION * k => {
                        self.selected(cx, i, s);
                        set_cursor(Some(IDC_ARROW));
                    }
                    _ => invalidate(hwnd),
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// Follows the mouse with the magnifier, and marks the frontmost window
    /// there, clipped to the screen. The bare desktop counts as one window.
    fn point_at(&mut self, i: usize, q: P) {
        let m = sys::rect_of(self.screens[i].mon.rect);
        let Phase::Select { drag, hover, at } = &mut self.phase else { return };
        let before = at.replace((i, q));
        // A drag keeps what was under its start, in case it ends as a click.
        if drag.is_none_or(|(_, a, b)| a == b) {
            let g = q.offset(m.x, m.y);
            let window = self.windows.iter().map(|w| sys::rect_of(*w)).find(|w| w.contains(g));
            *hover = window.unwrap_or(m).intersect(m).map(|w| (i, w.offset(-m.x, -m.y)));
        }
        if let Some((old, _)) = before.filter(|b| b.0 != i) {
            invalidate(self.screens[old].hwnd);
        }
        invalidate(self.screens[i].hwnd);
    }

    fn handle_edit(&mut self, cx: &mut Ctx, i: usize, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let Phase::Edit(e) = &mut self.phase else { return None };
        let sc = &self.screens[e.screen];
        let hwnd = sc.hwnd;
        let k = sc.mon.scale;
        // Other screens only show the dimmed frame. Keep the keyboard here.
        if i != e.screen {
            match msg {
                WM_SETCURSOR => set_cursor(Some(IDC_ARROW)),
                WM_RBUTTONUP => e.right_click(cx, hwnd),
                WM_LBUTTONDOWN => unsafe {
                    let _ = SetFocus(Some(hwnd));
                },
                WM_KEYDOWN => e.key(cx, hwnd, w.0 as u16),
                _ => return None,
            }
            invalidate(hwnd);
            return Some(LRESULT(0));
        }
        let shift = key_down(VK_SHIFT);
        match msg {
            WM_SETCURSOR => set_cursor(e.cursor(k)),
            WM_MOUSEMOVE => {
                e.mouse = pt(l);
                e.moved(cx, k, shift);
                set_cursor(e.cursor(k));
            }
            WM_LBUTTONDOWN => {
                e.mouse = pt(l);
                unsafe { SetCapture(hwnd) };
                e.pressed(cx, hwnd, k, shift);
            }
            WM_LBUTTONUP => {
                e.mouse = pt(l);
                unsafe {
                    let _ = ReleaseCapture();
                }
                e.released(cx, hwnd, k);
            }
            WM_LBUTTONDBLCLK => {
                e.mouse = pt(l);
                e.double_click(cx, hwnd, k);
            }
            WM_RBUTTONUP => {
                e.mouse = pt(l);
                e.right_click(cx, hwnd);
            }
            WM_KEYDOWN => e.key(cx, hwnd, w.0 as u16),
            WM_MOUSEWHEEL => {
                let notches = (w.0 >> 16) as u16 as i16 as f32 / WHEEL_DELTA as f32;
                if !e.sheet.as_mut().is_some_and(|s| s.scroll(e.mouse, notches)) {
                    e.scroll(notches * 120.0 * k, sc.frame.h as f32, k);
                }
            }
            WM_TIMER if w.0 == CARET_TIMER => e.caret_on = !e.caret_on,
            WM_CHAR => {
                let t = e.text.as_mut()?;
                let c = w.0 as u16;
                thread_local!(static HIGH: std::cell::Cell<u16> = const { std::cell::Cell::new(0) });
                if (0xD800..0xDC00).contains(&c) {
                    HIGH.set(c);
                } else if c >= 32 && c != 127 || c == 13 {
                    let units = [HIGH.take(), c];
                    let s = String::from_utf16_lossy(if units[0] != 0 { &units } else { &units[1..] });
                    t.buf.insert(&s.replace('\r', "\n"));
                }
                e.caret_on = true;
            }
            WM_IME_STARTCOMPOSITION => {
                e.place_ime(cx, hwnd);
            }
            WM_IME_COMPOSITION => {
                let t = e.text.as_mut()?;
                let done = l.0 as u32 & GCS_RESULTSTR.0 != 0;
                t.comp = if l.0 as u32 & GCS_COMPSTR.0 != 0 { composition(hwnd) } else { String::new() };
                e.place_ime(cx, hwnd);
                invalidate(hwnd);
                // The default handler turns the result into WM_CHAR.
                if done {
                    return None;
                }
            }
            WM_IME_ENDCOMPOSITION => {
                e.text.as_mut()?.comp.clear();
                invalidate(hwnd);
                return None;
            }
            _ => return None,
        }
        invalidate(hwnd);
        Some(LRESULT(0))
    }

    // MARK: painting

    fn paint(&mut self, cx: &mut Ctx, i: usize) {
        if self.try_paint(cx, i).is_err() {
            // Device lost: rebuild everything on the next frame.
            self.screens[i].target = None;
            if self.try_paint(cx, i).is_err() {
                self.screens[i].target = None;
            }
        }
    }

    fn try_paint(&mut self, cx: &Ctx, i: usize) -> Result<()> {
        let bar_here = self.bar_screen() == Some(i) && ModeBar::is_useful(cx);
        let sc = &mut self.screens[i];
        let (w, h) = (sc.frame.w, sc.frame.h);
        if sc.target.is_none() {
            let rt = cx.gfx.window_target(sc.hwnd, w, h, 96.0, true)?;
            let frame = Tiles::new(&rt, &sc.frame)?;
            let src = match &self.phase {
                Phase::Edit(e) if e.screen == i && e.origin != Origin::New => Some(Tiles::new(&rt, &e.src)?),
                _ => None,
            };
            sc.target = Some(Target { rt, frame, src, pix: Pixelated::default() });
        }
        let t = sc.target.as_mut().unwrap();
        let k = sc.mon.scale;
        let screen = r(0.0, 0.0, w as f32, h as f32);
        let rt = t.rt.clone();
        unsafe { rt.BeginDraw() };
        let d = Painter::new(&cx.gfx, &rt)?;
        d.transform(scale_offset(1.0, 0.0, 0.0));
        d.tiles(&t.frame, screen, screen);
        match &mut self.phase {
            Phase::Select { drag, hover, at } => {
                d.rect(screen, 0, 0.28);
                let dragged = drag.filter(|(m, a, b)| *m == i && !is_click(*a, *b, k)).map(|(_, a, b)| R::spanning(a, b));
                let show = dragged.or(hover.filter(|h| h.0 == i).map(|h| h.1)).and_then(|b| b.intersect(screen));
                if let Some(b) = show {
                    d.clip(b, || d.tiles(&t.frame, screen, screen));
                    if dragged.is_some() {
                        d.dashed(b, ACCENT, 0.9, (1.5 * k).round());
                    } else {
                        // Inside, to be seen around maximized windows too.
                        let line = (2.0 * k).round();
                        d.frame(b.inset(line / 2.0), ACCENT, 1.0, line);
                    }
                    let label = format!("{} × {}", b.w.round(), b.h.round());
                    let ty = ty(12.0 * k);
                    let (tw, th) = cx.gfx.measure(&label, ty, 1e4);
                    let bg = layout::badge(b, screen, tw + 12.0 * k, th + 4.0 * k);
                    d.round(bg, 4.0 * k, 0, 0.62);
                    d.text(&label, bg, ty.center(), WHITE, 1.0);
                }
                if let Some((_, q)) = at.filter(|a| a.0 == i && !(bar_here && self.bar.over)) {
                    paint_loupe(&d, &sc.frame, q, screen, k);
                }
            }
            Phase::Edit(e) if e.screen == i => e.paint(cx, &d, t, screen, k),
            Phase::Record(s) if s.screen == i => s.paint(cx, &d, &t.frame, screen),
            Phase::Edit(_) | Phase::Record(_) => d.rect(screen, 0, 0.45),
        }
        if bar_here {
            self.bar.mode = match &self.phase {
                Phase::Select { .. } => self.bar.mode,
                Phase::Edit(e) if e.ed.tool == Tool::Ocr => Mode::Text,
                Phase::Edit(_) => Mode::Shot,
                Phase::Record(_) => Mode::Record,
            };
            // The toolbars may need the same place.
            let b = self.bar.place(cx, screen, k);
            let taken = matches!(&self.phase, Phase::Edit(e) if e.hits.iter().any(|h| h.0.intersect(b).is_some()));
            if taken {
                self.bar.hide();
            } else {
                self.bar.paint(cx, &d, screen, k);
            }
        } else if self.bar_screen().is_none() {
            self.bar.hide();
        }
        unsafe { rt.EndDraw(None, None) }
    }
}

/// Magnified pixels around the mouse, with the position and color of the one in
/// the middle.
fn paint_loupe(d: &Painter, img: &Image, mouse: P, screen: R, k: f32) {
    let last = p(screen.w - 1.0, screen.h - 1.0);
    let mouse = p(mouse.x.clamp(0.0, last.x), mouse.y.clamp(0.0, last.y));
    // Whole pixels, or the grid would blur.
    let cell = (LOUPE_CELL * k).round();
    let (cols, rows) = LOUPE;
    let (w, h, text) = (cols as f32 * cell, rows as f32 * cell, (LOUPE_TEXT * k).round());
    let line = k.round().max(1.0);
    let b = layout::loupe(mouse, screen, w + 2.0 * line, h + text + 2.0 * line, (20.0 * k).round());
    let b = r(b.x.round(), b.y.round(), b.w, b.h);
    d.shadow(b, 0.0, 0.3);
    d.rect(b, 0x1E1E1D, 1.0);
    let view = r(b.x + line, b.y + line, w, h);
    let (mx, my) = (mouse.x as i32, mouse.y as i32);
    for row in 0..rows {
        for col in 0..cols {
            let (x, y) = (mx + col - cols / 2, my + row - rows / 2);
            // Beyond the edge of the screen it stays dark.
            if (0..img.w as i32).contains(&x) && (0..img.h as i32).contains(&y) {
                let [blue, green, red, _] = img.pixel(x as u32, y as u32);
                let at = r(view.x + col as f32 * cell, view.y + row as f32 * cell, cell, cell);
                d.rect(at, u32::from_be_bytes([0, red, green, blue]), 1.0);
            }
        }
    }
    let mid = r(view.x + (cols / 2) as f32 * cell, view.y + (rows / 2) as f32 * cell, cell, cell);
    d.rect(r(view.x, mid.y, mid.x - view.x, cell), ACCENT, 0.35);
    d.rect(r(mid.right(), mid.y, view.right() - mid.right(), cell), ACCENT, 0.35);
    d.rect(r(mid.x, view.y, cell, mid.y - view.y), ACCENT, 0.35);
    d.rect(r(mid.x, mid.bottom(), cell, view.bottom() - mid.bottom()), ACCENT, 0.35);
    d.frame(mid.inset(-line / 2.0), 0, 1.0, line);
    d.frame(mid.inset(-line * 1.5), WHITE, 1.0, line);
    d.frame(b.inset(line / 2.0), WHITE, 0.5, line);

    let [blue, green, red, _] = img.pixel(mx as u32, my as u32);
    let color = u32::from_be_bytes([0, red, green, blue]);
    let row = |i: f32| r(view.x + 8.0 * k, view.bottom() + (4.0 + i * 18.0) * k, w - 16.0 * k, 18.0 * k);
    let t = ty(12.0 * k);
    d.text(&format!("X {mx}   Y {my}"), row(0.0), t, WHITE, 0.92);
    let swatch = r(row(1.0).x, row(1.0).y + 4.0 * k, 10.0 * k, 10.0 * k);
    d.rect(swatch, color, 1.0);
    d.frame(swatch, WHITE, 0.6, line);
    let value = R::from_edges(swatch.right() + 6.0 * k, row(1.0).y, view.right(), row(1.0).bottom());
    d.text(&format!("#{color:06X}   {red}, {green}, {blue}"), value, t, WHITE, 0.92);
}

fn composition(hwnd: HWND) -> String {
    unsafe {
        let imc = ImmGetContext(hwnd);
        let n = ImmGetCompositionStringW(imc, GCS_COMPSTR, None, 0).max(0) as usize;
        let mut buf = vec![0u16; n / 2];
        ImmGetCompositionStringW(imc, GCS_COMPSTR, Some(buf.as_mut_ptr() as *mut _), n as u32);
        let _ = ImmReleaseContext(hwnd, imc);
        String::from_utf16_lossy(&buf)
    }
}

type Item = (Btn, &'static str, Text);
/// Editing the picture, other things to do with it, finishing.
const GROUPS: [&[Item]; 3] = [
    &[
        (Btn::Tool(Tool::Select), icons::CURSOR, Text("选择", "Select")),
        (Btn::Tool(Tool::Rect), icons::RECT, Text("矩形（Shift 正方形）", "Rectangle (Shift: square)")),
        (Btn::Tool(Tool::Ellipse), icons::ELLIPSE, Text("椭圆（Shift 正圆）", "Ellipse (Shift: circle)")),
        (Btn::Tool(Tool::Line), icons::LINE, Text("直线（Shift 对齐 45°）", "Line (Shift: 45° steps)")),
        (Btn::Tool(Tool::Arrow), icons::ARROW, Text("箭头（Shift 对齐 45°）", "Arrow (Shift: 45° steps)")),
        (Btn::Tool(Tool::Step), icons::STEP, Text("序号（N），拖动带箭头，双击改数字", "Number (N). Drag for an arrow, double-click to change")),
        (Btn::Tool(Tool::Pen), icons::PEN, Text("画笔", "Brush")),
        (Btn::Tool(Tool::Text), icons::TEXT, Text("文字", "Text")),
        (Btn::Tool(Tool::Mosaic), icons::MOSAIC, Text("涂黑 / 马赛克", "Blackout / Mosaic")),
        (Btn::Tool(Tool::Spot), icons::SPOT, Text("高亮选框（Shift 正方形、正圆）", "Spotlight (Shift: square, circle)")),
        (Btn::Tool(Tool::Crop), icons::CROP, Text("裁剪", "Crop")),
    ],
    &[
        (Btn::Tool(Tool::Ocr), icons::OCR, Text("文字识别", "Text Recognition")),
        (Btn::Tool(Tool::Qr), icons::QR, Text("二维码识别", "Scan QR Code")),
        (Btn::Long, icons::LONG, Text("长截图（L）", "Long Screenshot (L)")),
        (Btn::Pin, icons::PIN, Text("贴在屏幕上（P）", "Pin (P)")),
    ],
    &[
        (Btn::Undo, icons::UNDO, Text("撤销（Ctrl+Z，重做 Ctrl+Y）", "Undo (Ctrl+Z, redo with Ctrl+Y)")),
        (Btn::Save, icons::SAVE, Text("保存到桌面（Ctrl+S）", "Save to Desktop (Ctrl+S)")),
        (Btn::Cancel, icons::CLOSE, Text("取消（Esc）", "Cancel (Esc)")),
        (Btn::Confirm, icons::CHECK, Text("完成并复制（双击或回车）", "Done and copy (double-click or Enter)")),
    ],
];

/// Nothing for the buttons that are always there.
fn feature(b: Btn) -> Option<Feature> {
    Some(match b {
        Btn::Tool(t) => match t {
            Tool::Select => return None,
            Tool::Rect => Feature::Rect,
            Tool::Ellipse => Feature::Ellipse,
            Tool::Line => Feature::Line,
            Tool::Arrow => Feature::Arrow,
            Tool::Step => Feature::Step,
            Tool::Pen => Feature::Pen,
            Tool::Text => Feature::Text,
            Tool::Mosaic => Feature::Mosaic,
            Tool::Spot => Feature::Spot,
            Tool::Crop => Feature::Crop,
            Tool::Ocr => Feature::Ocr,
            Tool::Qr => Feature::Qr,
        },
        Btn::Long => Feature::Long,
        Btn::Pin => Feature::Pin,
        Btn::Save => Feature::Save,
        _ => return None,
    })
}

/// The groups without what is hidden in the settings.
fn groups(hidden: Hidden) -> Vec<Vec<Item>> {
    let shown = |i: &&Item| feature(i.0).is_none_or(|f| hidden.shows(f));
    let groups = GROUPS.iter().map(|g| g.iter().filter(shown).copied().collect::<Vec<_>>());
    groups.filter(|g| !g.is_empty()).collect()
}

const BUTTON: f32 = 36.0;
const GAP: f32 = 4.0;
/// Extra room between groups, with a line in the middle.
const SPLIT: f32 = 13.0;
const BAR_PAD: f32 = 8.0;
/// Radius of the slider knob.
const KNOB: f32 = 8.0;
const BAR_H: f32 = BUTTON + 2.0 * BAR_PAD;

const NO_LONG: Text = Text("长截图要在标注之前开始，历史图片不支持", "A long screenshot has to start before you annotate, and not from Recent");

/// Room for one font name, including the gap.
fn font_step() -> f32 {
    if english() { 46.0 } else { 40.0 }
}

/// Room for the name of the dimming slider.
fn dim_label() -> f32 {
    if english() { 58.0 } else { 32.0 }
}

/// Room for the two mosaic modes.
fn mode_width() -> f32 {
    if english() { 144.0 } else { 120.0 }
}

impl Edit {
    fn new(screen: usize, ed: Editor, src: Image, origin: Origin, zoom: f32, offset: P) -> Edit {
        Edit {
            screen,
            ed,
            src,
            origin,
            zoom,
            offset,
            hits: Vec::new(),
            hover: None,
            down: None,
            mouse: p(-1.0, -1.0),
            text: None,
            caret_on: true,
            status: None,
            words: Vec::new(),
            word_sel: None,
            word_drag: false,
            sheet: None,
            panel_at: None,
            panel_grab: P::default(),
            codes: Vec::new(),
            code: None,
        }
    }

    fn model(&self, q: P) -> P {
        p((q.x - self.offset.x) / self.zoom, (q.y - self.offset.y) / self.zoom)
    }

    fn view(&self, q: P) -> P {
        p(q.x * self.zoom + self.offset.x, q.y * self.zoom + self.offset.y)
    }

    fn view_rect(&self, b: R) -> R {
        let o = self.view(p(b.x, b.y));
        r(o.x, o.y, b.w * self.zoom, b.h * self.zoom)
    }

    /// Only a fresh selection is still on the live screen, and annotations
    /// would have nothing to stick to.
    fn can_go_long(&self) -> bool {
        self.origin == Origin::New && self.ed.annotations.is_empty() && self.text.is_none() && self.ed.crop_draft.is_none()
    }

    /// Moves a picture that is taller than the screen.
    fn scroll(&mut self, dy: f32, screen: f32, k: f32) {
        let height = self.ed.bounds.h * self.zoom;
        if self.origin == Origin::New || height <= screen || self.ed.gesture.is_some() || self.text.is_some() {
            return;
        }
        // The end can be pulled up far enough to clear the toolbar.
        let end = screen - height - 180.0 * k;
        self.offset.y = (self.offset.y + dy).clamp(end, 12.0 * k).round();
        self.status = None;
    }

    /// Grab radius for handles, in model units.
    fn grab(&self, k: f32) -> f32 {
        8.0 * k / self.zoom
    }

    fn button_at(&self, q: P) -> Option<Btn> {
        self.hits.iter().rev().find(|(b, _)| b.contains(q)).map(|h| h.1)
    }

    fn enabled(&self, b: Btn) -> bool {
        match b {
            Btn::Undo => self.ed.can_undo(),
            Btn::Long => self.can_go_long(),
            Btn::CopySelected => self.word_sel.is_some(),
            Btn::CopyAll => !self.words.is_empty(),
            _ => true,
        }
    }

    fn cursor(&self, k: f32) -> Option<PCWSTR> {
        if self.down == Some(Btn::Panel) || self.down.is_none() && self.hover == Some(Btn::Panel) {
            return Some(IDC_SIZEALL);
        }
        if self.down == Some(Btn::Dim) || self.button_at(self.mouse).is_some() && self.ed.gesture.is_none() {
            return Some(IDC_ARROW);
        }
        let q = self.model(self.mouse);
        if let (Some(b), Some(_)) = (self.text_rect_cached(), &self.text) {
            if b.contains(q) {
                return Some(IDC_IBEAM);
            }
        }
        let by_edge = |(x, y): (i8, i8)| match (x * y, x) {
            (1, _) => IDC_SIZENWSE,
            (-1, _) => IDC_SIZENESW,
            (_, 0) => IDC_SIZENS,
            _ => IDC_SIZEWE,
        };
        if self.ed.tool == Tool::Crop {
            return Some(match self.ed.crop_edge_at(q, self.grab(k)) {
                Some(e) => by_edge(e),
                None if self.ed.crop_draft.is_some_and(|c| c.contains(q)) => IDC_SIZEALL,
                None => IDC_CROSS,
            });
        }
        if let Some(h) = self.ed.handle_at(q, self.grab(k)) {
            return Some(match h {
                Handle::Edge(x, y) => by_edge((x, y)),
                Handle::TextCorner => IDC_SIZENWSE,
                Handle::Rotate => IDC_HAND,
                _ => IDC_CROSS,
            });
        }
        if self.ed.tool == Tool::Qr {
            return Some(if self.code_at(q).is_some() { IDC_HAND } else { IDC_ARROW });
        }
        if !self.ed.crop.contains(q) {
            return Some(IDC_ARROW);
        }
        match self.ed.tool {
            Tool::Select if self.ed.hit(q).is_some() => Some(IDC_SIZEALL),
            Tool::Select => Some(IDC_ARROW),
            Tool::Step if self.ed.step_at(q).is_some() => Some(IDC_SIZEALL),
            // The brush outline is drawn at its true size instead.
            Tool::Mosaic => None,
            Tool::Ocr | Tool::Text => Some(IDC_IBEAM),
            _ => Some(IDC_CROSS),
        }
    }

    // MARK: pointer

    fn moved(&mut self, cx: &mut Ctx, k: f32, shift: bool) {
        let q = self.model(self.mouse);
        self.hover = if self.ed.gesture.is_none() { self.button_at(self.mouse) } else { None };
        if self.word_drag {
            if let (Some((_, end)), Some(n)) = (&mut self.word_sel, ocr::nearest(&self.words, q)) {
                *end = n;
            }
        } else if self.text.as_ref().is_some_and(|t| t.selecting) {
            let at = self.caret_from(cx, q);
            self.text.as_mut().unwrap().buf.set_caret(at, true);
        } else if self.down == Some(Btn::Dim) {
            self.slide(cx, k);
        } else if self.down == Some(Btn::Panel) {
            self.panel_at = Some(p(self.mouse.x / k - self.panel_grab.x, self.mouse.y / k - self.panel_grab.y));
        } else {
            self.ed.pointer_drag(q, shift);
        }
    }

    /// Follows the mouse with the veil slider.
    fn slide(&mut self, cx: &mut Ctx, k: f32) {
        let Some((b, _)) = self.hits.iter().find(|h| h.1 == Btn::Dim) else { return };
        let (from, len) = (b.x + KNOB * k, b.w - 2.0 * KNOB * k);
        let f = ((self.mouse.x - from) / len).clamp(0.0, 1.0);
        // Whole percent, as shown next to it.
        self.ed.drag_dim(((DIM.0 + f * (DIM.1 - DIM.0)) * 100.0).round() / 100.0);
        cx.style.dim = self.ed.style.dim;
    }

    fn pressed(&mut self, cx: &mut Ctx, hwnd: HWND, k: f32, shift: bool) {
        self.down = self.button_at(self.mouse);
        if self.down == Some(Btn::Dim) {
            self.ed.begin_dim();
            self.slide(cx, k);
        }
        if self.down == Some(Btn::Panel) {
            if let Some((b, _)) = self.hits.iter().find(|h| h.1 == Btn::Panel) {
                self.panel_grab = p((self.mouse.x - b.x) / k, (self.mouse.y - b.y) / k);
            }
        }
        if self.down.is_some() {
            return;
        }
        self.status = None;
        let q = self.model(self.mouse);
        if self.text.is_some() {
            if self.text_rect(cx).is_some_and(|b| b.inset(-6.0 * k / self.zoom).contains(q)) {
                let at = self.caret_from(cx, q);
                let t = self.text.as_mut().unwrap();
                t.buf.set_caret(at, shift);
                t.selecting = true;
                self.caret_on = true;
                return;
            }
            self.commit_text(cx, hwnd);
            // This click only ends editing; the next one places new text.
            if self.ed.tool == Tool::Text {
                return;
            }
        }
        match self.ed.tool {
            Tool::Text => {
                if self.ed.handle_at(q, self.grab(k)).is_some() {
                    self.ed.pointer_down(q, self.grab(k));
                } else if let Some(a) = self.ed.hit(q).filter(|a| matches!(a.kind, Kind::Text { .. })).cloned() {
                    self.edit_text(hwnd, &a);
                } else if self.ed.crop.contains(q) {
                    let size = cx.style.font_size * self.ed.scale;
                    self.ed.selected = None;
                    self.text = Some(TextBox {
                        buf: TextEdit::default(),
                        pos: q.offset(0.0, -Gfx::note_line_height(size) / 2.0),
                        id: None,
                        font: cx.style.font,
                        size,
                        color: cx.style.text_color,
                        angle: 0.0,
                        comp: String::new(),
                        selecting: false,
                    });
                    self.start_typing(hwnd);
                }
            }
            Tool::Ocr => {
                self.word_sel = ocr::nearest(&self.words, q)
                    .filter(|n| self.words[*n].rect.inset(-self.words[*n].rect.h).contains(q))
                    .map(|n| (n, n));
                self.word_drag = self.word_sel.is_some();
            }
            Tool::Qr => self.code = self.code_at(q),
            _ => self.ed.pointer_down(q, self.grab(k)),
        }
    }

    fn released(&mut self, cx: &mut Ctx, hwnd: HWND, _k: f32) {
        if let Some(b) = self.down.take() {
            if b == Btn::Dim {
                return self.ed.pointer_up();
            }
            if self.button_at(self.mouse) == Some(b) && self.enabled(b) {
                self.click(cx, hwnd, b);
            }
            return;
        }
        self.word_drag = false;
        if let Some(t) = &mut self.text {
            t.selecting = false;
        }
        self.ed.pointer_up();
    }

    fn double_click(&mut self, cx: &mut Ctx, hwnd: HWND, k: f32) {
        if self.button_at(self.mouse).is_some() {
            return self.pressed(cx, hwnd, k, false);
        }
        let q = self.model(self.mouse);
        match self.ed.tool {
            Tool::Crop => {
                if self.ed.crop_draft.is_some_and(|c| c.contains(q)) {
                    self.ed.set_tool(Tool::Select);
                }
            }
            Tool::Select => match self.ed.hit(q).cloned() {
                Some(a) if matches!(a.kind, Kind::Text { .. }) => self.edit_text(hwnd, &a),
                Some(a) if matches!(a.kind, Kind::Step { .. }) => self.ed.begin_number(a.id),
                _ if self.ed.crop.contains(q) => cx.cmds.push(Cmd::Confirm),
                _ => {}
            },
            Tool::Step if self.ed.step_at(q).is_some() => {
                let id = self.ed.step_at(q).unwrap().id;
                self.ed.begin_number(id);
            }
            _ => self.pressed(cx, hwnd, k, false),
        }
    }

    /// Leaves the current mode first; cancels the capture only when idle.
    fn right_click(&mut self, cx: &mut Ctx, hwnd: HWND) {
        if self.code.take().is_some() {
            return;
        }
        let idle = self.ed.tool == Tool::Select
            && self.text.is_none()
            && self.ed.selected.is_none()
            && self.ed.gesture.is_none();
        if idle {
            return cx.cmds.push(Cmd::EndSession);
        }
        self.stop_typing(hwnd);
        self.ed.cancel_gesture();
        self.ed.crop_draft = None;
        self.switch(cx, hwnd, Tool::Select);
        self.ed.selected = None;
    }

    fn switch(&mut self, cx: &mut Ctx, hwnd: HWND, tool: Tool) {
        self.commit_text(cx, hwnd);
        // Late OCR and QR results must not show up in another tool.
        cx.gen += 1;
        self.words.clear();
        self.word_sel = None;
        self.sheet = None;
        self.panel_at = None;
        self.codes.clear();
        self.code = None;
        self.status = None;
        self.ed.set_tool(tool);
        match tool {
            Tool::Ocr => cx.cmds.push(Cmd::EditOcr),
            Tool::Qr => cx.cmds.push(Cmd::EditQr),
            _ => {}
        }
    }

    fn click(&mut self, cx: &mut Ctx, hwnd: HWND, b: Btn) {
        match b {
            Btn::Tool(t) => self.switch(cx, hwnd, t),
            Btn::Undo => self.undo(cx, hwnd, false),
            Btn::Long => cx.cmds.push(Cmd::Long),
            Btn::Pin => cx.cmds.push(Cmd::Pin),
            Btn::Save => cx.cmds.push(Cmd::SaveEdit),
            Btn::Cancel => cx.cmds.push(Cmd::EndSession),
            Btn::Confirm => cx.cmds.push(Cmd::Confirm),
            Btn::Stroke(w) => {
                cx.style.stroke = w as f32;
                self.ed.style = cx.style;
                self.ed.restyle_shape(Some(w as f32), None);
            }
            Btn::Color(c) => self.set_color(cx, c),
            Btn::Palette => {
                let initial = if self.text_mode() { cx.style.text_color } else { cx.style.stroke_color };
                cx.modal.push(Modal::PickColor { owner: hwnd, initial });
            }
            Btn::Font(f) => {
                cx.style.font = f;
                self.restyle_text(cx, Some(f), None, None);
            }
            Btn::Smaller | Btn::Larger => {
                const SIZES: [f32; 11] = [10.0, 12.0, 14.0, 16.0, 18.0, 24.0, 32.0, 48.0, 64.0, 72.0, 96.0];
                let now = self.text_size(cx).round();
                let next = if b == Btn::Larger {
                    SIZES.iter().find(|s| **s > now)
                } else {
                    SIZES.iter().rev().find(|s| **s < now)
                };
                if let Some(s) = next {
                    cx.style.font_size = *s;
                    self.restyle_text(cx, None, Some(*s), None);
                }
            }
            Btn::Brush(w) => {
                cx.style.brush = w as f32;
                self.ed.style = cx.style;
            }
            Btn::Mode(m) => {
                cx.style.mosaic = m;
                self.ed.style = cx.style;
            }
            Btn::Shape(s) => {
                self.ed.set_shape(s);
                cx.style.shape = s;
            }
            Btn::CopyAll => cx.cmds.push(Cmd::CopyText(ocr::join(&self.words))),
            Btn::CopySelected => self.copy_words(cx),
            Btn::CopyTable => {
                if let Some(s) = &self.sheet {
                    let rows = &s.table.rows;
                    let (html, text) = (table_export::html(rows), table_export::tsv(rows));
                    cx.cmds.push(Cmd::CopyTable { html: Some(html), text, done: s.copied() });
                }
            }
            Btn::CopyMarkdown => {
                if let Some(s) = &self.sheet {
                    let done = tr("已复制 Markdown 表格", "Markdown table copied").into();
                    cx.cmds.push(Cmd::CopyTable { html: None, text: table_export::markdown(&s.table.rows), done });
                }
            }
            Btn::QrCopy | Btn::QrOpen => {
                if let Some(c) = self.code.and_then(|n| self.codes.get(n)) {
                    let t = c.text.clone();
                    cx.cmds.push(if b == Btn::QrOpen { Cmd::OpenLink(t) } else { Cmd::CopyText(t) });
                }
            }
            Btn::Bar | Btn::Panel | Btn::Dim => {}
        }
    }

    fn copy_words(&self, cx: &mut Ctx) {
        if let Some((a, b)) = self.word_sel {
            cx.cmds.push(Cmd::CopyText(ocr::join(&self.words[a.min(b)..=a.max(b)])));
        }
    }

    fn undo(&mut self, cx: &mut Ctx, hwnd: HWND, redo: bool) {
        // Results on screen belong to the image before the change.
        if matches!(self.ed.tool, Tool::Ocr | Tool::Qr) {
            self.switch(cx, hwnd, Tool::Select);
        }
        self.commit_text(cx, hwnd);
        if redo {
            self.ed.redo();
        } else {
            self.ed.undo();
        }
    }

    fn code_at(&self, q: P) -> Option<usize> {
        self.codes.iter().position(|c| {
            let xs = c.quad.map(|v| v.x);
            let ys = c.quad.map(|v| v.y);
            let min = |a: [f32; 4]| a.into_iter().fold(f32::MAX, f32::min);
            let max = |a: [f32; 4]| a.into_iter().fold(f32::MIN, f32::max);
            R::from_edges(min(xs), min(ys), max(xs), max(ys)).contains(q)
        })
    }

    // MARK: style

    fn text_mode(&self) -> bool {
        self.text.is_some()
            || self.ed.tool == Tool::Text
            || self.ed.selection().is_some_and(|a| matches!(a.kind, Kind::Text { .. }))
    }

    fn spot_mode(&self) -> bool {
        self.ed.tool == Tool::Spot || self.ed.selection().is_some_and(|a| matches!(a.kind, Kind::Spot { .. }))
    }

    fn text_size(&self, cx: &Ctx) -> f32 {
        if let Some(t) = &self.text {
            return t.size / self.ed.scale;
        }
        match self.ed.selection().map(|a| &a.kind) {
            Some(Kind::Text { size, .. }) => size / self.ed.scale,
            _ => cx.style.font_size,
        }
    }

    fn set_color(&mut self, cx: &mut Ctx, c: Color) {
        if self.text_mode() {
            cx.style.text_color = c;
            self.restyle_text(cx, None, None, Some(c));
        } else {
            cx.style.stroke_color = c;
            self.ed.restyle_shape(None, Some(c));
        }
        self.ed.style = cx.style;
    }

    fn restyle_text(&mut self, cx: &Ctx, font: Option<Font>, size: Option<f32>, color: Option<Color>) {
        self.ed.style = cx.style;
        let px = size.map(|s| s * self.ed.scale);
        if let Some(t) = &mut self.text {
            t.font = font.unwrap_or(t.font);
            t.size = px.unwrap_or(t.size);
            t.color = color.unwrap_or(t.color);
            return;
        }
        let Some(mut a) = self.ed.selection().cloned() else { return };
        if let Kind::Text { text, frame, font: f, size: s, .. } = &mut a.kind {
            *f = font.unwrap_or(*f);
            *s = px.unwrap_or(*s);
            a.color = color.unwrap_or(a.color);
            let (w, h) = cx.gfx.measure_note(text, *f, *s);
            *frame = r(frame.x, frame.y, w, h);
            self.ed.replace(a);
        }
    }

    // MARK: text

    fn edit_text(&mut self, hwnd: HWND, a: &Annotation) {
        if let Kind::Text { text, frame, font, size, angle } = &a.kind {
            self.text = Some(TextBox {
                buf: TextEdit::new(text),
                pos: p(frame.x, frame.y),
                id: Some(a.id),
                font: *font,
                size: *size,
                color: a.color,
                angle: *angle,
                comp: String::new(),
                selecting: false,
            });
            self.ed.selected = None;
            self.start_typing(hwnd);
        }
    }

    fn start_typing(&mut self, hwnd: HWND) {
        self.caret_on = true;
        unsafe {
            let _ = ImmAssociateContextEx(hwnd, HIMC::default(), IACE_DEFAULT);
            SetTimer(Some(hwnd), CARET_TIMER, 530, None);
        }
    }

    fn stop_typing(&mut self, hwnd: HWND) -> Option<TextBox> {
        let t = self.text.take()?;
        unsafe {
            let _ = KillTimer(Some(hwnd), CARET_TIMER);
            let _ = ImmAssociateContextEx(hwnd, HIMC::default(), 0);
        }
        Some(t)
    }

    fn commit_text(&mut self, cx: &Ctx, hwnd: HWND) {
        self.ed.end_number(true);
        let Some(t) = self.stop_typing(hwnd) else { return };
        let text = t.buf.text();
        let (w, h) = cx.gfx.measure_note(&text, t.font, t.size);
        let frame = r(t.pos.x, t.pos.y, w, h);
        match t.id {
            None => self.ed.add_text(text, frame, t.font, t.size, t.color),
            Some(id) if text.trim().is_empty() => {
                self.ed.selected = Some(id);
                self.ed.delete_selected();
            }
            Some(id) => {
                let kind = Kind::Text { text, frame, font: t.font, size: t.size, angle: t.angle };
                self.ed.replace(Annotation { id, kind, color: t.color, width: 0.0 });
                self.ed.selected = Some(id);
            }
        }
    }

    /// Box contents including the pending IME text.
    fn shown_text(t: &TextBox) -> String {
        let (a, _) = t.buf.range();
        let s = t.buf.text();
        if t.comp.is_empty() {
            return s;
        }
        let at = s.char_indices().nth(a).map_or(s.len(), |c| c.0);
        format!("{}{}{}", &s[..at], t.comp, &s[at..])
    }

    fn text_rect(&self, cx: &Ctx) -> Option<R> {
        let t = self.text.as_ref()?;
        let (w, h) = cx.gfx.measure_note(&Self::shown_text(t), t.font, t.size);
        Some(r(t.pos.x, t.pos.y, w.max(t.size * 0.6), h))
    }

    /// Cheap estimate for cursor feedback only.
    fn text_rect_cached(&self) -> Option<R> {
        let t = self.text.as_ref()?;
        let lines = t.buf.lines();
        let n = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
        Some(r(t.pos.x, t.pos.y, (n * t.size * 0.7).max(t.size), lines.len() as f32 * Gfx::note_line_height(t.size)))
    }

    /// Top of the caret for a character index, in model units.
    fn caret_pos(&self, cx: &Ctx, i: usize) -> P {
        let t = self.text.as_ref().unwrap();
        let (line, col) = t.buf.line_col(i);
        let prefix: String = t.buf.lines()[line].chars().take(col).collect();
        let x = if prefix.is_empty() { 0.0 } else { cx.gfx.text_width(&prefix, ty(t.size).font(t.font)) };
        p(t.pos.x + x, t.pos.y + line as f32 * Gfx::note_line_height(t.size))
    }

    fn caret_from(&self, cx: &Ctx, q: P) -> usize {
        let t = self.text.as_ref().unwrap();
        let lines = t.buf.lines();
        let line = ((q.y - t.pos.y) / Gfx::note_line_height(t.size)).floor().clamp(0.0, lines.len() as f32 - 1.0) as usize;
        let start = t.buf.index_at(line, 0);
        (0..=lines[line].chars().count())
            .map(|c| start + c)
            .min_by(|a, b| {
                let d = |i: usize| (self.caret_pos(cx, i).x - q.x).abs();
                d(*a).total_cmp(&d(*b))
            })
            .unwrap_or(start)
    }

    fn place_ime(&self, cx: &Ctx, hwnd: HWND) {
        let Some(t) = &self.text else { return };
        let q = self.view(self.caret_pos(cx, t.buf.range().0));
        let h = Gfx::note_line_height(t.size) * self.zoom;
        let pos = POINT { x: q.x as i32, y: (q.y + h) as i32 };
        unsafe {
            let imc = ImmGetContext(hwnd);
            let comp = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: pos, rcArea: RECT::default() };
            let _ = ImmSetCompositionWindow(imc, &comp);
            let cand = CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_CANDIDATEPOS, ptCurrentPos: pos, rcArea: RECT::default() };
            let _ = ImmSetCandidateWindow(imc, &cand);
            let _ = ImmReleaseContext(hwnd, imc);
        }
    }

    // MARK: keyboard

    fn key(&mut self, cx: &mut Ctx, hwnd: HWND, vk: u16) {
        let ctrl = key_down(VK_CONTROL) && !key_down(VK_MENU);
        let shift = key_down(VK_SHIFT);
        let hidden = cx.settings.hidden;
        let shows = |f| hidden.shows(f);
        let vk = VIRTUAL_KEY(vk);
        match vk {
            VK_Z | VK_Y if ctrl => return self.undo(cx, hwnd, vk == VK_Y || shift),
            VK_S if ctrl && !shows(Feature::Save) => return,
            VK_S if ctrl => return cx.cmds.push(Cmd::SaveEdit),
            _ => {}
        }
        if let Some(t) = &mut self.text {
            let motion = match vk {
                VK_LEFT => Some(Motion::Left),
                VK_RIGHT => Some(Motion::Right),
                VK_UP => Some(Motion::Up),
                VK_DOWN => Some(Motion::Down),
                VK_HOME => Some(Motion::Home),
                VK_END => Some(Motion::End),
                _ => None,
            };
            if let Some(m) = motion {
                t.buf.motion(m, shift);
            }
            match vk {
                VK_ESCAPE => {
                    self.stop_typing(hwnd);
                }
                VK_RETURN if ctrl => self.commit_text(cx, hwnd),
                VK_BACK => t.buf.backspace(),
                VK_DELETE => t.buf.delete(),
                VK_A if ctrl => t.buf.select_all(),
                VK_C | VK_X if ctrl => {
                    let s = t.buf.selected();
                    if !s.is_empty() && super::sys::copy_text(cx.main, &s).is_ok() && vk == VK_X {
                        t.buf.insert("");
                    }
                }
                VK_V if ctrl => {
                    if let Some(s) = super::sys::paste_text(cx.main) {
                        t.buf.insert(&s);
                    }
                }
                _ => {}
            }
            self.caret_on = true;
            return;
        }
        if self.ed.typing().is_some() {
            return match vk {
                VK_ESCAPE => self.ed.end_number(false),
                VK_RETURN => self.ed.end_number(true),
                VK_BACK | VK_DELETE => self.ed.type_number(None),
                _ => {
                    if let 0x30..=0x39 | 0x60..=0x69 = vk.0 {
                        self.ed.type_number(Some(vk.0 as u32 & 0xF));
                    }
                }
            };
        }
        match vk {
            VK_ESCAPE => {
                if self.code.take().is_some() {
                } else if self.ed.gesture.is_some() {
                    self.ed.cancel_gesture();
                } else if self.ed.crop_draft.is_some() {
                    self.ed.undo();
                } else if matches!(self.ed.tool, Tool::Qr | Tool::Ocr) {
                    self.switch(cx, hwnd, Tool::Select);
                } else {
                    cx.cmds.push(Cmd::EndSession);
                }
            }
            VK_RETURN if self.ed.crop_draft.is_some() => self.ed.set_tool(Tool::Select),
            VK_RETURN => cx.cmds.push(Cmd::Confirm),
            VK_DELETE | VK_BACK => self.ed.delete_selected(),
            VK_N if !ctrl && shows(Feature::Step) => self.switch(cx, hwnd, Tool::Step),
            VK_P if !ctrl && shows(Feature::Pin) => cx.cmds.push(Cmd::Pin),
            VK_L if !ctrl && shows(Feature::Long) => {
                if self.can_go_long() {
                    cx.cmds.push(Cmd::Long);
                } else {
                    self.status = Some((NO_LONG.get().into(), false));
                }
            }
            VK_A if ctrl && !self.words.is_empty() => self.word_sel = Some((0, self.words.len() - 1)),
            VK_C if ctrl && self.word_sel.is_some() => self.copy_words(cx),
            VK_C if ctrl && self.ed.tool != Tool::Ocr => cx.cmds.push(Cmd::Confirm),
            _ => {}
        }
    }

    // MARK: painting

    fn paint(&mut self, cx: &Ctx, d: &Painter, t: &mut Target, screen: R, k: f32) {
        d.rect(screen, 0, 0.45);
        let z = self.zoom;
        let model = scale_offset(z, self.offset.x, self.offset.y);
        let identity = scale_offset(1.0, 0.0, 0.0);
        let cropping = self.ed.crop_draft;
        let area = self.view_rect(cropping.unwrap_or(self.ed.crop));
        let full = self.view_rect(self.ed.bounds);
        let bmp = t.src.as_ref().unwrap_or(&t.frame);
        if cropping.is_some() && t.src.is_some() {
            d.tiles(bmp, full, self.ed.bounds);
            d.rect(full, 0, 0.45);
        }
        let from = cropping.unwrap_or(self.ed.crop);
        d.tiles(bmp, area, from);

        // The canvas proper: everything that will be exported.
        let hide = self.text.as_ref().and_then(|t| t.id);
        d.clip(area, || {
            d.transform(model);
            let draft = match &self.ed.gesture {
                Some(Gesture::Create { draft, .. }) => Some(draft),
                _ => None,
            };
            let notes = self.ed.annotations.iter().chain(draft).filter(|a| hide != Some(a.id));
            d.annotations(notes, &self.src, &mut t.pix);
            self.paint_text_box(cx, d, k);
            d.transform(identity);
        });
        self.paint_marks(d, k);

        if cropping.is_some() {
            for i in 1..3 {
                let f = i as f32 / 3.0;
                let (x, y) = (area.x + area.w * f, area.y + area.h * f);
                d.line(p(x, area.y), p(x, area.bottom()), WHITE, 0.35, 1.0);
                d.line(p(area.x, y), p(area.right(), y), WHITE, 0.35, 1.0);
            }
            d.frame(area, ACCENT, 1.0, (1.5 * k).round());
            for e in EDGES {
                self.knob(d, edge_point(area, e), k);
            }
        } else {
            d.dashed(area, ACCENT, 0.9, (1.5 * k).round());
        }

        // True-size brush outline replaces the mouse cursor.
        let over_bar = self.button_at(self.mouse).is_some();
        if self.ed.tool == Tool::Mosaic && !over_bar && self.ed.crop.contains(self.model(self.mouse)) {
            let w = cx.style.brush * self.ed.scale * z;
            let c = self.mouse;
            match cx.style.mosaic {
                MosaicMode::Blackout => {
                    let b = r(c.x - w / 2.0, c.y - w / 2.0, w, w);
                    d.frame(b, 0, 0.8, 3.0);
                    d.frame(b, WHITE, 1.0, 1.0);
                }
                MosaicMode::Pixelate => {
                    d.ring(c, w / 2.0, 0, 0.8, 3.0);
                    d.ring(c, w / 2.0, WHITE, 1.0, 1.0);
                }
            }
        }

        d.transform(scale_offset(k, 0.0, 0.0));
        let dip = |b: R| r(b.x / k, b.y / k, b.w / k, b.h / k);
        // The visible part decides where the toolbar goes.
        let seen = area.intersect(screen).unwrap_or(area);
        self.paint_bars(cx, d, dip(seen), dip(screen), k);
        for (b, _) in &mut self.hits {
            *b = r(b.x * k, b.y * k, b.w * k, b.h * k);
        }
        d.transform(identity);
    }

    fn knob(&self, d: &Painter, c: P, k: f32) {
        d.disc(c, 5.0 * k, WHITE, 1.0);
        d.ring(c, 5.0 * k, ACCENT, 1.0, 1.5 * k);
    }

    /// Selection handles, OCR highlights and QR frames, in view space.
    fn paint_marks(&self, d: &Painter, k: f32) {
        let handles = if self.text.is_none() { self.ed.handles() } else { Vec::new() };
        if let Some(Annotation { kind: Kind::Text { frame, angle, .. }, .. }) = self.ed.selection() {
            let c = frame.center();
            let q = frame.corners().map(|v| self.view(v.rotated(c, *angle)));
            for i in 0..4 {
                d.line(q[i], q[(i + 1) % 4], ACCENT, 0.9, k);
            }
            let top = self.view(p(c.x, frame.y).rotated(c, *angle));
            if let Some((_, knob)) = handles.iter().find(|h| h.0 == Handle::Rotate) {
                d.line(top, self.view(*knob), ACCENT, 0.9, k);
            }
        }
        if let Some(Annotation { kind: Kind::Pen(points), width, .. }) = self.ed.selection() {
            d.dashed(self.view_rect(bounds_of(points).inset(-width / 2.0)).inset(-4.0 * k), ACCENT, 0.9, k);
        }
        if let Some(Annotation { id, kind: Kind::Step { at, radius, .. }, .. }) = self.ed.selection() {
            let typing = self.ed.typing() == Some(*id);
            d.ring(self.view(*at), radius * self.zoom + 3.0 * k, ACCENT, 0.9, if typing { 2.5 * k } else { k });
        }
        for (_, h) in &handles {
            self.knob(d, self.view(*h), k);
        }
        let sel = self.word_sel.map(|(a, b)| a.min(b)..=a.max(b));
        for (i, w) in self.words.iter().enumerate() {
            let b = self.view_rect(w.rect);
            if sel.as_ref().is_some_and(|s| s.contains(&i)) {
                d.rect(b.inset(-1.5 * k), 0x2878D0, 0.38);
            } else {
                d.line(p(b.x, b.bottom() + k), p(b.right(), b.bottom() + k), 0x2878D0, 0.55, k);
            }
        }
        for (i, c) in self.codes.iter().enumerate() {
            let on = self.code == Some(i);
            d.polygon(&c.quad.map(|q| self.view(q)), ACCENT, if on { 0.3 } else { 0.12 }, 2.5 * k);
        }
    }

    fn paint_text_box(&self, cx: &Ctx, d: &Painter, k: f32) {
        let (Some(t), Some(b)) = (&self.text, self.text_rect(cx)) else { return };
        let px = k / self.zoom;
        let lh = Gfx::note_line_height(t.size);
        let (a, z) = t.buf.range();
        if a != z && t.comp.is_empty() {
            let ((l0, _), (l1, _)) = (t.buf.line_col(a), t.buf.line_col(z));
            for l in l0..=l1 {
                let s = self.caret_pos(cx, if l == l0 { a } else { t.buf.index_at(l, 0) });
                let e = self.caret_pos(cx, if l == l1 { z } else { t.buf.index_at(l, usize::MAX) });
                d.rect(r(s.x, s.y, (e.x - s.x).max(3.0 * px), lh), 0x2878D0, 0.35);
            }
        }
        d.note(&Self::shown_text(t), b, t.font, t.size, 0.0, t.color);
        let mut c = self.caret_pos(cx, if t.comp.is_empty() { t.buf.caret } else { a });
        if !t.comp.is_empty() {
            let w = cx.gfx.text_width(&t.comp, ty(t.size).font(t.font));
            d.line(p(c.x, c.y + lh), p(c.x + w, c.y + lh), t.color.0, 0.9, px);
            c.x += w;
        }
        if self.caret_on {
            d.line(p(c.x, c.y + lh * 0.1), p(c.x, c.y + lh * 0.95), t.color.0, 1.0, 1.5 * px);
        }
        d.frame(b.inset(-4.0 * px), ACCENT, 0.8, px);
    }

    // MARK: toolbar (display-independent units)

    fn paint_bars(&mut self, cx: &Ctx, d: &Painter, area: R, screen: R, k: f32) {
        self.hits.clear();
        let (bg, fg, edge) = if cx.dark { (0x2B2B2A, 0xFFFFFF, 0xFFFFFF) } else { (0xFFFFFF, 0x262625, 0x000000) };
        let groups = groups(cx.settings.hidden);
        let count: usize = groups.iter().map(Vec::len).sum();
        let width = 2.0 * BAR_PAD + count as f32 * (BUTTON + GAP) - GAP + (groups.len() - 1) as f32 * SPLIT;
        let bar = layout::toolbar(area, screen, width, BAR_H);
        let plate = |b: R| {
            d.shadow(b, 12.0, 0.16);
            d.round(b, 12.0, bg, 0.98);
            d.round_frame(b, 12.0, edge, 0.08, 1.0);
        };
        plate(bar);
        self.hits.push((bar, Btn::Bar));
        let mut tip: Option<(R, &str)> = None;
        let mut x = bar.x + BAR_PAD;
        for (i, group) in groups.iter().enumerate() {
            if i > 0 {
                d.rect(r(x + (SPLIT - GAP - 1.0) / 2.0, bar.center().y - 10.0, 1.0, 20.0), edge, 0.14);
                x += SPLIT;
            }
            for &(btn, icon, name) in group {
                let b = r(x, bar.y + BAR_PAD, BUTTON, BUTTON);
                let on = btn == Btn::Tool(self.ed.tool);
                let usable = self.enabled(btn);
                let hot = self.hover == Some(btn) && usable;
                let main = btn == Btn::Confirm;
                if main {
                    d.round(b, 8.0, if hot { 0xC84D36 } else { ACCENT }, 1.0);
                } else if on {
                    d.round(b, 8.0, ACCENT, 0.16);
                } else if hot {
                    d.round(b, 8.0, fg, 0.07);
                }
                let (ink, alpha) = match () {
                    _ if main => (WHITE, 1.0),
                    _ if on => (ACCENT, 1.0),
                    _ if usable => (fg, 0.8),
                    _ => (fg, 0.28),
                };
                d.icon(icon, b.inset(8.0), ink, alpha, 1.6);
                if self.hover == Some(btn) {
                    tip = Some((b, if btn == Btn::Long && !usable { NO_LONG.get() } else { name.get() }));
                }
                self.hits.push((b, btn));
                x += BUTTON + GAP;
            }
        }

        let mut anchor = bar;
        if let Some((w, h)) = self.style_size(cx) {
            // Next to the toolbar, on whichever side has room.
            let y = if bar.bottom() + 6.0 + h <= screen.bottom() - 6.0 { bar.bottom() + 6.0 } else { bar.y - 6.0 - h };
            let ocr = self.ed.tool == Tool::Ocr;
            let b = match self.panel_at {
                Some(at) if ocr => r(at.x, at.y, w, h).shifted_into(screen.inset(6.0)),
                _ if ocr => layout::panel(area, bar, screen, w, h),
                _ => r(bar.center().x - w / 2.0, y, w, h).shifted_into(screen.inset(6.0)),
            };
            plate(b);
            self.hits.push((b, if ocr { Btn::Panel } else { Btn::Bar }));
            self.paint_style(cx, d, b, fg);
            if let Some(s) = self.sheet.as_mut().filter(|_| self.ed.tool == Tool::Ocr) {
                s.paint(d, r(b.x + 12.0, b.y + 8.0, b.w - 24.0, s.size().1), fg, k);
            }
            // Messages keep clear of a panel that touches the toolbar.
            if ocr && (b.y - bar.bottom() - 6.0).abs() > 1.0 && (bar.y - 6.0 - b.bottom()).abs() > 1.0 {
                anchor = bar;
            } else if b.y > bar.y {
                anchor = R::from_edges(bar.x, bar.y, bar.right(), b.bottom());
            } else {
                anchor = R::from_edges(bar.x, b.y, bar.right(), bar.bottom());
            }
        }
        let pill = |text: &str, over: P, color: u32| {
            let w = cx.gfx.text_width(text, ty(12.0)) + 20.0;
            let below = anchor.bottom() + 6.0;
            let y = if below + 26.0 <= screen.bottom() - 4.0 { below } else { anchor.y - 32.0 };
            let b = r(over.x - w / 2.0, y, w, 26.0).shifted_into(screen.inset(4.0));
            d.round(b, 7.0, 0x1E1E1D, 0.94);
            d.text(text, b, ty(12.0).center(), color, 1.0);
        };
        if let Some((b, name)) = tip.filter(|_| self.down.is_none()) {
            pill(name, b.center(), WHITE);
        } else if let Some((msg, err)) = &self.status {
            pill(msg, bar.center(), if *err { 0xFF8A7A } else { WHITE });
        }
    }

    fn style_size(&self, cx: &Ctx) -> Option<(f32, f32)> {
        let shape = |a: &Annotation| !matches!(a.kind, Kind::Mosaic { .. });
        match self.ed.tool {
            _ if self.text_mode() => Some((316.0 + 4.0 * font_step(), 44.0)),
            _ if self.spot_mode() => Some((300.0 + dim_label(), 44.0)),
            Tool::Rect | Tool::Ellipse | Tool::Line | Tool::Arrow | Tool::Step | Tool::Pen => Some((324.0, 44.0)),
            Tool::Select if self.ed.selection().is_some_and(shape) => Some((324.0, 44.0)),
            Tool::Mosaic => Some((192.0 + mode_width(), 56.0)),
            Tool::Ocr if !self.words.is_empty() => Some(match &self.sheet {
                Some(s) => (s.size().0 + 24.0, s.size().1 + 54.0),
                None => (236.0, 44.0),
            }),
            Tool::Qr => {
                let c = self.codes.get(self.code?)?;
                let h = cx.gfx.measure(&c.text, ty(13.0).wrap(), 388.0).1.min(72.0);
                Some((420.0, h + 72.0))
            }
            _ => None,
        }
    }

    fn paint_style(&mut self, cx: &Ctx, d: &Painter, b: R, fg: u32) {
        let mut hits = Vec::new();
        let chip = |hits: &mut Vec<(R, Btn)>, c: R, btn: Btn, label: &str, on: bool| {
            let hot = self.hover == Some(btn) && self.enabled(btn);
            let a = if self.enabled(btn) { 0.88 } else { 0.35 };
            if on {
                d.round(c, 6.0, ACCENT, 0.18);
            } else {
                d.round(c, 6.0, fg, if hot { 0.12 } else { 0.05 });
            }
            let t = if on { ty(12.5).bold() } else { ty(12.5) };
            d.text(label, c, t.center(), if on { ACCENT } else { fg }, if on { 1.0 } else { a });
            hits.push((c, btn));
        };
        let colors = |hits: &mut Vec<(R, Btn)>, mut x: f32, current: Color| {
            let y = b.center().y;
            for c in Color::PRESETS {
                let q = p(x + 12.0, y);
                d.disc(q, 10.5, c.0, 1.0);
                d.ring(q, 10.5, fg, 0.25, 1.0);
                if c == current {
                    let ink = if c.is_dark() { WHITE } else { 0x262625 };
                    d.icon(icons::CHECK, r(q.x - 6.5, q.y - 6.5, 13.0, 13.0), ink, 1.0, 2.0);
                }
                hits.push((r(x - 2.0, y - 15.0, 28.0, 30.0), Btn::Color(c)));
                x += 28.0;
            }
            let custom = !Color::PRESETS.contains(&current);
            if custom {
                d.disc(p(x + 12.0, y), 13.0, current.0, 1.0);
            }
            let ink = if custom && current.is_dark() { WHITE } else if custom { 0x262625 } else { fg };
            d.icon(icons::PALETTE, r(x + 3.0, y - 9.0, 18.0, 18.0), ink, 0.85, 1.6);
            hits.push((r(x - 2.0, y - 15.0, 28.0, 30.0), Btn::Palette));
        };
        let (y, x0) = (b.y + 8.0, b.x + 12.0);
        if self.text_mode() {
            let sel = self.ed.selection();
            let (font, color) = match (&self.text, sel.map(|a| (&a.kind, a.color))) {
                (Some(t), _) => (t.font, t.color),
                (_, Some((Kind::Text { font, .. }, c))) => (*font, c),
                _ => (cx.style.font, cx.style.text_color),
            };
            for (i, f) in Font::ALL.into_iter().enumerate() {
                let name = [tr("黑体", "Sans"), tr("宋体", "Serif"), tr("圆体", "Round"), tr("等宽", "Mono")][i];
                let step = font_step();
                chip(&mut hits, r(x0 + i as f32 * step, y, step - 3.0, 28.0), Btn::Font(f), name, f == font);
            }
            let x = x0 + 8.0 + 4.0 * font_step();
            chip(&mut hits, r(x, y, 24.0, 28.0), Btn::Smaller, "−", false);
            let size = format!("{}", self.text_size(cx).round());
            d.text(&size, r(x + 24.0, y, 32.0, 28.0), ty(13.0).center(), fg, 0.9);
            chip(&mut hits, r(x + 56.0, y, 24.0, 28.0), Btn::Larger, "+", false);
            colors(&mut hits, x + 90.0, color);
        } else if self.spot_mode() {
            let current = match self.ed.selection().map(|a| &a.kind) {
                Some(Kind::Spot { shape, .. }) => *shape,
                _ => cx.style.shape,
            };
            let shapes = [(Shape::Rect, icons::SHARP), (Shape::Rounded, icons::ROUNDED), (Shape::Ellipse, icons::ELLIPSE)];
            for (i, (s, icon)) in shapes.into_iter().enumerate() {
                let c = r(x0 + i as f32 * 36.0, y, 32.0, 28.0);
                if s == current {
                    d.round(c, 6.0, ACCENT, 0.16);
                } else if self.hover == Some(Btn::Shape(s)) {
                    d.round(c, 6.0, fg, 0.07);
                }
                let (ink, a) = if s == current { (ACCENT, 1.0) } else { (fg, 0.8) };
                d.icon(icon, r(c.x + 7.0, c.y + 5.0, 18.0, 18.0), ink, a, 1.6);
                hits.push((c, Btn::Shape(s)));
            }
            d.rect(r(x0 + 113.0, y + 4.0, 1.0, 20.0), fg, 0.14);
            d.text(tr("遮罩", "Dimming"), r(x0 + 124.0, y, dim_label(), 28.0), ty(12.5), fg, 0.8);
            let dim = self.ed.dim();
            let track = r(x0 + 124.0 + dim_label() + KNOB, b.center().y - 2.0, 98.0, 4.0);
            let at = track.x + track.w * (dim - DIM.0) / (DIM.1 - DIM.0);
            d.round(track, 2.0, fg, 0.16);
            d.round(r(track.x, track.y, at - track.x, 4.0), 2.0, ACCENT, 1.0);
            let hot = self.down == Some(Btn::Dim) || self.hover == Some(Btn::Dim);
            let knob = p(at, b.center().y);
            d.disc(knob, if hot { KNOB } else { KNOB - 1.0 }, WHITE, 1.0);
            d.ring(knob, if hot { KNOB } else { KNOB - 1.0 }, ACCENT, 1.0, 2.0);
            hits.push((r(track.x - KNOB, y, track.w + 2.0 * KNOB, 28.0), Btn::Dim));
            d.text(&format!("{}%", (dim * 100.0).round()), r(x0 + 242.0 + dim_label(), y, 40.0, 28.0), ty(12.5), fg, 0.88);
        } else {
            match self.ed.tool {
                Tool::Mosaic => {
                    let y = b.y + 14.0;
                    let mode = cx.style.mosaic;
                    let half = mode_width() / 2.0;
                    chip(&mut hits, r(x0, y, half - 4.0, 28.0), Btn::Mode(MosaicMode::Blackout), tr("涂黑", "Blackout"), mode == MosaicMode::Blackout);
                    chip(&mut hits, r(x0 + half, y, half, 28.0), Btn::Mode(MosaicMode::Pixelate), tr("像素化", "Pixelate"), mode == MosaicMode::Pixelate);
                    for (i, w) in [12.0f32, 24.0, 40.0].into_iter().enumerate() {
                        let c = r(x0 + 14.0 + mode_width() + i as f32 * 52.0, b.y + 5.0, 46.0, 46.0);
                        if cx.style.brush == w {
                            d.round(c, 7.0, ACCENT, 0.2);
                        } else if self.hover == Some(Btn::Brush(w as u32)) {
                            d.round(c, 7.0, fg, 0.08);
                        }
                        // Swatches show the brush at its real size and shape.
                        let ink = if cx.dark { 0x000000 } else { 0x1A1A1A };
                        let q = c.center();
                        if mode == MosaicMode::Blackout {
                            let s = r(q.x - w / 2.0, q.y - w / 2.0, w, w);
                            d.rect(s, ink, 1.0);
                            d.frame(s, fg, 0.25, 1.0);
                        } else {
                            d.disc(q, w / 2.0, ink, 0.75);
                            d.ring(q, w / 2.0, fg, 0.25, 1.0);
                        }
                        hits.push((c, Btn::Brush(w as u32)));
                    }
                }
                Tool::Ocr => {
                    let y = b.bottom() - 36.0;
                    if self.sheet.is_some() {
                        let x = b.right() - 12.0;
                        chip(&mut hits, r(x - 212.0, y, 104.0, 28.0), Btn::CopyMarkdown, tr("复制 Markdown", "Copy Markdown"), false);
                        chip(&mut hits, r(x - 104.0, y, 104.0, 28.0), Btn::CopyTable, tr("复制到 Excel", "Copy for Excel"), true);
                    }
                    chip(&mut hits, r(x0, y, 104.0, 28.0), Btn::CopySelected, tr("复制所选", "Copy Selected"), false);
                    chip(&mut hits, r(x0 + 108.0, y, 104.0, 28.0), Btn::CopyAll, tr("复制全部", "Copy All Text"), false);
                }
                Tool::Qr => {
                    if let Some(c) = self.code.and_then(|n| self.codes.get(n)) {
                        let host = qr::link_host(&c.text);
                        let title = host.as_ref().map_or(tr("二维码内容", "QR Code Content").to_string(), |h| trf!("链接 · {h}", "Link · {h}"));
                        d.text(&title, r(b.x + 16.0, b.y + 8.0, 388.0, 20.0), ty(12.0).bold(), ACCENT, 1.0);
                        let body = r(b.x + 16.0, b.y + 30.0, 388.0, b.h - 72.0);
                        d.clip(body, || d.text(&c.text, body, ty(13.0).wrap(), fg, 0.9));
                        let y = b.bottom() - 36.0;
                        chip(&mut hits, r(b.x + 16.0, y, 88.0, 28.0), Btn::QrCopy, tr("复制", "Copy"), false);
                        if host.is_some() {
                            chip(&mut hits, r(b.x + 110.0, y, 100.0, 28.0), Btn::QrOpen, tr("打开链接", "Open Link"), false);
                        }
                    }
                }
                _ => {
                    let sel = self.ed.selection();
                    let width = sel.map_or(cx.style.stroke, |a| a.width / self.ed.scale).round();
                    let color = sel.map_or(cx.style.stroke_color, |a| a.color);
                    for (i, w) in [2.0f32, 4.0, 8.0].into_iter().enumerate() {
                        let c = r(x0 + i as f32 * 30.0, y, 28.0, 28.0);
                        if w == width {
                            d.round(c, 6.0, ACCENT, 0.18);
                        } else if self.hover == Some(Btn::Stroke(w as u32)) {
                            d.round(c, 6.0, fg, 0.08);
                        }
                        let q = c.center();
                        let rad = [3.5, 5.0, 7.0][i];
                        d.disc(q, rad, color.0, 1.0);
                        d.ring(q, rad, fg, 0.2, 1.0);
                        hits.push((c, Btn::Stroke(w as u32)));
                    }
                    d.rect(r(x0 + 94.0, y, 1.0, 28.0), fg, 0.12);
                    colors(&mut hits, x0 + 102.0, color);
                }
            }
        }
        self.hits.extend(hits);
    }
}
