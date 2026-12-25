//! The windows of a running recording: a frame around the area, the control bar
//! and the camera. The bar stays afterwards to say where the file is.

use super::camera::{self, Bubble, Camera};
use super::gfx::*;
use super::panel::{Hit, View};
use super::sys::{self, Monitor};
use super::tape::{explain, Job, Tape};
use super::{create_window, icons, long, post, set_cursor, Cmd, Ctx, Event};
use crate::core::geom::*;
use crate::core::history::Stamp;
use crate::core::lang::{tr, Text};
use crate::core::layout;
use crate::core::record::*;
use crate::trf;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::*;

const TICK: usize = 1;
/// Window size including room for the shadow and the hint.
const SIZE: (f32, f32) = (420.0, 104.0);
const BAR_H: f32 = 48.0;
const PAD: f32 = 12.0;
const BUTTON: f32 = 32.0;
/// Red as the light of a camera, also in dark mode.
pub(super) const RED: u32 = 0xE5372A;

pub enum State {
    Recording,
    Saving,
    Saved(PathBuf),
    Failed(String),
}

pub struct Recorder {
    k: f32,
    frame: Option<HWND>,
    view: View,
    pub bubble: Option<Bubble>,
    tape: Tape,
    pub state: State,
    /// The bar could not be kept out of the picture and is hidden.
    pub keys_only: bool,
    /// Discarding takes a second click soon after the first.
    sure: Option<Instant>,
    since: Instant,
    shown: String,
    /// The hint is above the buttons instead of below.
    above: bool,
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close_frame();
    }
}

