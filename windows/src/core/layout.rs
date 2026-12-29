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

/// Grows an area around its middle until no side is shorter than `min`.
pub fn at_least(area: R, min: f32, screen: R) -> R {
    let (w, h) = (area.w.max(min).min(screen.w), area.h.max(min).min(screen.h));
    let c = area.center();
    r((c.x - w / 2.0).round(), (c.y - h / 2.0).round(), w, h).shifted_into(screen)
}

/// Size badge: above the selection, or just inside it at the top of the screen.
pub fn badge(selection: R, screen: R, w: f32, h: f32) -> R {
    let y = if selection.y - h - 6.0 >= screen.y { selection.y - h - 6.0 } else { selection.y + 6.0 };
    r(selection.x, y, w, h).shifted_into(screen.inset(2.0))
}

/// Finds a free spot next to the area: right, left, or the larger of above
/// and below. There the height shrinks to what is there, down to `min_h`. Without
/// any room it goes inside the lower right corner, and the flag is set.
pub fn beside(area: R, screen: R, w: f32, h: f32, min_h: f32, gap: f32) -> (R, bool) {
    let side = |x: f32| r(x, area.bottom() - h, w, h).shifted_into(screen);
    let (above, below) = (area.y - gap - screen.y, screen.bottom() - area.bottom() - gap);
    let stacked = |y: f32, h: f32| r(area.right() - w, y, w, h).shifted_into(screen);
    let (b, inside) = if area.right() + gap + w <= screen.right() {
        (side(area.right() + gap), false)
    } else if area.x - gap - w >= screen.x {
        (side(area.x - gap - w), false)
    } else if above >= min_h && above >= below {
        let h = h.min(above);
        (stacked(area.y - gap - h, h), false)
    } else if below >= min_h {
        (stacked(area.bottom() + gap, h.min(below)), false)
    } else {
        (side(area.right() - gap - w), true)
    };
    (r(b.x.round(), b.y.round(), b.w.floor(), b.h.floor()), inside)
}

/// The panel of the text recognition, which must not cover the picture: next to
/// the toolbar, beside the picture, or on its other side. Where nothing is free,
/// the place that covers least of the picture.
pub fn panel(picture: R, bar: R, screen: R, w: f32, h: f32) -> R {
    let area = screen.inset(6.0);
    let under = bar.center().y >= picture.center().y;
    let (above, below) = (bar.y - 6.0 - h, bar.bottom() + 6.0);
    let center = |y: f32| r(bar.center().x - w / 2.0, y, w, h);
    let mut places = vec![center(if under { below } else { above })];
    for x in [picture.right() + MARGIN, picture.x - MARGIN - w] {
        places.extend([picture.y, above, below].map(|y| r(x, y, w, h)));
    }
    places.push(center(if under { picture.y - MARGIN - h } else { picture.bottom() + MARGIN }));
    for x in [area.right() - w, area.x] {
        places.extend([area.bottom() - h, above, below, area.y].map(|y| r(x, y, w, h)));
    }
    let covered = |a: R, b: R| a.intersect(b).map_or(0.0, |c| c.w * c.h);
    // The buttons matter more than the picture. The first of equal places wins.
    let cost = |b: &R| covered(*b, picture) + covered(*b, bar) * 100.0;
    let places = places.into_iter().map(|b| b.shifted_into(area));
    places.min_by(|a, b| cost(a).total_cmp(&cost(b))).unwrap()
}

