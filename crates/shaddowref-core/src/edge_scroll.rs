//! Edge auto-scroll while dragging: when the pointer is near (or past) the edge of the view,
//! the view scrolls that way so the dragged elements stay visible.
//!
//! All values are in screen pixels; the caller converts through the camera.

use crate::geometry::Vec2;

/// Width of the edge zone (pixels from the view's edge) that starts scrolling.
pub const ZONE_PX: f64 = 32.0;
/// Fastest scroll speed, reached at the edge and beyond it (pixels per second).
pub const MAX_SPEED_PX_PER_S: f64 = 1200.0;
/// Longest time step a single frame may scroll for (seconds), so a stalled frame clock
/// doesn't make the view jump.
pub const MAX_STEP_S: f64 = 0.05;

/// How fast the *view* should move (pixels per second; +x = towards the right edge, +y =
/// towards the bottom) for a pointer at `pointer` in a view of size `viewport`. Zero outside
/// the edge zones; grows linearly with how deep the pointer is in a zone (`zone` pixels wide)
/// and is capped at `max_speed` at the edge and outside the view.
pub fn velocity(pointer: Vec2, viewport: Vec2, zone: f64, max_speed: f64) -> Vec2 {
    let usable = [
        pointer.x, pointer.y, viewport.x, viewport.y, zone, max_speed,
    ]
    .iter()
    .all(|v| v.is_finite())
        && zone > 0.0
        && max_speed > 0.0
        && viewport.x > 0.0
        && viewport.y > 0.0;
    if !usable {
        return Vec2::ZERO;
    }
    let axis = |p: f64, size: f64| -> f64 {
        let depth = |d: f64| (d / zone).clamp(0.0, 1.0);
        let towards_start = depth(zone - p);
        let towards_end = depth(p - (size - zone));
        (towards_end - towards_start) * max_speed
    };
    Vec2::new(axis(pointer.x, viewport.x), axis(pointer.y, viewport.y))
}

/// How far (pixels) the view moves in one frame of `dt` seconds at `velocity`; `dt` is
/// capped at [`MAX_STEP_S`] and a negative or non-finite `dt` moves nothing.
pub fn step(velocity: Vec2, dt: f64) -> Vec2 {
    if !(dt.is_finite() && dt > 0.0) {
        return Vec2::ZERO;
    }
    velocity * dt.min(MAX_STEP_S)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Vec2 = Vec2::new(800.0, 600.0);

    fn v(x: f64, y: f64) -> Vec2 {
        velocity(Vec2::new(x, y), VIEW, 32.0, 1000.0)
    }

    #[test]
    fn still_in_the_middle() {
        assert_eq!(v(400.0, 300.0), Vec2::ZERO);
        assert_eq!(v(32.0, 568.0), Vec2::ZERO);
    }

    #[test]
    fn proportional_to_depth_in_the_zone() {
        assert_eq!(v(16.0, 300.0), Vec2::new(-500.0, 0.0));
        assert_eq!(v(400.0, 600.0 - 24.0), Vec2::new(0.0, 250.0));
        assert_eq!(v(800.0 - 8.0, 300.0), Vec2::new(750.0, 0.0));
    }

    #[test]
    fn capped_at_the_edge_and_outside() {
        assert_eq!(v(0.0, 300.0), Vec2::new(-1000.0, 0.0));
        assert_eq!(v(-500.0, 300.0), Vec2::new(-1000.0, 0.0));
        assert_eq!(v(2000.0, -40.0), Vec2::new(1000.0, -1000.0));
    }

    #[test]
    fn corners_scroll_diagonally() {
        assert_eq!(v(0.0, 600.0), Vec2::new(-1000.0, 1000.0));
    }

    #[test]
    fn degenerate_input_does_not_scroll() {
        assert_eq!(
            velocity(Vec2::new(0.0, 0.0), Vec2::ZERO, 32.0, 1000.0),
            Vec2::ZERO
        );
        assert_eq!(
            velocity(Vec2::new(f64::NAN, 0.0), VIEW, 32.0, 1000.0),
            Vec2::ZERO
        );
        assert_eq!(velocity(Vec2::new(0.0, 0.0), VIEW, 0.0, 1000.0), Vec2::ZERO);
    }

    #[test]
    fn tiny_view_with_overlapping_zones_balances_out() {
        // Both zones cover the middle of a 40 px wide view: equal depth cancels.
        let mid = velocity(Vec2::new(20.0, 20.0), Vec2::new(40.0, 40.0), 32.0, 1000.0);
        assert_eq!(mid, Vec2::ZERO);
    }

    #[test]
    fn step_is_capped_and_ignores_bad_dt() {
        let vel = Vec2::new(1000.0, -500.0);
        assert_eq!(step(vel, 0.01), Vec2::new(10.0, -5.0));
        assert_eq!(step(vel, 1.0), vel * MAX_STEP_S);
        assert_eq!(step(vel, -1.0), Vec2::ZERO);
        assert_eq!(step(vel, f64::NAN), Vec2::ZERO);
    }
}
