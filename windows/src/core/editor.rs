//! Pure editing model: annotations, crop, gestures and undo/redo.
//! All coordinates are source-image pixels.

use super::geom::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Rect,
    Ellipse,
    Line,
    Arrow,
    Step,
    Pen,
    Text,
    Mosaic,
    Spot,
    Crop,
    Ocr,
    Qr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32); // 0xRRGGBB

impl Color {
    pub const CORAL: Color = Color(0xE96548);
    pub const PRESETS: [Color; 6] = [
        Color::CORAL,
        Color(0xE53935),
        Color(0x34A853),
        Color(0x2878D0),
        Color(0xFFFFFF),
        Color(0x363635),
    ];

    pub fn rgb(self) -> (u8, u8, u8) {
        ((self.0 >> 16) as u8, (self.0 >> 8) as u8, self.0 as u8)
    }

    pub fn is_dark(self) -> bool {
        let (r, g, b) = self.rgb();
        0.299 * r as f32 + 0.587 * g as f32 + 0.114 * (b as f32) < 160.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    System,
    Serif,
    Rounded,
    Mono,
}

impl Font {
    pub const ALL: [Font; 4] = [Font::System, Font::Serif, Font::Rounded, Font::Mono];
}

/// How the redaction brush hides content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MosaicMode {
    /// Solid black with a square tip. Nothing of the original survives.
    Blackout,
    /// Pixelation with a round tip.
    Pixelate,
}

/// Outline of a highlighted area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Rect,
    Rounded,
    Ellipse,
}

/// How dark everything around the highlighted areas can get.
pub const DIM: (f32, f32) = (0.1, 0.95);

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Rect(R),
    Ellipse(R),
    Line(P, P),
    Arrow(P, P),
    Text {
        text: String,
        frame: R,
        font: Font,
        size: f32,
        angle: f32,
    },
    Mosaic {
        points: Vec<P>,
        mode: MosaicMode,
    },
    /// Freehand line.
    Pen(Vec<P>),
    /// Stays as it is while a black veil covers the rest of the picture.
    /// There is one veil for all of them, so `dim` is always the same.
    Spot {
        area: R,
        shape: Shape,
        dim: f32,
    },
    /// A number in a circle, with an arrow to `tip` if there is one.
    Step {
        /// 0 is an emptied number that is being typed.
        number: u32,
        at: P,
        radius: f32,
        tip: Option<P>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub id: u64,
    pub kind: Kind,
    pub color: Color,
    /// Stroke or brush width in source pixels; corner radius of a rounded spot.
    pub width: f32,
}

/// Defaults for new annotations, in display-independent units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub stroke: f32,
    pub stroke_color: Color,
    pub font: Font,
    pub font_size: f32,
    pub text_color: Color,
    pub brush: f32,
    pub mosaic: MosaicMode,
    pub shape: Shape,
    pub dim: f32,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            stroke: 4.0,
            stroke_color: Color::CORAL,
            font: Font::System,
            font_size: 18.0,
            text_color: Color::CORAL,
            brush: 24.0,
            mosaic: MosaicMode::Blackout,
            shape: Shape::Rounded,
            dim: 0.75,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// -1, 0 or 1 on each axis, e.g. (-1, 0) is the left edge.
    Edge(i8, i8),
    Start,
    End,
    TextCorner,
    Rotate,
}

pub const EDGES: [(i8, i8); 8] = [
    (-1, -1),
    (1, -1),
    (1, 1),
    (-1, 1),
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
];

pub fn edge_point(b: R, (hx, hy): (i8, i8)) -> P {
    p(
        b.x + b.w * (hx as f32 + 1.0) / 2.0,
        b.y + b.h * (hy as f32 + 1.0) / 2.0,
    )
}

