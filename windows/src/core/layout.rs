//! Placement of the toolbar near the selection.

use super::geom::*;

const MARGIN: f32 = 12.0;

/// Below the selection if it fits, otherwise above, otherwise docked inside
/// the screen edge that is further from the selection's centre.
pub fn toolbar(selection: R, screen: R, w: f32, h: f32) -> R {
    let area = screen.inset(MARGIN);
    let x = selection.center().x - w / 2.0;
    let below = selection.bottom() + MARGIN;
    let above = selection.y - MARGIN - h;
    let y = if below + h <= area.bottom() {
        below
    } else if above >= area.y {
        above
    } else if selection.center().y <= screen.center().y {
        area.bottom() - h
    } else {
        area.y
    };
    r(x, y, w, h).shifted_into(area)
}

/// Size badge: above the selection, or just inside it at the top of the screen.
pub fn badge(selection: R, screen: R, w: f32, h: f32) -> R {
    let y = if selection.y - h - 6.0 >= screen.y { selection.y - h - 6.0 } else { selection.y + 6.0 };
    r(selection.x, y, w, h).shifted_into(screen.inset(2.0))
}

/// To the right of the area if there is room, else to the left, else inside
/// its right edge. The flag tells whether it covers part of the area.
pub fn beside(area: R, screen: R, w: f32, h: f32, gap: f32) -> (R, bool) {
    let x = if area.right() + gap + w <= screen.right() {
        area.right() + gap
    } else if area.x - gap - w >= screen.x {
        area.x - gap - w
    } else {
        area.right() - gap - w
    };
    let b = r(x, area.y, w, h).shifted_into(screen);
    let b = r(b.x.round(), b.y.round(), b.w.round(), b.h.round());
    (b, b.intersect(area).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: R = r(0.0, 0.0, 1920.0, 1080.0);

    #[test]
    fn prefers_below_then_above_then_docks() {
        assert_eq!(toolbar(r(800.0, 200.0, 300.0, 200.0), S, 600.0, 60.0), r(650.0, 412.0, 600.0, 60.0));
        assert_eq!(toolbar(r(800.0, 700.0, 300.0, 370.0), S, 600.0, 60.0).y, 628.0);
        assert_eq!(toolbar(S, S, 600.0, 60.0), r(660.0, 1008.0, 600.0, 60.0));
    }

    #[test]
    fn beside_avoids_the_area() {
        let at = |a: R| beside(a, S, 200.0, 300.0, 10.0);
        assert_eq!(at(r(100.0, 50.0, 800.0, 600.0)), (r(910.0, 50.0, 200.0, 300.0), false));
        assert_eq!(at(r(900.0, 900.0, 1000.0, 100.0)), (r(690.0, 780.0, 200.0, 300.0), false));
        assert_eq!(at(S), (r(1710.0, 0.0, 200.0, 300.0), true));
    }

    #[test]
    fn stays_on_screen() {
        assert_eq!(toolbar(r(0.0, 0.0, 50.0, 50.0), S, 600.0, 60.0).x, 12.0);
        assert_eq!(toolbar(r(1900.0, 0.0, 20.0, 50.0), S, 600.0, 60.0).right(), 1908.0);
        assert_eq!(badge(r(100.0, 0.0, 50.0, 50.0), S, 80.0, 20.0).y, 6.0);
    }
}
