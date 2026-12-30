//! On top of the frozen screen: the bar to switch between kinds of captures,
//! and the panel with the options of a recording.

use super::camera::{self, Camera};
use super::gfx::*;
use super::{icons, set_cursor, Cmd, Ctx, Modal};
use crate::core::editor::{edge_at, edge_point, resize_crop, EDGES};
use crate::core::features::Feature;
use crate::core::geom::*;
use crate::core::lang::{tr, Text};
use crate::core::layout;
use crate::core::record::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

// MARK: kinds of captures

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Shot,
    Long,
    Record,
    Text,
}

const MODES: [(Mode, Text); 4] = [
    (Mode::Shot, Text("截图", "Screenshot")),
    (Mode::Long, Text("长截图", "Long Screenshot")),
    (Mode::Record, Text("录屏", "Record")),
    (Mode::Text, Text("提取文字", "Copy Text")),
];
/// The kinds of captures that are not hidden in the settings.
fn modes(cx: &Ctx) -> impl Iterator<Item = (Mode, Text)> {
    let hidden = cx.settings.hidden;
    MODES.into_iter().filter(move |m| match m.0 {
        Mode::Shot => true,
        Mode::Long => hidden.shows(Feature::Long),
        Mode::Record => hidden.shows(Feature::Record),
        Mode::Text => hidden.shows(Feature::Ocr),
    })
}

const BAR_H: f32 = 44.0;
const GRIP: f32 = 30.0;

/// The dark bar at the top of the screen. All positions are in pixels.
pub struct ModeBar {
    pub mode: Mode,
    /// Where it was dragged to.
    moved: Option<P>,
    /// Nothing while it is hidden.
    pub area: Option<R>,
    hits: Vec<(R, Mode)>,
    pub over: bool,
    hover: Option<Mode>,
    down: Option<Mode>,
    /// Distance from the corner to the mouse while it is dragged.
    grip: Option<P>,
}

impl ModeBar {
    pub fn new() -> ModeBar {
        ModeBar { mode: Mode::Shot, moved: None, area: None, hits: Vec::new(), over: false, hover: None, down: None, grip: None }
    }

    /// There is something to choose from.
    pub fn is_useful(cx: &Ctx) -> bool {
        modes(cx).count() > 1
    }

    /// Hides the bar until it is painted again.
    pub fn hide(&mut self) {
        self.area = None;
        self.over = false;
    }

    pub fn busy(&self) -> bool {
        self.grip.is_some() || self.down.is_some()
    }

    /// The size depends on the language.
    pub fn place(&self, cx: &Ctx, screen: R, k: f32) -> R {
        let w: f32 = modes(cx).map(|m| item_width(cx, m.1)).sum();
        let (w, h) = ((GRIP + w + 8.0) * k, BAR_H * k);
        let at = self.moved.unwrap_or(p(screen.center().x - w / 2.0, 12.0 * k));
        r(at.x.round(), at.y.round(), w, h).shifted_into(screen.inset(4.0))
    }

    pub fn paint(&mut self, cx: &Ctx, d: &Painter, screen: R, k: f32) {
        let b = self.place(cx, screen, k);
        self.area = Some(b);
        self.hits.clear();
        d.shadow(b, 10.0 * k, 0.3);
        d.round(b, 10.0 * k, 0x262625, 0.97);
        d.round_frame(b, 10.0 * k, WHITE, 0.12, k);
        for row in -1..=1 {
            for col in 0..2 {
                d.disc(p(b.x + (13.0 + col as f32 * 5.0) * k, b.center().y + row as f32 * 5.0 * k), 1.2 * k, WHITE, 0.45);
            }
        }
        let mut x = b.x + GRIP * k;
        for (mode, name) in modes(cx) {
            let w = item_width(cx, name) * k;
            let c = r(x, b.y + 7.0 * k, w - 4.0 * k, (BAR_H - 14.0) * k);
            let on = mode == self.mode;
            if on {
                d.round(c, 6.0 * k, WHITE, 1.0);
            } else if self.hover == Some(mode) {
                d.round(c, 6.0 * k, WHITE, 0.13);
            }
            d.text(name.get(), c, ty(14.0 * k).center(), if on { 0x262625 } else { WHITE }, 0.95);
            self.hits.push((c, mode));
            x += w;
        }
    }

