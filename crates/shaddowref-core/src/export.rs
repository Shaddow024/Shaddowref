//! Pure math for PNG export: which world area to render and at what scale.

use crate::geometry::{Rect, Vec2};

/// What to render for an export.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExportFrame {
    /// World area to render (content bounds plus margin).
    pub world: Rect,
    /// Pixels per world unit (1.0 = native resolution).
    pub scale: f64,
    /// Output image width in pixels (at least 1, at most `max_px`).
    pub width: u32,
    /// Output image height in pixels (at least 1, at most `max_px`).
    pub height: u32,
}

impl ExportFrame {
    /// True if the image had to be scaled down to fit `max_px`.
    pub fn downscaled(&self) -> bool {
        self.scale < 1.0
    }
}

/// Grow `content` by `margin` on every side and render it at 1 px per world unit,
/// unless a side would exceed `max_px`: then scale down uniformly to fit.
pub fn export_frame(content: Rect, margin: f64, max_px: f64) -> ExportFrame {
    export_frame_at(content, margin, 1.0, max_px)
}

/// Like [`export_frame`], but at `scale` pixels per world unit (e.g. an image's native
/// resolution), still scaled down to fit `max_px`. A non-positive `scale` means 1.0.
pub fn export_frame_at(content: Rect, margin: f64, scale: f64, max_px: f64) -> ExportFrame {
    let margin = margin.max(0.0);
    let preferred = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let world = Rect {
        min: content.min - Vec2::new(margin, margin),
        max: content.max + Vec2::new(margin, margin),
    };
    let longest = world.width().max(world.height()) * preferred;
    let scale = if longest > max_px && longest > 0.0 {
        preferred * max_px / longest
    } else {
        preferred
    };
    let px = |len: f64| (len * scale).ceil().clamp(1.0, max_px.max(1.0)) as u32;
    ExportFrame {
        world,
        scale,
        width: px(world.width()),
        height: px(world.height()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::from_origin_size(Vec2::new(x, y), Vec2::new(w, h))
    }

    #[test]
    fn adds_margin_at_native_scale() {
        let f = export_frame(rect(10.0, -5.0, 100.0, 50.0), 20.0, 16384.0);
        assert_eq!(f.world, rect(-10.0, -25.0, 140.0, 90.0));
        assert_eq!(f.scale, 1.0);
        assert_eq!((f.width, f.height), (140, 90));
        assert!(!f.downscaled());
    }

    #[test]
    fn fractional_size_rounds_up() {
        let f = export_frame(rect(0.0, 0.0, 10.2, 5.5), 0.0, 16384.0);
        assert_eq!((f.width, f.height), (11, 6));
    }

    #[test]
    fn downscales_uniformly_to_fit_longest_side() {
        let f = export_frame(rect(0.0, 0.0, 40000.0, 10000.0), 0.0, 16384.0);
        assert!(f.downscaled());
        assert!((f.scale - 16384.0 / 40000.0).abs() < 1e-12);
        assert_eq!(f.width, 16384);
        assert_eq!(f.height, (10000.0 * f.scale).ceil() as u32);
    }

    #[test]
    fn tall_content_limits_by_height() {
        let f = export_frame(rect(0.0, 0.0, 100.0, 32768.0), 0.0, 16384.0);
        assert_eq!(f.scale, 0.5);
        assert_eq!((f.width, f.height), (50, 16384));
    }

    #[test]
    fn margin_counts_towards_limit() {
        let f = export_frame(rect(0.0, 0.0, 16384.0, 100.0), 20.0, 16384.0);
        assert!(f.downscaled());
        assert_eq!(f.width, 16384);
    }

    #[test]
    fn exactly_at_limit_is_not_scaled() {
        let f = export_frame(rect(0.0, 0.0, 16344.0, 10.0), 20.0, 16384.0);
        assert_eq!(f.scale, 1.0);
        assert_eq!(f.width, 16384);
    }

    #[test]
    fn empty_content_still_gives_a_pixel() {
        let f = export_frame(rect(5.0, 5.0, 0.0, 0.0), 0.0, 16384.0);
        assert_eq!((f.width, f.height), (1, 1));
    }

    #[test]
    fn custom_scale_renders_at_native_resolution() {
        // An image shown at 25% renders at 4 px per world unit.
        let f = export_frame_at(rect(0.0, 0.0, 100.0, 50.0), 0.0, 4.0, 16384.0);
        assert_eq!(f.scale, 4.0);
        assert_eq!((f.width, f.height), (400, 200));
    }

    #[test]
    fn custom_scale_still_fits_max_px() {
        let f = export_frame_at(rect(0.0, 0.0, 100.0, 50.0), 0.0, 4.0, 200.0);
        assert_eq!(f.scale, 2.0);
        assert_eq!((f.width, f.height), (200, 100));
    }

    #[test]
    fn invalid_custom_scale_means_native() {
        let f = export_frame_at(rect(0.0, 0.0, 10.0, 10.0), 0.0, f64::NAN, 16384.0);
        assert_eq!(f.scale, 1.0);
        let f = export_frame_at(rect(0.0, 0.0, 10.0, 10.0), 0.0, 0.0, 16384.0);
        assert_eq!(f.scale, 1.0);
    }
}
