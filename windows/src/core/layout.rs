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
    fn stays_on_screen() {
        assert_eq!(toolbar(r(0.0, 0.0, 50.0, 50.0), S, 600.0, 60.0).x, 12.0);
        assert_eq!(toolbar(r(1900.0, 0.0, 20.0, 50.0), S, 600.0, 60.0).right(), 1908.0);
        assert_eq!(badge(r(100.0, 0.0, 50.0, 50.0), S, 80.0, 20.0).y, 6.0);
    }
}