/// The magnifier: below and right of the mouse, or on the other side where the
/// screen ends.
pub fn loupe(mouse: P, screen: R, w: f32, h: f32, gap: f32) -> R {
    let place = |at: f32, size: f32, end: f32| if at + gap + size <= end { at + gap } else { at - gap - size };
    let area = screen.inset(4.0);
    r(place(mouse.x, w, area.right()), place(mouse.y, h, area.bottom()), w, h).shifted_into(area)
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
    fn small_areas_grow() {
        assert_eq!(at_least(r(100.0, 100.0, 300.0, 20.0), 64.0, S), r(100.0, 78.0, 300.0, 64.0));
        assert_eq!(at_least(r(0.0, 0.0, 10.0, 10.0), 64.0, S), r(0.0, 0.0, 64.0, 64.0));
        assert_eq!(at_least(r(5.0, 6.0, 80.0, 90.0), 64.0, S), r(5.0, 6.0, 80.0, 90.0));
    }

    #[test]
    fn beside_finds_the_free_side() {
        let at = |a: R| beside(a, S, 200.0, 400.0, 150.0, 10.0);
        // Right, then left, lined up with the lower edge.
        assert_eq!(at(r(100.0, 50.0, 800.0, 600.0)), (r(910.0, 250.0, 200.0, 400.0), false));
        assert_eq!(at(r(900.0, 50.0, 1000.0, 600.0)), (r(690.0, 250.0, 200.0, 400.0), false));
        // Short areas near the top push it down onto the screen.
        assert_eq!(at(r(100.0, 0.0, 800.0, 100.0)), (r(910.0, 0.0, 200.0, 400.0), false));
        // Full width: above or below, whichever has more room.
        assert_eq!(at(r(0.0, 300.0, 1920.0, 700.0)), (r(1720.0, 0.0, 200.0, 290.0), false));
        assert_eq!(at(r(0.0, 100.0, 1920.0, 300.0)), (r(1720.0, 410.0, 200.0, 400.0), false));
        assert_eq!(at(S), (r(1710.0, 680.0, 200.0, 400.0), true));
    }

    #[test]
    fn panel_leaves_the_picture_visible() {
        let at = |a: R| {
            let bar = toolbar(a, S, 798.0, 52.0);
            let b = panel(a, bar, S, 500.0, 220.0);
            assert!(S.contains_rect(b));
            assert!(b.right() <= bar.x || b.x >= bar.right() || b.bottom() <= bar.y || b.y >= bar.bottom());
            b
        };
        let free = |a: R| {
            let b = at(a);
            assert!(b.right() <= a.x || b.x >= a.right() || b.bottom() <= a.y || b.y >= a.bottom(), "{a:?} {b:?}");
            b
        };
        // Below the toolbar, else beside the picture, else on its other side.
        assert_eq!(free(r(800.0, 200.0, 300.0, 200.0)), r(700.0, 470.0, 500.0, 220.0));
        assert_eq!(free(r(100.0, 100.0, 900.0, 800.0)), r(1012.0, 100.0, 500.0, 220.0));
        assert_eq!(free(r(900.0, 100.0, 900.0, 800.0)), r(388.0, 100.0, 500.0, 220.0));
        assert_eq!(free(r(100.0, 300.0, 1720.0, 650.0)).bottom(), 288.0);
        // Above, where the toolbar is above.
        assert_eq!(free(r(800.0, 700.0, 300.0, 370.0)).bottom(), 630.0);
        for x in 0..10 {
            for y in 0..8 {
                free(r(x as f32 * 130.0, y as f32 * 80.0, 700.0, 480.0));
            }
        }
        at(S);
        at(r(20.0, 20.0, 1880.0, 1040.0));
    }

    #[test]
    fn loupe_never_covers_the_mouse() {
        assert_eq!(loupe(p(100.0, 100.0), S, 170.0, 160.0, 20.0), r(120.0, 120.0, 170.0, 160.0));
        assert_eq!(loupe(p(1900.0, 1000.0), S, 170.0, 160.0, 20.0), r(1710.0, 820.0, 170.0, 160.0));
        for x in 0..192 {
            for y in 0..108 {
                let q = p(x as f32 * 10.0, y as f32 * 10.0);
                let b = loupe(q, S, 170.0, 160.0, 20.0);
                assert!(S.contains_rect(b) && !b.contains(q), "{q:?} {b:?}");
            }
        }
    }

    #[test]
    fn stays_on_screen() {
        assert_eq!(toolbar(r(0.0, 0.0, 50.0, 50.0), S, 600.0, 60.0).x, 12.0);
        assert_eq!(toolbar(r(1900.0, 0.0, 20.0, 50.0), S, 600.0, 60.0).right(), 1908.0);
        assert_eq!(badge(r(100.0, 0.0, 50.0, 50.0), S, 80.0, 20.0).y, 6.0);
    }
}