    fn at(&self, q: P) -> Option<Mode> {
        self.hits.iter().find(|h| h.0.contains(q)).map(|h| h.1)
    }

    /// The mouse has moved. True if that concerns only the bar.
    pub fn moved(&mut self, q: P) -> bool {
        if let Some(g) = self.grip {
            self.moved = Some(p(q.x - g.x, q.y - g.y));
        }
        self.over = self.busy() || self.area.is_some_and(|b| b.contains(q));
        self.hover = if self.over { self.at(q) } else { None };
        self.over
    }

    pub fn pressed(&mut self, q: P) -> bool {
        let Some(b) = self.area.filter(|b| b.contains(q)) else { return false };
        self.down = self.at(q);
        if self.down.is_none() {
            self.grip = Some(p(q.x - b.x, q.y - b.y));
        }
        true
    }

    pub fn released(&mut self, q: P) -> Option<Mode> {
        self.grip = None;
        let down = self.down.take();
        down.filter(|m| self.at(q) == Some(*m))
    }
}

fn item_width(cx: &Ctx, name: Text) -> f32 {
    cx.gfx.text_width(name.get(), ty(14.0)).ceil() + 32.0
}

// MARK: recording options

#[derive(Clone, Copy, PartialEq, Debug)]
enum Btn {
    Start,
    Format(Format),
    Speaker,
    Mic,
    Camera,
    Mouse,
    Menu(Choice),
    /// The background, to drag the panel.
    Panel,
}

/// Menus of the panel.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice {
    Mic,
    Camera,
    Mouse,
}

const PANEL: (f32, f32) = (336.0, 172.0);

enum Grab {
    Edge((i8, i8), R),
    Move(P, R),
    /// Distance from the corner of the panel to the mouse.
    Panel(P),
}

/// An area has been chosen for recording. Positions are pixels of its screen.
pub struct Setup {
    pub screen: usize,
    pub area: R,
    bounds: R,
    k: f32,
    grab: Option<Grab>,
    /// Where the panel was dragged to, else it follows the area.
    panel: Option<P>,
    hits: Vec<(R, Btn)>,
    hover: Option<Btn>,
    down: Option<Btn>,
    mouse: P,
    pub camera: Option<Camera>,
    error: Option<String>,
}

impl Setup {
    pub fn new(cx: &mut Ctx, screen: usize, area: R, bounds: R, k: f32) -> Setup {
        // Turned on by a click only, every time.
        cx.record.camera = false;
        let area = layout::at_least(area.pixel_aligned(), MIN_SIDE, bounds);
        Setup {
            screen, area, bounds, k, grab: None, panel: None, hits: Vec::new(), hover: None, down: None, mouse: p(-1.0, -1.0), camera: None,
            error: None,
        }
    }

    fn button(&self) -> Option<Btn> {
        self.hits.iter().rev().find(|h| h.0.contains(self.mouse)).map(|h| h.1)
    }

    fn enabled(&self, cx: &Ctx, b: Btn) -> bool {
        let sound = matches!(b, Btn::Speaker | Btn::Mic | Btn::Menu(Choice::Mic));
        !(sound && cx.record.format == Format::Gif)
    }

    pub fn idle(&self) -> bool {
        self.grab.is_none() && self.down.is_none()
    }

    /// The mouse is somewhere else.
    pub fn left(&mut self) {
        self.hover = None;
    }

