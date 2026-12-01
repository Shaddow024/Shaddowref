//! Canvas camera: maps world coordinates to screen (widget) coordinates.
//!
//! `screen = (world - pan) * zoom`, where `pan` is the world point shown at the
//! screen origin (top-left of the widget).

use crate::geometry::{Rect, Vec2};

pub const MIN_ZOOM: f64 = 0.01;
pub const MAX_ZOOM: f64 = 100.0;
/// Fitting a selection without images (notes, frames, arrows) never zooms in past this:
/// text is meant to be read at its own size, not blown up to fill the window.
pub const TEXT_FIT_MAX_ZOOM: f64 = 1.0;

/// The zoom cap for fitting `ids` into view: none if they include an image (directly or as
/// a member of a selected frame), else [`TEXT_FIT_MAX_ZOOM`].
pub fn fit_zoom_cap(board: &crate::board::Board, ids: &[crate::board::ItemId]) -> f64 {
    let (targets, _) = crate::shapes::drag_targets(board, ids);
    let has_image = targets
        .iter()
        .filter_map(|id| board.item(*id))
        .any(|it| it.as_image().is_some());
    if has_image {
        MAX_ZOOM
    } else {
        TEXT_FIT_MAX_ZOOM
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pan: Vec2,
    zoom: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 1.0,
        }
    }
}