/// The edge or corner to resize by when the mouse is at `q`.
pub fn edge_at(b: R, q: P, tol: f32) -> Option<(i8, i8)> {
    if let Some(e) = EDGES.iter().find(|e| edge_point(b, **e).dist(q) <= tol) {
        return Some(*e);
    }
    // The whole border is draggable, not only the visible knobs.
    let c = b.corners();
    [(0, -1), (1, 0), (0, 1), (-1, 0)]
        .into_iter()
        .enumerate()
        .find(|(i, _)| q.dist_to_segment(c[*i], c[(*i + 1) % 4]) <= tol * 0.6)
        .map(|(_, e)| e)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Gesture {
    Create { start: P, draft: Annotation },
    Move { original: Annotation, start: P, before: Record, changed: bool },
    Resize { original: Annotation, handle: Handle, before: Record, changed: bool },
    CropMove { original: R, start: P },
    CropResize { edge: (i8, i8), original: R },
    CropNew { start: P, original: R },
    /// Dragging the veil slider.
    Dim { before: Record, was: f32, changed: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub crop: R,
    pub annotations: Vec<Annotation>,
    pub selected: Option<u64>,
}

pub const MIN_CROP: f32 = 32.0;
pub const MAX_STEP: u32 = 999;

/// Radius of a step circle for a stroke width, both display-independent.
/// The width doubles as the size, so steps need no controls of their own.
pub fn step_radius(stroke: f32) -> f32 {
    9.0 + 1.5 * stroke
}

/// Typing a new number into a step.
#[derive(Clone, Debug)]
struct Typing {
    id: u64,
    before: Record,
    /// The first digit replaces the old number.
    fresh: bool,
}

/// Corner radius of rounded highlights, in display-independent units.
const CORNER: f32 = 12.0;

#[derive(Clone, Debug)]
pub struct Editor {
    pub bounds: R,
    /// Source pixels per display-independent unit.
    pub scale: f32,
    pub crop: R,
    pub crop_draft: Option<R>,
    pub annotations: Vec<Annotation>,
    pub selected: Option<u64>,
    pub tool: Tool,
    pub gesture: Option<Gesture>,
    pub style: Style,
    /// Counts committed content changes. Zero means the image is untouched.
    pub revision: u64,
    undo: Vec<Record>,
    redo: Vec<Record>,
    next_id: u64,
    typing: Option<Typing>,
}

impl Editor {
    pub fn new(bounds: R, crop: R, scale: f32, style: Style) -> Self {
        Editor {
            bounds,
            scale,
            crop: sanitize_crop(crop, bounds),
            crop_draft: None,
            annotations: Vec::new(),
            selected: None,
            tool: Tool::Select,
            gesture: None,
            style,
            revision: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            typing: None,
        }
    }

    // MARK: undo

    fn record(&self) -> Record {
        Record {
            crop: self.crop,
            annotations: self.annotations.clone(),
            selected: self.selected,
        }
    }

    /// Every new edit goes through here, so it also invalidates redo.
    fn commit(&mut self, before: Record) {
        self.undo.push(before);
        self.redo.clear();
        self.revision += 1;
    }

    pub fn can_undo(&self) -> bool {
        self.crop_draft.is_some() || !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.crop_draft.is_none() && !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.end_number(true);
        if self.crop_draft.take().is_some() {
            self.gesture = None;
            self.tool = Tool::Select;
            return;
        }
        self.cancel_gesture();
        if let Some(rec) = self.undo.pop() {
            self.redo.push(self.record());
            self.restore(rec);
        }
    }

    pub fn redo(&mut self) {
        self.end_number(true);
        if !self.can_redo() {
            return;
        }
        self.cancel_gesture();
        if let Some(rec) = self.redo.pop() {
            self.undo.push(self.record());
            self.restore(rec);
        }
    }

    fn restore(&mut self, rec: Record) {
        self.crop = rec.crop;
        self.annotations = rec.annotations;
        self.selected = rec.selected;
        self.gesture = None;
        self.revision += 1;
    }

    // MARK: lookup

    pub fn get(&self, id: u64) -> Option<&Annotation> {
        self.annotations.iter().find(|a| a.id == id)
    }

    fn put(&mut self, a: Annotation) {
        if let Some(slot) = self.annotations.iter_mut().find(|b| b.id == a.id) {
            *slot = a;
        }
    }

    pub fn selection(&self) -> Option<&Annotation> {
        self.selected.and_then(|id| self.get(id))
    }

    fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id - 1
    }

    pub fn hit(&self, q: P) -> Option<&Annotation> {
        let tol = 6.0 * self.scale;
        let near = |pts: &[P], tol: f32| match pts {
            [one] => q.dist(*one) <= tol,
            many => many.windows(2).any(|s| q.dist_to_segment(s[0], s[1]) <= tol),
        };
        let hits = |a: &&Annotation| match &a.kind {
            Kind::Rect(b) | Kind::Ellipse(b) | Kind::Spot { area: b, .. } => b.inset(-tol).contains(q),
            Kind::Line(s, e) | Kind::Arrow(s, e) => {
                q.dist_to_segment(*s, *e) <= tol.max(a.width / 2.0)
            }
            Kind::Text { frame, angle, .. } => {
                frame.contains(q.rotated(frame.center(), -angle))
            }
            Kind::Mosaic { points, .. } => {
                near(points, a.width / 2.0 + 4.0 * self.scale)
            }
            Kind::Pen(points) => near(points, tol.max(a.width / 2.0)),
            Kind::Step { at, radius, tip, .. } => {
                q.dist(*at) <= *radius || tip.is_some_and(|t| q.dist_to_segment(*at, t) <= tol.max(a.width / 2.0))
            }
        };
        // Highlights are large and lie below: whatever is inside comes first.
        let spot = |a: &&Annotation| matches!(a.kind, Kind::Spot { .. });
        let all = || self.annotations.iter().rev();
        all().filter(|a| !spot(a)).find(hits).or_else(|| all().filter(spot).find(hits))
    }

    /// Strength of the veil: that of the picture, else of the next highlight.
    pub fn dim(&self) -> f32 {
        let of = |a: &Annotation| if let Kind::Spot { dim, .. } = a.kind { Some(dim) } else { None };
        self.annotations.iter().find_map(of).unwrap_or(self.style.dim)
    }

    /// One drag of the slider is one undoable step.
    pub fn begin_dim(&mut self) {
        self.cancel_gesture();
        self.gesture = Some(Gesture::Dim { before: self.record(), was: self.style.dim, changed: false });
    }

    pub fn drag_dim(&mut self, to: f32) {
        let Some(Gesture::Dim { changed, .. }) = &mut self.gesture else { return };
        let to = to.clamp(DIM.0, DIM.1);
        self.style.dim = to;
        for a in &mut self.annotations {
            if let Kind::Spot { dim, .. } = &mut a.kind {
                *changed |= *dim != to;
                *dim = to;
            }
        }
    }

    /// Shape of the next highlight and of the selected one.
    pub fn set_shape(&mut self, to: Shape) {
        self.style.shape = to;
        let Some(mut a) = self.selection().cloned() else { return };
        if let Kind::Spot { shape, .. } = &mut a.kind {
            *shape = to;
            self.replace(a);
        }
    }

    /// Drag handles of the selected annotation.
    pub fn handles(&self) -> Vec<(Handle, P)> {
        let Some(a) = self.selection() else {
            return Vec::new();
        };
        match &a.kind {
            Kind::Rect(b) | Kind::Ellipse(b) | Kind::Spot { area: b, .. } => EDGES
                .iter()
                .map(|e| (Handle::Edge(e.0, e.1), edge_point(*b, *e)))
                .collect(),
            Kind::Line(s, e) | Kind::Arrow(s, e) => vec![(Handle::Start, *s), (Handle::End, *e)],
            Kind::Text { frame, angle, .. } => {
                let c = frame.center();
                let mut v: Vec<_> = frame
                    .corners()
                    .iter()
                    .map(|q| (Handle::TextCorner, q.rotated(c, *angle)))
                    .collect();
                let top = p(c.x, frame.y - 24.0 * self.scale);
                v.push((Handle::Rotate, top.rotated(c, *angle)));
                v
            }
            Kind::Step { tip: Some(t), .. } => vec![(Handle::End, *t)],
            Kind::Mosaic { .. } | Kind::Pen(_) | Kind::Step { .. } => Vec::new(),
        }
    }

    // MARK: steps

    /// The step whose circle is at `q`.
    pub fn step_at(&self, q: P) -> Option<&Annotation> {
        let hit = |a: &&Annotation| matches!(a.kind, Kind::Step { at, radius, .. } if q.dist(at) <= radius);
        self.annotations.iter().rev().find(hit)
    }

    /// Goes on from the step placed last.
    pub fn next_step(&self) -> u32 {
        let number = |a: &Annotation| if let Kind::Step { number, .. } = a.kind { Some(number) } else { None };
        self.annotations.iter().rev().find_map(number).map_or(1, |n| (n + 1).min(MAX_STEP))
    }

    /// Moves the run `old, old + 1, ...` from index `from` on to start at `new`.
    /// Steps after a jump were numbered on purpose and stay as they are.
    fn renumber(&mut self, from: usize, old: u32, new: u32) {
        let mut offset = 0;
        for a in &mut self.annotations[from..] {
            if let Kind::Step { number, .. } = &mut a.kind {
                if *number != old + offset {
                    break;
                }
                *number = (new + offset).min(MAX_STEP);
                offset += 1;
            }
        }
    }

    pub fn typing(&self) -> Option<u64> {
        self.typing.as_ref().map(|t| t.id)
    }

    pub fn begin_number(&mut self, id: u64) {
        self.end_number(true);
        self.cancel_gesture();
        if self.get(id).is_some_and(|a| matches!(a.kind, Kind::Step { .. })) {
            self.selected = Some(id);
            self.typing = Some(Typing { id, before: self.record(), fresh: true });
        }
    }

    /// Types a digit, or erases the last one.
    pub fn type_number(&mut self, digit: Option<u32>) {
        let Some(t) = &mut self.typing else { return };
        let (id, fresh) = (t.id, std::mem::take(&mut t.fresh));
        let Some(mut a) = self.get(id).cloned() else { return };
        if let Kind::Step { number, .. } = &mut a.kind {
            let next = match digit {
                Some(d) if fresh => d,
                Some(d) => *number * 10 + d,
                None => *number / 10,
            };
            if next <= MAX_STEP {
                *number = next;
            }
        }
        self.put(a);
    }

    /// Ends typing. The steps that counted on from this one follow it.
    pub fn end_number(&mut self, keep: bool) {
        let Some(t) = self.typing.take() else { return };
        let number = |list: &[Annotation]| {
            list.iter().enumerate().find_map(|(i, a)| match a.kind {
                Kind::Step { number, .. } if a.id == t.id => Some((i, number)),
                _ => None,
            })
        };
        let new = number(&self.annotations);
        self.annotations = t.before.annotations.clone();
        if let (true, Some((i, old)), Some((_, new))) = (keep, number(&self.annotations), new) {
            if new != old && new > 0 {
                self.renumber(i, old, new);
                self.commit(t.before);
            }
        }
    }

    pub fn handle_at(&self, q: P, tol: f32) -> Option<Handle> {
        self.handles()
            .into_iter()
            .filter(|(_, hp)| hp.dist(q) <= tol)
            .min_by(|a, b| a.1.dist(q).total_cmp(&b.1.dist(q)))
            .map(|(h, _)| h)
    }

    pub fn crop_edge_at(&self, q: P, tol: f32) -> Option<(i8, i8)> {
        edge_at(self.crop_draft?, q, tol)
    }

    // MARK: tools

    pub fn set_tool(&mut self, tool: Tool) {
        self.end_number(true);
        self.cancel_gesture();
        if tool == Tool::Crop {
            self.selected = None;
            if self.crop_draft.is_none() {
                self.crop_draft = Some(self.crop);
            }
        } else {
            self.apply_crop();
            if tool != Tool::Select {
                self.selected = None;
            }
        }
        self.tool = tool;
    }

    pub fn delete_selected(&mut self) {
        self.end_number(true);
        let Some(i) = self.annotations.iter().position(|a| Some(a.id) == self.selected) else { return };
        let before = self.record();
        let gone = self.annotations.remove(i);
        if let Kind::Step { number, .. } = gone.kind {
            self.renumber(i, number + 1, number);
        }
        self.selected = None;
        self.commit(before);
    }

    /// Applies stroke style to the selected shape as one undoable step.
    pub fn restyle_shape(&mut self, stroke: Option<f32>, color: Option<Color>) {
        self.end_number(true);
        let Some(mut a) = self.selection().cloned() else {
            return;
        };
        if matches!(a.kind, Kind::Text { .. } | Kind::Mosaic { .. } | Kind::Spot { .. }) {
            return;
        }
        if let Some(w) = stroke {
            a.width = w * self.scale;
            if let Kind::Step { radius, at, .. } = &mut a.kind {
                *radius = step_radius(w) * self.scale;
                *at = step_inside(*at, *radius, self.crop);
            }
        }
        if let Some(c) = color {
            a.color = c;
        }
        self.replace(a);
    }

    /// Replaces an annotation as one undoable step; no-op when unchanged.
    pub fn replace(&mut self, a: Annotation) {
        if self.get(a.id).is_none_or(|old| *old == a) {
            return;
        }
        let before = self.record();
        self.put(a);
        self.commit(before);
    }

    pub fn add_text(&mut self, text: String, frame: R, font: Font, size: f32, color: Color) {
        if text.trim().is_empty() {
            return;
        }
        let before = self.record();
        let id = self.new_id();
        self.annotations.push(Annotation {
            id,
            kind: Kind::Text { text, frame, font, size, angle: 0.0 },
            color,
            width: 0.0,
        });
        self.selected = Some(id);
        self.commit(before);
    }

    // MARK: gestures

    /// `handle_tol` is the grab radius around handles, in source pixels.
    pub fn pointer_down(&mut self, q: P, handle_tol: f32) {
        self.end_number(true);
        self.gesture = None;
        if self.tool == Tool::Crop {
            let Some(b) = self.crop_draft else { return };
            self.gesture = Some(if let Some(edge) = self.crop_edge_at(q, handle_tol) {
                Gesture::CropResize { edge, original: b }
            } else if b.contains(q) {
                Gesture::CropMove { original: b, start: q }
            } else {
                Gesture::CropNew { start: self.bounds.clamp(q), original: b }
            });
            return;
        }
        if let Some(handle) = self.handle_at(q, handle_tol) {
            let original = self.selection().cloned().unwrap();
            let before = self.record();
            self.gesture = Some(Gesture::Resize { original, handle, before, changed: false });
            return;
        }
        // A click on a number picks it instead of covering it with another one.
        let hit = match self.tool {
            Tool::Select => Some(self.hit(q).cloned()),
            Tool::Step => self.step_at(q).cloned().map(Some),
            _ => None,
        };
        if let Some(hit) = hit {
            self.selected = hit.as_ref().map(|a| a.id);
            if let Some(original) = hit {
                if !matches!(original.kind, Kind::Mosaic { .. }) {
                    let before = self.record();
                    self.gesture = Some(Gesture::Move { original, start: q, before, changed: false });
                }
            }
            return;
        }
        if !self.crop.contains(q) {
            return;
        }
        let s = self.style;
        let (kind, color, width) = match self.tool {
            Tool::Rect => (Kind::Rect(R { x: q.x, y: q.y, w: 0.0, h: 0.0 }), s.stroke_color, s.stroke),
            Tool::Ellipse => (Kind::Ellipse(R { x: q.x, y: q.y, w: 0.0, h: 0.0 }), s.stroke_color, s.stroke),
            Tool::Line => (Kind::Line(q, q), s.stroke_color, s.stroke),
            Tool::Arrow => (Kind::Arrow(q, q), s.stroke_color, s.stroke),
            Tool::Pen => (Kind::Pen(vec![q]), s.stroke_color, s.stroke),
            Tool::Step => {
                let radius = step_radius(s.stroke) * self.scale;
                let at = step_inside(q, radius, self.crop);
                (Kind::Step { number: self.next_step(), at, radius, tip: None }, s.stroke_color, s.stroke)
            }
            Tool::Spot => {
                let area = r(q.x, q.y, 0.0, 0.0);
                (Kind::Spot { area, shape: s.shape, dim: self.dim() }, Color(0), CORNER)
            }
            Tool::Mosaic => (Kind::Mosaic { points: vec![q], mode: s.mosaic }, Color(0), s.brush),
            _ => return,
        };
        self.selected = None;
        let id = self.new_id();
        let draft = Annotation { id, kind, color, width: width * self.scale };
        self.gesture = Some(Gesture::Create { start: q, draft });
    }

    /// `constrain` is Shift: squares, circles, 45 degree lines, 15 degree rotation.
    pub fn pointer_drag(&mut self, q: P, constrain: bool) {
        let Some(mut g) = self.gesture.take() else { return };
        let crop = self.crop;
        match &mut g {
            Gesture::Create { start, draft } => {
                let c = crop.clamp(q);
                match &mut draft.kind {
                    Kind::Rect(b) | Kind::Ellipse(b) | Kind::Spot { area: b, .. } => {
                        let c = if constrain { square_corner(*start, c) } else { c };
                        *b = R::from_points(*start, c);
                    }
                    Kind::Line(_, e) | Kind::Arrow(_, e) => {
                        *e = if constrain { snap45(*start, c) } else { c };
                    }
                    Kind::Mosaic { points, .. } => {
                        if points.last() != Some(&c) {
                            points.push(c);
                        }
                    }
                    Kind::Pen(points) => {
                        // Closer points only add jitter.
                        if points.last().is_none_or(|l| l.dist(c) >= 1.5 * self.scale) {
                            points.push(c);
                        }
                    }
                    Kind::Step { at, radius, tip, .. } => {
                        *tip = step_tip(*at, *radius, if constrain { snap45(*at, c) } else { c }, self.scale);
                    }
                    Kind::Text { .. } => {}
                }
            }
            Gesture::Move { original, start, changed, .. } => {
                let moved = translated(original, q.x - start.x, q.y - start.y, crop);
                // Ignore sub-threshold jitter so that a click never adds an undo step.
                if *changed || q.dist(*start) > 2.0 * self.scale {
                    *changed = true;
                    self.put(moved);
                }
            }
            Gesture::Resize { original, handle, changed, .. } => {
                let next = resized(original, *handle, q, crop, constrain, self.scale);
                *changed |= next != *original;
                self.put(next);
            }
            Gesture::CropMove { original, start } => {
                self.crop_draft =
                    Some(original.offset(q.x - start.x, q.y - start.y).shifted_into(self.bounds));
            }
            Gesture::CropResize { edge, original } => {
                self.crop_draft = Some(resize_crop(*original, *edge, q, self.bounds, MIN_CROP));
            }
            Gesture::CropNew { start, original } => {
                let n = R::from_points(*start, self.bounds.clamp(q));
                self.crop_draft = Some(if n.w >= MIN_CROP && n.h >= MIN_CROP { n } else { *original });
            }
            Gesture::Dim { .. } => {}
        }
        self.gesture = Some(g);
    }

    pub fn pointer_up(&mut self) {
        match self.gesture.take() {
            Some(Gesture::Create { draft, .. }) => self.finish_create(draft),
            Some(Gesture::Move { before, changed: true, .. })
            | Some(Gesture::Resize { before, changed: true, .. })
            | Some(Gesture::Dim { before, changed: true, .. }) => self.commit(before),
            _ => {}
        }
    }

    pub fn cancel_gesture(&mut self) {
        match self.gesture.take() {
            Some(Gesture::Move { before, .. }) | Some(Gesture::Resize { before, .. }) => {
                self.annotations = before.annotations;
            }
            Some(Gesture::Dim { before, was, .. }) => {
                self.annotations = before.annotations;
                self.style.dim = was;
            }
            Some(Gesture::CropMove { original, .. })
            | Some(Gesture::CropResize { original, .. })
            | Some(Gesture::CropNew { original, .. }) => self.crop_draft = Some(original),
            _ => {}
        }
    }

    fn finish_create(&mut self, mut a: Annotation) {
        match &mut a.kind {
            Kind::Rect(b) | Kind::Ellipse(b) | Kind::Spot { area: b, .. } => {
                if b.w <= 0.0 && b.h <= 0.0 {
                    return;
                }
                let min = 6.0 * self.scale;
                b.w = b.w.max(min).min(self.crop.w);
                b.h = b.h.max(min).min(self.crop.h);
                *b = b.shifted_into(self.crop);
            }
            Kind::Line(s, e) | Kind::Arrow(s, e) => {
                if s.dist(*e) < 3.0 * self.scale {
                    return;
                }
            }
            _ => {}
        }
        let before = self.record();
        // The next colour is for the next stroke, not for this one.
        self.selected = (!matches!(a.kind, Kind::Pen(_))).then_some(a.id);
        self.annotations.push(a);
        self.commit(before);
    }

    // MARK: crop

    pub fn apply_crop(&mut self) {
        let Some(d) = self.crop_draft.take() else { return };
        let next = sanitize_crop(d, self.bounds);
        if next != self.crop {
            let before = self.record();
            self.crop = next;
            self.commit(before);
        }
    }
}

pub fn sanitize_crop(c: R, bounds: R) -> R {
    c.pixel_aligned().intersect(bounds).unwrap_or(bounds)
}

fn square_corner(start: P, c: P) -> P {
    let d = (c.x - start.x).abs().min((c.y - start.y).abs());
    p(
        start.x + d * (c.x - start.x).signum(),
        start.y + d * (c.y - start.y).signum(),
    )
}

fn snap45(start: P, c: P) -> P {
    let step = std::f32::consts::FRAC_PI_4;
    let a = ((c.y - start.y).atan2(c.x - start.x) / step).round() * step;
    // Project so that the result never leaves the clamped area.
    let len = (c.x - start.x) * a.cos() + (c.y - start.y) * a.sin();
    let len = if a.cos().abs() > 0.1 { len.min((c.x - start.x).abs() / a.cos().abs()) } else { len };
    let len = if a.sin().abs() > 0.1 { len.min((c.y - start.y).abs() / a.sin().abs()) } else { len };
    p(start.x + len * a.cos(), start.y + len * a.sin())
}

pub fn bounds_of(points: &[P]) -> R {
    let (mut lo, mut hi) = (points[0], points[0]);
    for q in points {
        lo = p(lo.x.min(q.x), lo.y.min(q.y));
        hi = p(hi.x.max(q.x), hi.y.max(q.y));
    }
    R::from_points(lo, hi)
}

/// Keeps the whole circle inside the crop where there is room for it.
fn step_inside(at: P, radius: f32, crop: R) -> P {
    r(at.x - radius, at.y - radius, 2.0 * radius, 2.0 * radius).shifted_into(crop).center()
}

/// No arrow until it is long enough to be seen next to the circle.
fn step_tip(at: P, radius: f32, tip: P, scale: f32) -> Option<P> {
    (at.dist(tip) > radius + 8.0 * scale).then_some(tip)
}

/// Moves an annotation, stopping at the crop edges.
fn translated(a: &Annotation, dx: f32, dy: f32, crop: R) -> Annotation {
    let mut out = a.clone();
    match &mut out.kind {
        Kind::Rect(b) | Kind::Ellipse(b) | Kind::Spot { area: b, .. } => *b = b.offset(dx, dy).shifted_into(crop),
        Kind::Line(s, e) | Kind::Arrow(s, e) => {
            let b = R::from_points(*s, *e);
            let m = b.offset(dx, dy).shifted_into(crop);
            let (dx, dy) = (m.x - b.x, m.y - b.y);
            *s = s.offset(dx, dy);
            *e = e.offset(dx, dy);
        }
        Kind::Text { frame, .. } => {
            let c = frame.center();
            let m = crop.clamp(c.offset(dx, dy));
            *frame = frame.offset(m.x - c.x, m.y - c.y);
        }
        Kind::Pen(points) => {
            let b = bounds_of(points);
            let m = b.offset(dx, dy).shifted_into(crop);
            for q in points {
                *q = q.offset(m.x - b.x, m.y - b.y);
            }
        }
        Kind::Step { at, radius, tip, .. } => {
            let mut b = r(at.x - *radius, at.y - *radius, 2.0 * *radius, 2.0 * *radius);
            if let Some(t) = tip {
                b = R::from_edges(b.x.min(t.x), b.y.min(t.y), b.right().max(t.x), b.bottom().max(t.y));
            }
            let m = b.offset(dx, dy).shifted_into(crop);
            let (dx, dy) = (m.x - b.x, m.y - b.y);
            *at = at.offset(dx, dy);
            *tip = tip.map(|t| t.offset(dx, dy));
        }
        Kind::Mosaic { .. } => {}
    }
    out
}

fn resized(a: &Annotation, handle: Handle, q: P, crop: R, constrain: bool, scale: f32) -> Annotation {
    let mut out = a.clone();
    match (&mut out.kind, handle) {
        (Kind::Rect(b) | Kind::Ellipse(b) | Kind::Spot { area: b, .. }, Handle::Edge(hx, hy)) => {
            let c = crop.clamp(q);
            let anchor = edge_point(*b, (-hx, -hy));
            let mut moving = p(
                if hx == 0 { b.right() } else { c.x },
                if hy == 0 { b.bottom() } else { c.y },
            );
            let anchor = p(
                if hx == 0 { b.x } else { anchor.x },
                if hy == 0 { b.y } else { anchor.y },
            );
            if constrain && hx != 0 && hy != 0 {
                moving = square_corner(anchor, moving);
            }
            let min = 6.0 * scale;
            let n = R::from_points(anchor, moving);
            *b = r(n.x, n.y, n.w.max(min), n.h.max(min)).shifted_into(crop);
        }
        (Kind::Line(s, e), Handle::Start) | (Kind::Arrow(s, e), Handle::Start) => {
            let c = crop.clamp(q);
            *s = if constrain { snap45(*e, c) } else { c };
        }
        (Kind::Line(s, e), Handle::End) | (Kind::Arrow(s, e), Handle::End) => {
            let c = crop.clamp(q);
            *e = if constrain { snap45(*s, c) } else { c };
        }
        (Kind::Step { at, radius, tip, .. }, Handle::End) => {
            let c = crop.clamp(q);
            *tip = step_tip(*at, *radius, if constrain { snap45(*at, c) } else { c }, scale);
        }
        (Kind::Text { frame, size, .. }, Handle::TextCorner) => {
            let c = frame.center();
            let base = c.dist(p(frame.x, frame.y)).max(1.0);
            let next = (*size * c.dist(q) / base).clamp(8.0 * scale, 240.0 * scale);
            let f = next / *size;
            *size = next;
            *frame = r(c.x - frame.w * f / 2.0, c.y - frame.h * f / 2.0, frame.w * f, frame.h * f);
        }
        (Kind::Text { frame, angle, .. }, Handle::Rotate) => {
            let c = frame.center();
            let mut deg = (q.y - c.y).atan2(q.x - c.x).to_degrees() + 90.0;
            if constrain {
                deg = (deg / 15.0).round() * 15.0;
            }
            *angle = normalize_angle(deg);
        }
        _ => {}
    }
    out
}

pub fn resize_crop(b: R, (hx, hy): (i8, i8), q: P, bounds: R, min: f32) -> R {
    let q = bounds.clamp(q);
    let (mw, mh) = (min.min(bounds.w), min.min(bounds.h));
    let (mut x0, mut y0, mut x1, mut y1) = (b.x, b.y, b.right(), b.bottom());
    // A selection smaller than the minimum may start out below it.
    match hx {
        -1 => x0 = q.x.min(x1 - mw).max(bounds.x),
        1 => x1 = q.x.max(x0 + mw).min(bounds.right()),
        _ => {}
    }
    match hy {
        -1 => y0 = q.y.min(y1 - mh).max(bounds.y),
        1 => y1 = q.y.max(y0 + mh).min(bounds.bottom()),
        _ => {}
    }
    R::from_edges(x0, y0, x1, y1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed() -> Editor {
        Editor::new(
            r(0.0, 0.0, 1000.0, 800.0),
            r(100.0, 100.0, 400.0, 300.0),
            1.0,
            Style::default(),
        )
    }

    fn drag(e: &mut Editor, a: P, b: P) {
        e.pointer_down(a, 8.0);
        e.pointer_drag(b, false);
        e.pointer_up();
    }

    #[test]
    fn draws_and_undoes_and_redoes() {
        let mut e = ed();
        e.set_tool(Tool::Rect);
        drag(&mut e, p(120.0, 120.0), p(200.0, 180.0));
        assert_eq!(e.annotations[0].kind, Kind::Rect(r(120.0, 120.0, 80.0, 60.0)));
        assert_eq!(e.revision, 1);
        e.undo();
        assert!(e.annotations.is_empty() && e.can_redo());
        e.redo();
        assert_eq!(e.annotations.len(), 1);
        e.set_tool(Tool::Line);
        drag(&mut e, p(300.0, 300.0), p(350.0, 350.0));
        assert!(!e.can_redo());
    }

    #[test]
    fn shapes_are_clamped_to_crop_and_start_inside_it() {
        let mut e = ed();
        e.set_tool(Tool::Ellipse);
        drag(&mut e, p(50.0, 50.0), p(200.0, 200.0));
        assert!(e.annotations.is_empty());
        drag(&mut e, p(450.0, 350.0), p(900.0, 900.0));
        assert_eq!(e.annotations[0].kind, Kind::Ellipse(r(450.0, 350.0, 50.0, 50.0)));
    }

    #[test]
    fn click_without_drag_creates_no_shape_but_does_blackout_a_square() {
        let mut e = ed();
        for t in [Tool::Rect, Tool::Line, Tool::Arrow] {
            e.set_tool(t);
            e.pointer_down(p(200.0, 200.0), 8.0);
            e.pointer_up();
        }
        assert!(e.annotations.is_empty() && !e.can_undo());
        e.set_tool(Tool::Mosaic);
        e.pointer_down(p(200.0, 200.0), 8.0);
        e.pointer_up();
        let a = &e.annotations[0];
        assert_eq!(a.width, 24.0);
        assert!(matches!(&a.kind, Kind::Mosaic { points, mode: MosaicMode::Blackout } if points.len() == 1));
    }

    #[test]
    fn moving_is_one_undo_step_and_clicks_are_none() {
        let mut e = ed();
        e.set_tool(Tool::Rect);
        drag(&mut e, p(120.0, 120.0), p(220.0, 220.0));
        e.set_tool(Tool::Select);
        let rev = e.revision;
        e.pointer_down(p(170.0, 170.0), 8.0);
        e.pointer_up();
        assert_eq!(e.revision, rev);
        e.pointer_down(p(170.0, 170.0), 8.0);
        for i in 0..20 {
            e.pointer_drag(p(170.0 + i as f32 * 100.0, 170.0), false);
        }
        e.pointer_up();
        assert_eq!(e.annotations[0].kind, Kind::Rect(r(400.0, 120.0, 100.0, 100.0)));
        e.undo();
        assert_eq!(e.annotations[0].kind, Kind::Rect(r(120.0, 120.0, 100.0, 100.0)));
    }

    #[test]
    fn resize_handles() {
        let mut e = ed();
        e.set_tool(Tool::Rect);
        drag(&mut e, p(120.0, 120.0), p(220.0, 220.0));
        drag(&mut e, p(220.0, 170.0), p(300.0, 999.0));
        assert_eq!(e.annotations.len(), 1);
        assert_eq!(e.annotations[0].kind, Kind::Rect(r(120.0, 120.0, 180.0, 100.0)));
        drag(&mut e, p(120.0, 120.0), p(140.0, 130.0));
        assert_eq!(e.annotations[0].kind, Kind::Rect(r(140.0, 130.0, 160.0, 90.0)));
    }

    #[test]
    fn crop_can_grow_past_selection_and_undo_keeps_annotations() {
        let mut e = ed();
        e.set_tool(Tool::Rect);
        drag(&mut e, p(120.0, 120.0), p(220.0, 220.0));
        e.set_tool(Tool::Crop);
        drag(&mut e, p(500.0, 400.0), p(5000.0, 700.0));
        assert_eq!(e.crop_draft, Some(r(100.0, 100.0, 900.0, 600.0)));
        e.set_tool(Tool::Select);
        assert_eq!(e.crop, r(100.0, 100.0, 900.0, 600.0));
        assert_eq!(e.annotations.len(), 1);
        e.undo();
        assert_eq!(e.crop, r(100.0, 100.0, 400.0, 300.0));
        e.undo();
        assert!(e.annotations.is_empty());
    }

    #[test]
    fn crop_minimum_and_cancel() {
        let mut e = ed();
        e.set_tool(Tool::Crop);
        drag(&mut e, p(100.0, 100.0), p(499.0, 399.0));
        assert_eq!(e.crop_draft, Some(r(468.0, 368.0, 32.0, 32.0)));
        e.undo();
        assert_eq!(e.crop_draft, None);
        assert_eq!(e.crop, r(100.0, 100.0, 400.0, 300.0));
        assert!(!e.can_undo());
    }

    #[test]
    fn text_rotate_and_scale() {
        let mut e = ed();
        e.add_text("你好".into(), r(200.0, 200.0, 40.0, 20.0), Font::System, 18.0, Color::CORAL);
        e.add_text("  \n".into(), r(0.0, 0.0, 1.0, 1.0), Font::System, 18.0, Color::CORAL);
        assert_eq!(e.annotations.len(), 1);
        drag(&mut e, p(220.0, 176.0), p(300.0, 210.0));
        let Kind::Text { angle, .. } = &e.annotations[0].kind else { panic!() };
        assert!((angle - 90.0).abs() < 0.01);
        assert!(e.hit(p(220.0, 228.0)).is_some());
        assert!(e.hit(p(238.0, 210.0)).is_none());
    }

    #[test]
    fn restyle_is_undoable_and_noop_when_same() {
        let mut e = ed();
        e.set_tool(Tool::Arrow);
        drag(&mut e, p(120.0, 120.0), p(220.0, 220.0));
        let rev = e.revision;
        e.restyle_shape(Some(4.0), None);
        assert_eq!(e.revision, rev);
        e.restyle_shape(Some(8.0), Some(Color(1)));
        assert_eq!((e.annotations[0].width, e.annotations[0].color), (8.0, Color(1)));
        e.undo();
        assert_eq!(e.annotations[0].width, 4.0);
    }

    #[test]
    fn undo_mid_drag_restores_original() {
        let mut e = ed();
        e.set_tool(Tool::Rect);
        drag(&mut e, p(120.0, 120.0), p(220.0, 220.0));
        e.set_tool(Tool::Select);
        e.pointer_down(p(170.0, 170.0), 8.0);
        e.pointer_drag(p(200.0, 200.0), false);
        e.cancel_gesture();
        assert_eq!(e.annotations[0].kind, Kind::Rect(r(120.0, 120.0, 100.0, 100.0)));
    }

    #[test]
    fn shift_constrains() {
        let mut e = ed();
        e.set_tool(Tool::Rect);
        e.pointer_down(p(200.0, 200.0), 8.0);
        e.pointer_drag(p(300.0, 250.0), true);
        e.pointer_up();
        assert_eq!(e.annotations[0].kind, Kind::Rect(r(200.0, 200.0, 50.0, 50.0)));
        e.set_tool(Tool::Line);
        e.pointer_down(p(200.0, 200.0), 8.0);
        e.pointer_drag(p(300.0, 205.0), true);
        e.pointer_up();
        let Kind::Line(_, end) = e.annotations[1].kind else { panic!() };
        assert!((end.y - 200.0).abs() < 0.01 && (end.x - 300.0).abs() < 0.01);
    }

    #[test]
    fn highlights_share_one_veil_and_a_slider_drag_is_one_step() {
        let mut e = ed();
        e.set_tool(Tool::Spot);
        for x in [100.0, 400.0] {
            e.pointer_down(p(x, 100.0), 5.0);
            e.pointer_drag(p(x + 200.0, 200.0), false);
            e.pointer_up();
        }
        e.set_shape(Shape::Ellipse);
        let spots = |e: &Editor| -> Vec<(Shape, f32)> {
            let of = |a: &Annotation| if let Kind::Spot { shape, dim, .. } = a.kind { (shape, dim) } else { panic!() };
            e.annotations.iter().map(of).collect()
        };
        assert_eq!(spots(&e), [(Shape::Rounded, 0.75), (Shape::Ellipse, 0.75)]);
        e.begin_dim();
        e.drag_dim(0.5);
        e.drag_dim(0.0);
        e.pointer_up();
        assert_eq!(spots(&e), [(Shape::Rounded, DIM.0), (Shape::Ellipse, DIM.0)]);
        e.undo();
        assert_eq!(spots(&e), [(Shape::Rounded, 0.75), (Shape::Ellipse, 0.75)]);
        assert_eq!(e.dim(), 0.75, "the slider follows undo");
        e.begin_dim();
        e.drag_dim(0.3);
        e.cancel_gesture();
        assert_eq!(e.dim(), 0.75);
    }

    #[test]
    fn pen_strokes_stay_unselected_but_can_be_picked_and_moved() {
        let mut e = ed();
        e.set_tool(Tool::Spot);
        e.pointer_down(p(50.0, 50.0), 5.0);
        e.pointer_drag(p(500.0, 500.0), false);
        e.pointer_up();
        e.set_tool(Tool::Pen);
        e.pointer_down(p(100.0, 100.0), 5.0);
        for i in 1..=20 {
            e.pointer_drag(p(100.0 + 5.0 * i as f32, 100.0), false);
        }
        e.pointer_up();
        assert_eq!(e.selected, None);
        e.set_tool(Tool::Select);
        // The highlight around it was drawn first and is larger.
        e.pointer_down(p(150.0, 101.0), 5.0);
        e.pointer_drag(p(-900.0, 131.0), false);
        e.pointer_up();
        let Some(Kind::Pen(pts)) = e.selection().map(|a| &a.kind) else { panic!() };
        assert_eq!(bounds_of(pts), r(e.crop.x, 130.0, 100.0, 0.0), "stops at the edge");
    }

    fn click(e: &mut Editor, q: P) {
        e.pointer_down(q, 8.0);
        e.pointer_up();
    }

    fn numbers(e: &Editor) -> Vec<u32> {
        let of = |a: &Annotation| if let Kind::Step { number, .. } = a.kind { Some(number) } else { None };
        e.annotations.iter().filter_map(of).collect()
    }

    /// Clicks at (150, 200), (200, 200) and so on.
    fn steps(count: usize) -> Editor {
        let mut e = ed();
        e.set_tool(Tool::Step);
        (0..count).for_each(|i| click(&mut e, p(150.0 + 50.0 * i as f32, 200.0)));
        e
    }

    fn renumber(e: &mut Editor, i: usize, digits: &[u32]) {
        e.begin_number(e.annotations[i].id);
        digits.iter().for_each(|d| e.type_number(Some(*d)));
        e.end_number(true);
    }

    #[test]
    fn steps_count_on_and_close_the_gap() {
        let mut e = steps(3);
        assert_eq!((numbers(&e), e.tool), (vec![1, 2, 3], Tool::Step));
        let ids: Vec<u64> = e.annotations.iter().map(|a| a.id).collect();
        // A click on a number selects it, even with the step tool.
        click(&mut e, p(205.0, 200.0));
        assert_eq!((numbers(&e).len(), e.selected), (3, Some(ids[1])));
        e.delete_selected();
        assert_eq!(numbers(&e), [1, 2]);
        e.undo();
        assert_eq!(numbers(&e), [1, 2, 3]);
        assert_eq!(e.annotations.iter().map(|a| a.id).collect::<Vec<_>>(), ids);
        e.redo();
        click(&mut e, p(400.0, 300.0));
        assert_eq!(numbers(&e), [1, 2, 3]);
    }

    #[test]
    fn later_steps_follow_a_typed_number() {
        let mut e = steps(4);
        renumber(&mut e, 2, &[2, 0]);
        assert_eq!(numbers(&e), [1, 2, 20, 21]);
        assert_eq!(e.next_step(), 22);
        // The jump to 20 was made on purpose and stays.
        e.selected = Some(e.annotations[0].id);
        e.delete_selected();
        assert_eq!(numbers(&e), [1, 20, 21]);
        e.undo();
        e.undo();
        assert_eq!(numbers(&e), [1, 2, 3, 4], "typing is one step");
        renumber(&mut e, 0, &[4]);
        assert_eq!(numbers(&e), [4, 5, 6, 7]);
    }

    #[test]
    fn typing_can_be_cancelled_and_never_leaves_a_blank() {
        let mut e = steps(2);
        let rev = e.revision;
        e.begin_number(e.annotations[0].id);
        for d in [Some(1), Some(2), Some(3), Some(4)] {
            e.type_number(d);
        }
        assert_eq!(numbers(&e), [123, 2]);
        e.type_number(None);
        assert_eq!(numbers(&e), [12, 2]);
        e.end_number(false);
        assert_eq!(numbers(&e), [1, 2]);
        e.begin_number(e.annotations[0].id);
        e.type_number(None);
        assert_eq!(numbers(&e), [0, 2]);
        click(&mut e, p(150.0, 200.0));
        assert_eq!((numbers(&e), e.revision), (vec![1, 2], rev));
        renumber(&mut e, 1, &[9, 9, 9]);
        click(&mut e, p(400.0, 300.0));
        assert_eq!(numbers(&e), [1, 999, 999]);
    }

    #[test]
    fn steps_with_arrows_stay_in_one_piece() {
        let mut e = ed();
        e.set_tool(Tool::Step);
        drag(&mut e, p(102.0, 200.0), p(200.0, 200.0));
        let step = |e: &Editor| if let Kind::Step { at, tip, .. } = e.annotations[0].kind { (at, tip) } else { panic!() };
        assert_eq!(step(&e), (p(115.0, 200.0), Some(p(200.0, 200.0))), "whole circle inside");
        // The arrow end can be dragged with either tool, back into the circle too.
        drag(&mut e, p(200.0, 200.0), p(200.0, 300.0));
        assert_eq!(step(&e), (p(115.0, 200.0), Some(p(200.0, 300.0))));
        drag(&mut e, p(115.0, 200.0), p(900.0, 200.0));
        assert_eq!(step(&e), (p(415.0, 200.0), Some(p(500.0, 300.0))), "stops at the edge");
        drag(&mut e, p(500.0, 300.0), p(420.0, 205.0));
        assert_eq!(step(&e), (p(415.0, 200.0), None));
        e.restyle_shape(Some(8.0), None);
        assert!(matches!(e.annotations[0].kind, Kind::Step { radius: 21.0, .. }));
        // A tiny drag is a click, and a cancelled one uses up no number.
        drag(&mut e, p(200.0, 350.0), p(206.0, 350.0));
        assert!(matches!(e.annotations[1].kind, Kind::Step { number: 2, tip: None, .. }));
        e.pointer_down(p(300.0, 350.0), 8.0);
        e.cancel_gesture();
        assert_eq!(e.next_step(), 3);
    }
}