    pub fn moved(&mut self, cx: &Ctx, q: P) {
        self.mouse = q;
        let whole = p(q.x.round(), q.y.round());
        match &self.grab {
            Some(Grab::Edge(e, from)) => self.area = resize_crop(*from, *e, whole, self.bounds, MIN_SIDE),
            Some(Grab::Move(start, from)) => {
                self.area = from.offset(whole.x - start.x, whole.y - start.y).shifted_into(self.bounds);
            }
            Some(Grab::Panel(g)) => self.panel = Some(p(q.x - g.x, q.y - g.y)),
            None => self.hover = self.button().filter(|b| self.enabled(cx, *b)),
        }
        if let Some(c) = &self.camera {
            c.resize(camera::place(self.area, self.k).w as u32);
        }
    }

    pub fn pressed(&mut self, cx: &Ctx, q: P) {
        self.moved(cx, q);
        self.down = self.button();
        if self.down == Some(Btn::Panel) {
            self.down = None;
            // The background is the first of them.
            self.grab = self.hits.first().map(|h| Grab::Panel(p(q.x - h.0.x, q.y - h.0.y)));
        } else if self.down.is_none() {
            let whole = p(q.x.round(), q.y.round());
            self.grab = match edge_at(self.area, q, 8.0 * self.k) {
                Some(e) => Some(Grab::Edge(e, self.area)),
                None => self.area.contains(q).then_some(Grab::Move(whole, self.area)),
            };
        }
    }

    pub fn released(&mut self, cx: &mut Ctx, hwnd: HWND, q: P) {
        self.grab = None;
        self.moved(cx, q);
        let Some(b) = self.down.take().filter(|b| self.button() == Some(*b) && self.enabled(cx, *b)) else { return };
        self.error = None;
        let o = &mut cx.record;
        match b {
            Btn::Start => cx.cmds.push(Cmd::Record),
            Btn::Format(f) => o.format = f,
            Btn::Speaker => o.speaker = !o.speaker,
            Btn::Mic => o.mic = !o.mic,
            Btn::Mouse => o.toggle_mouse(),
            Btn::Camera => {
                let on = !o.camera;
                self.set_camera(cx, hwnd, on);
            }
            Btn::Menu(c) => {
                let at = self.hits.iter().find(|h| h.1 == b).map_or(q, |h| p(h.0.x, h.0.bottom() + 4.0 * self.k));
                cx.modal.push(Modal::RecordMenu { owner: hwnd, choice: c, at });
            }
            Btn::Panel => {}
        }
    }

    pub fn set_camera(&mut self, cx: &mut Ctx, hwnd: HWND, on: bool) {
        cx.record.camera = on;
        // Closes the old one first, or it may still be in use.
        self.camera = None;
        if on {
            let size = camera::place(self.area, self.k).w as u32;
            self.camera = Some(Camera::open(cx.record.camera_id.clone(), hwnd, size));
        }
    }

    pub fn camera_failed(&mut self, cx: &mut Ctx, e: &str) {
        cx.record.camera = false;
        self.camera = None;
        self.error = Some(crate::trf!("摄像头打不开：{e}", "The camera couldn't be opened: {e}"));
    }

    pub fn show_cursor(&self) {
        let by_edge = |(x, y): (i8, i8)| match (x * y, x) {
            (1, _) => IDC_SIZENWSE,
            (-1, _) => IDC_SIZENESW,
            (_, 0) => IDC_SIZENS,
            _ => IDC_SIZEWE,
        };
        set_cursor(Some(match (&self.grab, self.button()) {
            (Some(Grab::Edge(e, _)), _) => by_edge(*e),
            (Some(Grab::Move(..) | Grab::Panel(_)), _) => IDC_SIZEALL,
            (None, Some(Btn::Panel)) => IDC_ARROW,
            (None, Some(_)) => IDC_HAND,
            (None, None) => match edge_at(self.area, self.mouse, 8.0 * self.k) {
                Some(e) => by_edge(e),
                None if self.area.contains(self.mouse) => IDC_SIZEALL,
                None => IDC_ARROW,
            },
        }));
    }