impl Camera {
    /// Zoom is clamped to `MIN_ZOOM..=MAX_ZOOM`; a non-finite pan or zoom falls back to the default camera.
    pub fn new(pan: Vec2, zoom: f64) -> Camera {
        if !(pan.x.is_finite() && pan.y.is_finite() && zoom.is_finite()) {
            return Camera::default();
        }
        Camera {
            pan,
            zoom: zoom.clamp(MIN_ZOOM, MAX_ZOOM),
        }
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    pub fn pan(&self) -> Vec2 {
        self.pan
    }

    pub fn world_to_screen(&self, world: Vec2) -> Vec2 {
        (world - self.pan) * self.zoom
    }

    pub fn screen_to_world(&self, screen: Vec2) -> Vec2 {
        screen / self.zoom + self.pan
    }

    /// Multiply zoom by `factor`, keeping the world point under `screen_anchor` fixed.
    pub fn zoom_at(&mut self, screen_anchor: Vec2, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let anchor_world = self.screen_to_world(screen_anchor);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan = anchor_world - screen_anchor / self.zoom;
    }

    /// Move the view so that content follows a pointer that moved by `screen_delta`.
    pub fn pan_by(&mut self, screen_delta: Vec2) {
        self.pan -= screen_delta / self.zoom;
    }

    /// Fit `rect` into a viewport of `viewport` pixels with `margin` pixels on each side, centered.
    pub fn frame(&mut self, rect: Rect, viewport: Vec2, margin: f64) {
        self.frame_capped(rect, viewport, margin, MAX_ZOOM);
    }

    /// Like [`Camera::frame`], but never zooms in past `max_zoom` (small things are centred
    /// at that zoom instead of filling the view).
    pub fn frame_capped(&mut self, rect: Rect, viewport: Vec2, margin: f64, max_zoom: f64) {
        let avail_w = (viewport.x - 2.0 * margin).max(1.0);
        let avail_h = (viewport.y - 2.0 * margin).max(1.0);
        let (w, h) = (rect.width(), rect.height());
        let zoom = match (w > 0.0, h > 0.0) {
            (true, true) => (avail_w / w).min(avail_h / h),
            (true, false) => avail_w / w,
            (false, true) => avail_h / h,
            (false, false) => 1.0,
        };
        let max_zoom = if max_zoom.is_finite() {
            max_zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            MAX_ZOOM
        };
        self.zoom = zoom.clamp(MIN_ZOOM, max_zoom);
        self.pan = rect.center() - viewport / (2.0 * self.zoom);
    }

    /// The world-space rectangle currently visible in a viewport of `viewport` pixels.
    pub fn visible_world_rect(&self, viewport: Vec2) -> Rect {
        Rect::from_origin_size(self.pan, viewport / self.zoom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn approx(a: Vec2, b: Vec2) {
        assert!(
            (a.x - b.x).abs() < EPS && (a.y - b.y).abs() < EPS,
            "expected {b:?}, got {a:?}"
        );
    }

    fn cam(pan: Vec2, zoom: f64) -> Camera {
        Camera { pan, zoom }
    }

    #[test]
    fn new_keeps_valid_values() {
        let c = Camera::new(Vec2::new(-3.5, 12.25), 2.5);
        assert_eq!((c.pan(), c.zoom()), (Vec2::new(-3.5, 12.25), 2.5));
    }

    #[test]
    fn new_clamps_zoom() {
        assert_eq!(Camera::new(Vec2::ZERO, 1e9).zoom(), MAX_ZOOM);
        assert_eq!(Camera::new(Vec2::ZERO, 1e-9).zoom(), MIN_ZOOM);
        assert_eq!(Camera::new(Vec2::ZERO, -4.0).zoom(), MIN_ZOOM);
        assert_eq!(
            Camera::new(Vec2::new(1.0, 2.0), 0.0).pan(),
            Vec2::new(1.0, 2.0)
        );
    }

    #[test]
    fn new_with_non_finite_values_is_default() {
        let bad = [
            (Vec2::new(f64::NAN, 0.0), 1.0),
            (Vec2::new(0.0, f64::INFINITY), 1.0),
            (Vec2::new(1.0, 1.0), f64::NAN),
            (Vec2::new(1.0, 1.0), f64::INFINITY),
            (Vec2::new(1.0, 1.0), f64::NEG_INFINITY),
        ];
        for (pan, zoom) in bad {
            assert_eq!(Camera::new(pan, zoom), Camera::default(), "{pan:?} {zoom}");
        }
    }

    #[test]
    fn default_is_identity() {
        let c = Camera::default();
        approx(
            c.world_to_screen(Vec2::new(12.0, -3.0)),
            Vec2::new(12.0, -3.0),
        );
        assert_eq!(c.zoom(), 1.0);
    }

    #[test]
    fn world_screen_roundtrip() {
        let c = cam(Vec2::new(-130.5, 42.0), 2.75);
        let w = Vec2::new(17.0, -260.25);
        approx(c.screen_to_world(c.world_to_screen(w)), w);
    }

    #[test]
    fn world_to_screen_applies_pan_then_zoom() {
        let c = cam(Vec2::new(100.0, 50.0), 2.0);
        approx(
            c.world_to_screen(Vec2::new(110.0, 60.0)),
            Vec2::new(20.0, 20.0),
        );
    }

    #[test]
    fn zoom_at_keeps_anchor_fixed() {
        let mut c = cam(Vec2::new(33.0, -12.0), 1.3);
        let anchor = Vec2::new(400.0, 250.0);
        let world_before = c.screen_to_world(anchor);
        c.zoom_at(anchor, 1.15);
        approx(c.world_to_screen(world_before), anchor);
        assert!((c.zoom() - 1.3 * 1.15).abs() < EPS);
    }

    #[test]
    fn zoom_is_clamped_and_anchor_stays_fixed_at_limit() {
        let mut c = Camera::default();
        let anchor = Vec2::new(100.0, 100.0);
        let world_before = c.screen_to_world(anchor);
        c.zoom_at(anchor, 1e9);
        assert_eq!(c.zoom(), MAX_ZOOM);
        approx(c.world_to_screen(world_before), anchor);
        c.zoom_at(anchor, 1e-12);
        assert_eq!(c.zoom(), MIN_ZOOM);
        approx(c.world_to_screen(world_before), anchor);
    }

    #[test]
    fn zoom_at_ignores_invalid_factors() {
        let mut c = cam(Vec2::new(5.0, 5.0), 2.0);
        let before = c;
        for f in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            c.zoom_at(Vec2::new(10.0, 10.0), f);
            assert_eq!(c, before, "factor {f} should be ignored");
        }
    }

    #[test]
    fn pan_by_moves_content_with_pointer_at_any_zoom() {
        let mut c = cam(Vec2::new(7.0, 9.0), 3.0);
        let p = Vec2::new(50.0, 60.0);
        let world = c.screen_to_world(p);
        c.pan_by(Vec2::new(15.0, -20.0));
        approx(c.world_to_screen(world), Vec2::new(65.0, 40.0));
    }

    #[test]
    fn frame_wide_rect_fits_width_and_centers() {
        let mut c = Camera::default();
        let rect = Rect::from_origin_size(Vec2::new(1000.0, 1000.0), Vec2::new(400.0, 100.0));
        let viewport = Vec2::new(800.0, 600.0);
        c.frame(rect, viewport, 0.0);
        assert!((c.zoom() - 2.0).abs() < EPS);
        approx(c.world_to_screen(rect.center()), viewport / 2.0);
    }

    #[test]
    fn frame_tall_rect_fits_height_with_margin() {
        let mut c = Camera::default();
        let rect = Rect::from_origin_size(Vec2::new(-50.0, -50.0), Vec2::new(100.0, 1000.0));
        let viewport = Vec2::new(800.0, 600.0);
        c.frame(rect, viewport, 50.0);
        // (600 - 2*50) / 1000
        assert!((c.zoom() - 0.5).abs() < EPS);
        approx(c.world_to_screen(rect.center()), viewport / 2.0);
    }

    #[test]
    fn frame_degenerate_rect_centers_at_zoom_one() {
        let mut c = cam(Vec2::new(3.0, 3.0), 4.0);
        let rect = Rect::from_origin_size(Vec2::new(10.0, 20.0), Vec2::ZERO);
        let viewport = Vec2::new(800.0, 600.0);
        c.frame(rect, viewport, 20.0);
        assert_eq!(c.zoom(), 1.0);
        approx(c.world_to_screen(rect.center()), viewport / 2.0);
    }

    #[test]
    fn frame_capped_never_zooms_in_past_the_cap() {
        let mut c = Camera::default();
        // A small note: fitting it would zoom to 4x; capped at 1x it stays centred.
        let rect = Rect::from_origin_size(Vec2::new(10.0, 10.0), Vec2::new(200.0, 50.0));
        let viewport = Vec2::new(800.0, 600.0);
        c.frame_capped(rect, viewport, 0.0, 1.0);
        assert_eq!(c.zoom(), 1.0);
        approx(c.world_to_screen(rect.center()), viewport / 2.0);
        // Something large still zooms out to fit.
        let big = Rect::from_origin_size(Vec2::ZERO, Vec2::new(4000.0, 3000.0));
        c.frame_capped(big, viewport, 0.0, 1.0);
        assert!((c.zoom() - 0.2).abs() < EPS);
    }

    #[test]
    fn fitting_text_is_capped_but_images_are_not() {
        use crate::board::{AssetId, Board, Command, Item, ItemId};
        let mut board = Board::default();
        let note = Item::note(ItemId(1), Vec2::ZERO, "hi", Vec2::new(200.0, 40.0));
        let img = Item::image(
            ItemId(2),
            AssetId::from_bytes(b"i"),
            Vec2::ZERO,
            Vec2::new(20.0, 20.0),
        );
        let frame = Item::frame(
            ItemId(3),
            Rect::from_origin_size(Vec2::new(500.0, 0.0), Vec2::new(300.0, 300.0)),
            "f",
        );
        board
            .apply(Command::Insert(vec![(0, note), (1, img), (2, frame)]))
            .unwrap();
        assert_eq!(fit_zoom_cap(&board, &[ItemId(1)]), TEXT_FIT_MAX_ZOOM);
        assert_eq!(fit_zoom_cap(&board, &[ItemId(3)]), TEXT_FIT_MAX_ZOOM);
        assert_eq!(fit_zoom_cap(&board, &[ItemId(1), ItemId(2)]), MAX_ZOOM);
        assert_eq!(fit_zoom_cap(&board, &[]), TEXT_FIT_MAX_ZOOM);
    }

    #[test]
    fn frame_with_tiny_viewport_stays_valid() {
        let mut c = Camera::default();
        let rect = Rect::from_origin_size(Vec2::ZERO, Vec2::new(100.0, 100.0));
        c.frame(rect, Vec2::new(10.0, 10.0), 50.0);
        assert!(c.zoom().is_finite() && c.zoom() >= MIN_ZOOM);
        approx(c.world_to_screen(rect.center()), Vec2::new(5.0, 5.0));
    }

    #[test]
    fn visible_world_rect_matches_corners() {
        let c = cam(Vec2::new(100.0, 200.0), 2.0);
        let r = c.visible_world_rect(Vec2::new(800.0, 600.0));
        approx(r.min, Vec2::new(100.0, 200.0));
        approx(r.max, Vec2::new(500.0, 500.0));
    }
}
