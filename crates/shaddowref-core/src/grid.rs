//! Background grid math: adaptive density, phase (where the first line falls on screen),
//! Ctrl-snapping of move drags, and the grid colour derived from the background.
//!
//! Grid points are at integer multiples of the grid step in world coordinates.

use crate::config::{Color, GridStyle};
use crate::geometry::Vec2;

/// Grid lines/dots closer than this on screen (pixels) are thinned out.
pub const MIN_SPACING_PX: f64 = 8.0;

/// The world step actually drawn at `zoom`: `size`, doubled until its on-screen spacing is
/// at least `min_px`. Zooming out therefore never floods the canvas. Returns `None` for an
/// unusable size or zoom.
pub fn adaptive_step(size: f64, zoom: f64, min_px: f64) -> Option<f64> {
    if !(size.is_finite() && size > 0.0 && zoom.is_finite() && zoom > 0.0) {
        return None;
    }
    let mut step = size;
    // Bounded: each iteration doubles; stop if something degenerate happens.
    for _ in 0..64 {
        if step * zoom >= min_px {
            return Some(step);
        }
        step *= 2.0;
    }
    None
}

/// Distance (world units, in `0..step`) from `pan` to the first grid line at or after it.
/// On screen, grid lines are at `phase(pan, step) * zoom + k * step * zoom`.
pub fn phase(pan: f64, step: f64) -> f64 {
    let p = (-pan).rem_euclid(step);
    // rem_euclid can return `step` itself through rounding.
    if p >= step { 0.0 } else { p }
}

/// Adjust a move `delta` so that `bounds_min + delta` lands on the nearest multiple of
/// `size` on both axes. An unusable `size` leaves `delta` unchanged.
pub fn snap_delta(bounds_min: Vec2, delta: Vec2, size: f64) -> Vec2 {
    if !(size.is_finite() && size > 0.0) {
        return delta;
    }
    let snap = |v: f64| (v / size).round() * size;
    let target = bounds_min + delta;
    Vec2::new(snap(target.x), snap(target.y)) - bounds_min
}

/// `p` moved to the nearest grid point (multiples of `size` on both axes), e.g. the side of
/// a frame being resized with Ctrl held. An unusable `size` leaves `p` unchanged.
pub fn snap_point(p: Vec2, size: f64) -> Vec2 {
    snap_delta(Vec2::ZERO, p, size)
}

/// The style drawn right now: the configured one, flipped by the runtime toggle
/// (`space g`). Toggling on a grid configured as `none` shows dots.
pub fn effective_style(configured: GridStyle, toggled: bool) -> GridStyle {
    match (configured, toggled) {
        (style, false) => style,
        (GridStyle::None, true) => GridStyle::Dots,
        (_, true) => GridStyle::None,
    }
}

/// A subtle grid colour for `background`: white on dark backgrounds, black on light ones,
/// at `alpha` (0..=1) opacity.
pub fn color_for(background: Color, alpha: f64) -> Color {
    let base = if crate::theme::relative_luminance(background) > 0.18 {
        Color::rgb(0, 0, 0)
    } else {
        Color::rgb(255, 255, 255)
    };
    crate::theme::with_alpha(base, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_point_rounds_to_the_grid() {
        assert_eq!(
            snap_point(Vec2::new(24.0, -26.0), 10.0),
            Vec2::new(20.0, -30.0)
        );
        assert_eq!(snap_point(Vec2::new(25.1, 0.0), 50.0), Vec2::new(50.0, 0.0));
        assert_eq!(snap_point(Vec2::new(3.3, 4.4), 0.0), Vec2::new(3.3, 4.4));
        assert_eq!(
            snap_point(Vec2::new(3.3, 4.4), f64::NAN),
            Vec2::new(3.3, 4.4)
        );
    }

    #[test]
    fn adaptive_step_keeps_size_when_spaced_enough() {
        assert_eq!(adaptive_step(50.0, 1.0, 8.0), Some(50.0));
        assert_eq!(adaptive_step(50.0, 0.16, 8.0), Some(50.0)); // exactly 8 px
    }

    #[test]
    fn adaptive_step_doubles_when_zoomed_out() {
        // 50 * 0.1 = 5 px -> 100 * 0.1 = 10 px.
        assert_eq!(adaptive_step(50.0, 0.1, 8.0), Some(100.0));
        // At the minimum zoom, still terminates with a coarse step.
        let s = adaptive_step(4.0, 0.01, 8.0).unwrap();
        assert!(s * 0.01 >= 8.0 && s * 0.01 < 16.0, "{s}");
    }

    #[test]
    fn adaptive_step_rejects_bad_input() {
        for (size, zoom) in [(0.0, 1.0), (-5.0, 1.0), (f64::NAN, 1.0), (50.0, 0.0)] {
            assert_eq!(adaptive_step(size, zoom, 8.0), None, "{size} {zoom}");
        }
        assert_eq!(adaptive_step(50.0, f64::INFINITY, 8.0), None);
    }

    #[test]
    fn phase_is_distance_to_next_line() {
        assert_eq!(phase(0.0, 50.0), 0.0);
        assert_eq!(phase(10.0, 50.0), 40.0);
        assert_eq!(phase(-10.0, 50.0), 10.0);
        assert_eq!(phase(100.0, 50.0), 0.0);
        assert_eq!(phase(-120.0, 50.0), 20.0);
        let p = phase(1e-17, 50.0);
        assert!((0.0..50.0).contains(&p), "{p}");
    }

    #[test]
    fn snap_delta_aligns_bounds_min() {
        let min = Vec2::new(13.0, -7.0);
        let d = snap_delta(min, Vec2::new(30.0, 20.0), 50.0);
        // 13 + 30 = 43 -> 50; -7 + 20 = 13 -> 0.
        assert_eq!(d, Vec2::new(37.0, 7.0));
        assert_eq!(min + d, Vec2::new(50.0, 0.0));
    }

    #[test]
    fn snap_delta_handles_negative_targets() {
        let min = Vec2::new(0.0, 0.0);
        assert_eq!(
            snap_delta(min, Vec2::new(-74.0, -76.0), 50.0),
            Vec2::new(-50.0, -100.0)
        );
    }

    #[test]
    fn snap_delta_ignores_bad_size() {
        let d = Vec2::new(3.0, 4.0);
        assert_eq!(snap_delta(Vec2::new(1.0, 1.0), d, 0.0), d);
        assert_eq!(snap_delta(Vec2::new(1.0, 1.0), d, f64::NAN), d);
    }

    #[test]
    fn effective_style_toggles() {
        use GridStyle::*;
        assert_eq!(effective_style(Dots, false), Dots);
        assert_eq!(effective_style(Lines, false), Lines);
        assert_eq!(effective_style(None, false), None);
        assert_eq!(effective_style(Dots, true), None);
        assert_eq!(effective_style(Lines, true), None);
        assert_eq!(effective_style(None, true), Dots);
    }

    #[test]
    fn color_contrasts_with_background() {
        let dark = color_for(Color::rgb(0x1e, 0x1e, 0x1e), 0.1);
        assert_eq!((dark.r, dark.g, dark.b, dark.a), (255, 255, 255, 26));
        let light = color_for(Color::rgb(0xf0, 0xf0, 0xf0), 0.1);
        assert_eq!((light.r, light.g, light.b), (0, 0, 0));
    }
}