    pub fn paint(&mut self, cx: &Ctx, d: &Painter, frame: &Tiles, screen: R) {
        let k = self.k;
        let b = self.area;
        d.rect(screen, 0, 0.45);
        d.clip(b, || d.tiles(frame, screen, screen));
        if let Some(c) = &self.camera {
            let at = camera::place(b, k);
            match c.picture() {
                Some(img) => d.image(&img, r(at.x, at.y, img.w as f32, img.h as f32), None, false),
                None => {
                    d.disc(at.center(), at.w / 2.0, 0x262625, 0.9);
                    d.icon(icons::CAMERA, r(at.center().x - 12.0 * k, at.center().y - 12.0 * k, 24.0 * k, 24.0 * k), WHITE, 0.7, 1.6);
                }
            }
        }
        d.frame(b, super::record::RED, 1.0, (2.0 * k).round());
        for e in EDGES {
            let c = edge_point(b, e);
            d.disc(c, 5.0 * k, WHITE, 1.0);
            d.ring(c, 5.0 * k, super::record::RED, 1.0, 1.5 * k);
        }
        let label = format!("{} × {}", b.w, b.h);
        let t = ty(12.0 * k);
        let (tw, th) = cx.gfx.measure(&label, t, 1e4);
        let bg = layout::badge(b, screen, tw + 12.0 * k, th + 4.0 * k);
        d.round(bg, 4.0 * k, 0, 0.62);
        d.text(&label, bg, t.center(), WHITE, 1.0);
        self.hits.clear();
        // Out of the way while the area changes.
        if matches!(self.grab, None | Some(Grab::Panel(_))) {
            self.paint_panel(cx, d, screen);
        }
    }

