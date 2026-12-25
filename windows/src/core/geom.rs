//! Points and rectangles. Origin is top-left, y grows downwards.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct P {
    pub x: f32,
    pub y: f32,
}

pub const fn p(x: f32, y: f32) -> P {
    P { x, y }
}

impl P {
    pub fn dist(self, o: P) -> f32 {
        (self.x - o.x).hypot(self.y - o.y)
    }

    /// Point on the way to `o`, from 0 to 1.
    pub fn lerp(self, o: P, t: f32) -> P {
        p(self.x + (o.x - self.x) * t, self.y + (o.y - self.y) * t)
    }

    pub fn offset(self, dx: f32, dy: f32) -> P {
        p(self.x + dx, self.y + dy)
    }

    /// Clockwise on screen, because y points down.
    pub fn rotated(self, center: P, degrees: f32) -> P {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (dx, dy) = (self.x - center.x, self.y - center.y);
        p(center.x + dx * cos - dy * sin, center.y + dx * sin + dy * cos)
    }

    pub fn dist_to_segment(self, a: P, b: P) -> f32 {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len2 = dx * dx + dy * dy;
        if len2 <= 0.0 {
            return self.dist(a);
        }
        let t = (((self.x - a.x) * dx + (self.y - a.y) * dy) / len2).clamp(0.0, 1.0);
        self.dist(p(a.x + t * dx, a.y + t * dy))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn r(x: f32, y: f32, w: f32, h: f32) -> R {
    R { x, y, w, h }
}

impl R {
    pub fn from_points(a: P, b: P) -> R {
        r(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
    }

    /// Every pixel from `a` to `b`, both included.
    pub fn spanning(a: P, b: P) -> R {
        let c = R::from_points(a, b);
        r(c.x, c.y, c.w + 1.0, c.h + 1.0)
    }

    pub fn from_edges(x0: f32, y0: f32, x1: f32, y1: f32) -> R {
        r(x0, y0, x1 - x0, y1 - y0)
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn center(self) -> P {
        p(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(self, q: P) -> bool {
        q.x >= self.x && q.x < self.right() && q.y >= self.y && q.y < self.bottom()
    }

    pub fn contains_rect(self, o: R) -> bool {
        o.x >= self.x && o.y >= self.y && o.right() <= self.right() && o.bottom() <= self.bottom()
    }

    pub fn inset(self, d: f32) -> R {
        r(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }

    pub fn offset(self, dx: f32, dy: f32) -> R {
        r(self.x + dx, self.y + dy, self.w, self.h)
    }

    pub fn intersect(self, o: R) -> Option<R> {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = self.right().min(o.right());
        let y1 = self.bottom().min(o.bottom());
        (x1 > x0 && y1 > y0).then(|| R::from_edges(x0, y0, x1, y1))
    }

    pub fn clamp(self, q: P) -> P {
        p(q.x.clamp(self.x, self.right()), q.y.clamp(self.y, self.bottom()))
    }

    /// Moves the rectangle so that it fits inside `bounds`.
    pub fn shifted_into(self, bounds: R) -> R {
        let x = self.x.min(bounds.right() - self.w).max(bounds.x);
        let y = self.y.min(bounds.bottom() - self.h).max(bounds.y);
        r(x, y, self.w, self.h)
    }

    pub fn corners(self) -> [P; 4] {
        [
            p(self.x, self.y),
            p(self.right(), self.y),
            p(self.right(), self.bottom()),
            p(self.x, self.bottom()),
        ]
    }

    /// Expands outwards to whole pixels.
    pub fn pixel_aligned(self) -> R {
        R::from_edges(
            self.x.floor(),
            self.y.floor(),
            self.right().ceil(),
            self.bottom().ceil(),
        )
    }
}

/// Normalizes to `(-180, 180]`.
pub fn normalize_angle(degrees: f32) -> f32 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let v = degrees.rem_euclid(360.0);
    if v > 180.0 {
        v - 360.0
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angles_wrap() {
        assert_eq!(normalize_angle(-180.0), 180.0);
        assert_eq!(normalize_angle(190.0), -170.0);
        assert_eq!(normalize_angle(720.0), 0.0);
        assert_eq!(normalize_angle(f32::NAN), 0.0);
    }

    #[test]
    fn rotation_is_clockwise_on_screen() {
        let q = p(10.0, 0.0).rotated(p(0.0, 0.0), 90.0);
        assert!(q.dist(p(0.0, 10.0)) < 1e-4);
    }

    #[test]
    fn rect_basics() {
        let a = R::from_points(p(10.0, 20.0), p(4.0, 5.0));
        assert_eq!(a, r(4.0, 5.0, 6.0, 15.0));
        assert_eq!(R::spanning(p(9.0, 4.0), p(4.0, 4.0)), r(4.0, 4.0, 6.0, 1.0));
        assert_eq!(a.intersect(r(100.0, 0.0, 5.0, 5.0)), None);
        assert_eq!(r(95.0, -5.0, 20.0, 20.0).shifted_into(r(0.0, 0.0, 100.0, 100.0)), r(80.0, 0.0, 20.0, 20.0));
    }
}