impl Recorder {
    pub fn start(area: RECT, mon: &Monitor, stamp: Stamp, camera: Option<Camera>, folder: PathBuf, cx: &Ctx) -> Option<Recorder> {
        let k = mon.scale;
        let at = sys::rect_of(area);
        let (w, h) = (SIZE.0 * k, BAR_H * k);
        let bar = layout::toolbar(at, sys::rect_of(mon.work), w, h);
        let above = bar.y < at.y;
        let top = bar.y - (if above { SIZE.1 - BAR_H - PAD } else { PAD }) * k;
        let rc = RECT { left: bar.x as i32, top: top as i32, right: (bar.x + w) as i32, bottom: (top + SIZE.1 * k) as i32 };
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
        let hwnd = create_window(ex, WS_POPUP, rc, None).ok()?;
        let view = View::new(hwnd);
        // The bar itself is narrower than its window, which may overlap.
        let inside = at.intersect(sys::rect_of(rc)).is_some();
        let keys_only = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_err() && inside;
        let bubble = camera.and_then(|c| Bubble::open(c, camera::place(at, k)));
        let job = Job { area, scale: k, options: cx.record.clone(), stamp, folder };
        let tape = Tape::start(job, |result| post(Event::Recorded(result)));
        let mut rec = Recorder {
            k, frame: long::ring(area, k), view, bubble, tape, state: State::Recording, keys_only, sure: None, since: Instant::now(),
            shown: String::new(), above,
        };
        rec.redraw(cx);
        unsafe {
            if !keys_only {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            SetTimer(Some(hwnd), TICK, 100, None);
        }
        Some(rec)
    }

    pub fn is(&self, hwnd: HWND) -> bool {
        hwnd == self.view.hwnd || self.frame == Some(hwnd) || self.bubble.as_ref().is_some_and(|b| b.hwnd == hwnd)
    }

    /// Recording or writing the file, as opposed to telling about it.
    pub fn busy(&self) -> bool {
        matches!(self.state, State::Recording | State::Saving)
    }

    pub fn paused(&self) -> bool {
        self.tape.paused()
    }

    pub fn toggle_pause(&mut self, cx: &Ctx) {
        if matches!(self.state, State::Recording) {
            self.tape.pause(!self.tape.paused());
            self.redraw(cx);
        }
    }

    /// The file is ready when `Event::Recorded` arrives.
    pub fn finish(&mut self, cx: &Ctx) {
        if matches!(self.state, State::Recording) {
            self.tape.stop(true);
            self.state = State::Saving;
            self.bubble = None;
            self.close_frame();
            self.redraw(cx);
        }
    }

    /// Before the program ends: waits for the file.
    pub fn finish_now(mut self, cx: &Ctx) {
        self.finish(cx);
        self.tape.join();
    }

    pub fn into_state(mut self) -> State {
        std::mem::replace(&mut self.state, State::Saving)
    }

    pub fn discard(self) {
        self.tape.stop(false);
    }

    pub fn finished(&mut self, cx: &Ctx, result: std::result::Result<PathBuf, String>) {
        self.state = match result {
            Ok(path) => State::Saved(path),
            Err(e) => State::Failed(explain(&e)),
        };
        self.bubble = None;
        self.close_frame();
        self.since = Instant::now();
        self.redraw(cx);
        unsafe {
            let _ = ShowWindow(self.view.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    fn close_frame(&mut self) {
        if let Some(f) = self.frame.take() {
            unsafe {
                let _ = DestroyWindow(f);
            }
        }
    }

    fn tick(&mut self, cx: &mut Ctx) {
        if self.sure.is_some_and(|t| t.elapsed() > Duration::from_secs(4)) {
            self.sure = None;
        }
        if !self.busy() {
            if self.view.hover.is_some() {
                self.since = Instant::now();
            }
            if self.since.elapsed() > Duration::from_secs(8) {
                cx.cmds.push(Cmd::RecordClose);
            }
            return;
        }
        if self.label() != self.shown {
            self.redraw(cx);
        }
        self.stay_on_top();
    }

    /// Other windows that are always on top cover ours once they are clicked.
    fn stay_on_top(&self) {
        let camera = self.bubble.as_ref().map(|b| b.hwnd);
        let bar = (!self.keys_only).then_some(self.view.hwnd);
        for hwnd in [camera, bar].into_iter().flatten() {
            unsafe {
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_err() {
                    continue;
                }
                let mut middle = POINT { x: (rc.left + rc.right) / 2, y: (rc.top + rc.bottom) / 2 };
                if hwnd == self.view.hwnd {
                    let y = if self.above { SIZE.1 - PAD - BAR_H / 2.0 } else { PAD + BAR_H / 2.0 };
                    middle.y = rc.top + (y * self.k) as i32;
                }
                let over = WindowFromPoint(middle);
                let mut class = [0u16; 8];
                let n = GetClassNameW(over, &mut class) as usize;
                // Menus close by themselves.
                let menu = String::from_utf16_lossy(&class[..n]) == "#32768";
                if !menu && !self.is(over) {
                    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
        }
    }

    /// Everything that changes by itself, to know when to paint.
    fn label(&self) -> String {
        format!("{}{:?}{}", time_label(self.tape.elapsed()), self.hint(), self.tape.paused())
    }

    fn hint(&self) -> Option<(&'static str, bool)> {
        let text = |t: Text| Some((t.get(), false));
        if self.sure.is_some() {
            return Some((tr("再点一次，放弃这段录屏", "Click again to discard the recording"), true));
        }
        match self.view.hover {
            Some(Hit::RecPause) if self.tape.paused() => return text(Text("继续", "Resume")),
            Some(Hit::RecPause) => return text(Text("暂停", "Pause")),
            Some(Hit::RecDiscard) => return text(Text("放弃录屏", "Discard")),
            Some(Hit::RecDone) => return text(Text("结束并保存到桌面", "Stop and save to the desktop")),
            Some(Hit::RecShow) => return text(Text("在文件夹中显示", "Show in Folder")),
            _ => {}
        }
        if !matches!(self.state, State::Recording) {
            return None;
        }
        if self.tape.mic_broken() {
            return Some((tr("麦克风用不了，请检查 Windows 的麦克风权限", "The microphone doesn't work. Check its permission in Windows"), true));
        }
        if self.tape.speaker_broken() {
            return Some((tr("没有找到扬声器，录不到电脑的声音", "No speaker found, so the computer's sound isn't recorded"), true));
        }
        None
    }

    pub(super) fn handle(&mut self, cx: &mut Ctx, hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if let Some(b) = self.bubble.as_ref().filter(|b| b.hwnd == hwnd) {
            return b.handle(msg);
        }
        if hwnd != self.view.hwnd {
            return long::paint_ring(hwnd, msg, RED);
        }
        match msg {
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_TIMER if w.0 == TICK => self.tick(cx),
            WM_SETCURSOR => set_cursor(Some(if self.view.hover.is_some() { IDC_HAND } else { IDC_ARROW })),
            WM_CLOSE => cx.cmds.push(Cmd::RecordDone),
            WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                let old = (self.view.hover, self.view.down);
                let hit = self.view.mouse(msg, l);
                match hit {
                    Some(Hit::RecPause) => cx.cmds.push(Cmd::RecordPause),
                    Some(Hit::RecDone) => cx.cmds.push(Cmd::RecordDone),
                    Some(Hit::RecDiscard) if self.sure.is_some() => cx.cmds.push(Cmd::RecordDiscard),
                    Some(Hit::RecDiscard) => self.sure = Some(Instant::now()),
                    Some(Hit::RecShow) => cx.cmds.push(Cmd::RecordShow),
                    Some(Hit::RecClose) => cx.cmds.push(Cmd::RecordClose),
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
        self.shown = self.label();
        let (w, h) = ((SIZE.0 * self.k).round() as u32, (SIZE.1 * self.k).round() as u32);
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

    fn draw(&self, cx: &Ctx, d: &Painter, hits: &mut Vec<(R, Hit)>) {
        let (bg, fg) = if cx.dark { (0x2B2B2A, 0xFFFFFF) } else { (0xFFFFFF, 0x262625) };
        let paused = self.tape.paused();
        let text = match &self.state {
            State::Recording => time_label(self.tape.elapsed()),
            State::Saving => tr("正在保存…", "Saving…").into(),
            State::Saved(_) => tr("已存到桌面，可以直接粘贴", "Saved to the desktop, ready to paste").into(),
            State::Failed(e) => e.clone(),
        };
        let buttons: &[(Hit, &str)] = match self.state {
            State::Recording => &[
                (Hit::RecPause, if paused { icons::PLAY } else { icons::PAUSE }),
                (Hit::RecDiscard, icons::CLOSE),
                (Hit::RecDone, icons::STOP),
            ],
            State::Saving => &[],
            State::Saved(_) => &[(Hit::RecShow, icons::FOLDER), (Hit::RecClose, icons::CLOSE)],
            State::Failed(_) => &[(Hit::RecClose, icons::CLOSE)],
        };
        let recording = matches!(self.state, State::Recording);
        let row = buttons.len() as f32 * (BUTTON + 4.0);
        let most = SIZE.0 - 2.0 * PAD - row - 48.0;
        // Digits of different width must not make the bar twitch.
        let sample = if recording { text.replace(|c: char| c.is_ascii_digit(), "0") } else { text.clone() };
        let tw = cx.gfx.text_width(&sample, ty(14.0).bold()).ceil().min(most) + 2.0;
        let mark = if recording { 18.0 } else { 0.0 };
        let w = 16.0 + mark + tw + 10.0 + row + 6.0;
        let y = if self.above { SIZE.1 - PAD - BAR_H } else { PAD };
        let b = r(((SIZE.0 - w) / 2.0).round(), y, w, BAR_H);
        d.shadow(b, 12.0, 0.22);
        d.round(b, 12.0, bg, 1.0);
        d.round_frame(b, 12.0, fg, 0.1, 1.0);
        if recording {
            let c = p(b.x + 21.0, b.center().y);
            if paused {
                d.ring(c, 4.5, fg, 0.5, 1.5);
            } else {
                d.disc(c, 5.0, RED, 1.0);
            }
        }
        let area = r(b.x + 16.0 + mark, b.y, tw, BAR_H);
        d.clip(area, || d.text(&text, area, ty(14.0).bold(), fg, if paused && recording { 0.6 } else { 0.95 }));
        let mut x = area.right() + 10.0;
        for &(hit, icon) in buttons {
            let c = r(x, b.y + (BAR_H - BUTTON) / 2.0, BUTTON, BUTTON);
            let (main, hot) = (hit == Hit::RecDone, self.view.hover == Some(hit));
            let armed = hit == Hit::RecDiscard && self.sure.is_some();
            if main || armed {
                d.round(c, 8.0, if hot && main { 0xC22A1F } else { RED }, 1.0);
            } else if hot {
                d.round(c, 8.0, fg, 0.09);
            }
            let ink = if main || armed { WHITE } else { fg };
            if main {
                d.icon_filled(icon, c.inset(8.0), ink, 1.0);
            } else {
                d.icon(icon, c.inset(7.0), ink, 0.9, 1.7);
            }
            hits.push((c, hit));
            x += BUTTON + 4.0;
        }
        if let Some((hint, warn)) = self.hint() {
            let w = (cx.gfx.text_width(hint, ty(12.0)) + 20.0).min(SIZE.0);
            let y = if self.above { b.y - 32.0 } else { b.bottom() + 6.0 };
            let pill = r((SIZE.0 - w) / 2.0, y, w, 26.0);
            d.round(pill, 7.0, 0x1E1E1D, 0.94);
            d.text(hint, pill, ty(12.0).center(), if warn { 0xFF8A7A } else { WHITE }, 1.0);
        }
    }

    pub fn menu_title(&self) -> String {
        trf!("录屏中 {}", "Recording {}", time_label(self.tape.elapsed()))
    }
}