    fn paint_panel(&mut self, cx: &Ctx, d: &Painter, screen: R) {
        let k = self.k;
        let (w, h) = (PANEL.0 * k, PANEL.1 * k);
        let c = self.area.center();
        let middle = r((c.x - w / 2.0).round(), (c.y - h / 2.0).round(), w, h);
        let fits = self.area.inset(12.0 * k).contains_rect(middle);
        let b = if fits { middle } else { layout::toolbar(self.area, screen, w, h) };
        let at = self.panel.unwrap_or(p(b.x, b.y));
        let b = r(at.x.round(), at.y.round(), w, h).shifted_into(screen.inset(4.0));
        let (bg, fg) = if cx.dark { (0x2B2B2A, 0xFFFFFF) } else { (0xFFFFFF, 0x262625) };
        d.shadow(b, 14.0 * k, 0.25);
        d.round(b, 14.0 * k, bg, 1.0);
        d.round_frame(b, 14.0 * k, fg, 0.1, k);
        let mut hits = vec![(b, Btn::Panel)];
        let hot = |btn: Btn| self.hover == Some(btn);
        let o = &cx.record;
        let at = |x: f32, y: f32, w: f32, h: f32| r(b.x + x * k, b.y + y * k, w * k, h * k);

        let start = at(16.0, 16.0, PANEL.0 - 32.0, 40.0);
        d.round(start, 8.0 * k, if hot(Btn::Start) { 0xC84D36 } else { ACCENT }, 1.0);
        d.text(tr("开始录制", "Start Recording"), start, ty(14.0 * k).bold().center(), WHITE, 1.0);
        hits.push((start, Btn::Start));

        d.text(tr("格式", "Format"), at(20.0, 66.0, 70.0, 28.0), ty(13.0 * k), fg, 0.62);
        for (i, (f, name)) in [(Format::Mp4, "MP4"), (Format::Gif, "GIF")].into_iter().enumerate() {
            let c = at(100.0 + i as f32 * 96.0, 66.0, 84.0, 28.0);
            let q = p(c.x + 12.0 * k, c.center().y);
            if o.format == f {
                d.disc(q, 8.0 * k, ACCENT, 1.0);
                d.disc(q, 3.0 * k, WHITE, 1.0);
            } else {
                d.ring(q, 7.5 * k, fg, if hot(Btn::Format(f)) { 0.8 } else { 0.4 }, 1.3 * k);
            }
            d.text(name, r(q.x + 14.0 * k, c.y, 60.0 * k, c.h), ty(13.0 * k), fg, 0.9);
            hits.push((c, Btn::Format(f)));
        }

        let cell = (PANEL.0 - 24.0) / 4.0;
        let sound = o.format == Format::Mp4;
        let switches = [
            (Btn::Speaker, None, icons::SPEAKER, tr("电脑声音", "Sound"), o.speaker, sound),
            (Btn::Mic, Some(Choice::Mic), icons::MIC, tr("麦克风", "Microphone"), o.mic, sound),
            (Btn::Camera, Some(Choice::Camera), icons::CAMERA, tr("摄像头", "Camera"), o.camera, true),
            (Btn::Mouse, Some(Choice::Mouse), icons::CLICK, tr("鼠标", "Mouse"), o.shows_mouse(), true),
        ];
        for (i, (btn, menu, icon, name, on, usable)) in switches.into_iter().enumerate() {
            let c = at(12.0 + i as f32 * cell, 102.0, cell, 58.0);
            if hot(btn) || menu.is_some_and(|m| hot(Btn::Menu(m))) {
                d.round(c, 8.0 * k, fg, 0.06);
            }
            let on = on && usable;
            let (ink, a) = if !usable { (fg, 0.25) } else if on { (ACCENT, 1.0) } else { (fg, 0.6) };
            let mid = c.center().x - if menu.is_some() { 6.0 * k } else { 0.0 };
            let g = r(mid - 11.0 * k, c.y + 7.0 * k, 22.0 * k, 22.0 * k);
            d.icon(icon, g, ink, a, 1.6);
            if !on {
                // A gap next to the stroke keeps it apart from the icon.
                d.line(p(g.x + 2.5 * k, g.y + 1.0 * k), p(g.right() - 0.5 * k, g.bottom() - 2.0 * k), bg, 1.0, 1.6 * k);
                d.line(p(g.x + 1.0 * k, g.y + 2.0 * k), p(g.right() - 2.0 * k, g.bottom() - 1.0 * k), super::record::RED, if usable { 0.9 } else { 0.35 }, 1.6 * k);
            }
            d.text(name, r(c.x, c.y + 34.0 * k, c.w, 18.0 * k), ty(11.5 * k).center(), fg, if usable { 0.75 } else { 0.35 });
            hits.push((c, btn));
            if let Some(m) = menu {
                let v = r(mid + 12.0 * k, c.y + 4.0 * k, 20.0 * k, 28.0 * k);
                if hot(Btn::Menu(m)) {
                    d.round(v, 5.0 * k, fg, 0.1);
                }
                d.icon(icons::CHEVRON, r(v.center().x - 6.0 * k, v.center().y - 6.0 * k, 12.0 * k, 12.0 * k), fg, if usable { 0.7 } else { 0.25 }, 2.4);
                hits.push((v, Btn::Menu(m)));
            }
        }
        let gif = tr("GIF 没有声音", "GIFs have no sound");
        let note = self.error.as_deref().map(|e| (e, 0xFF8A7A)).or((!sound).then_some((gif, WHITE)));
        if let Some((text, ink)) = note {
            let t = ty(12.0 * k);
            let w = cx.gfx.text_width(text, t) + 20.0 * k;
            let below = b.bottom() + 8.0 * k;
            let y = if below + 26.0 * k < screen.bottom() - 4.0 { below } else { b.y - 34.0 * k };
            let pill = r(b.center().x - w / 2.0, y, w, 26.0 * k).shifted_into(screen.inset(4.0));
            d.round(pill, 7.0 * k, 0x1E1E1D, 0.94);
            d.text(text, pill, t.center(), ink, 1.0);
        }
        self.hits = hits;
    }
}
