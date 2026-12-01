//! Pure geometry for cropping: mapping between source-normalized coordinates and the board,
//! applying/removing a crop while keeping the visible region in place, and the crop frame
//! drag/hit-test logic used by the interactive crop tool.
//!
//! An item's source point `u` (normalized, 0..1 over the *uncropped* source) lands on the
//! board at `center + R·F·((u − crop_center) ⊙ size·scale)`, where `F` flips and `R` turns
//! clockwise by `quarter_turns` (see `canvas::render::draw_image`). `R·F` is a signed axis
//! permutation, so axis-aligned rects map to axis-aligned rects.

use crate::board::{ImageData, Item};
use crate::geometry::{Rect, Vec2};

/// Crops this close to the unit square (per side) count as "no crop".
const FULL_EPSILON: f64 = 1e-9;

/// The unit square: the whole source image.
/// The image data of `item`. The mapping functions in this module are only meaningful for
/// images; calling them with another kind of item is a programming error.
fn img(item: &Item) -> &ImageData {
    item.as_image()
        .expect("crop math is only used with image items")
}

pub fn unit_rect() -> Rect {
    Rect::from_origin_size(Vec2::ZERO, Vec2::new(1.0, 1.0))
}

/// Rect spanning two arbitrary points.
fn span(a: Vec2, b: Vec2) -> Rect {
    Rect::from_origin_size(a, b - a)
}

/// `R·F·v`: flip, then turn clockwise (screen space, y down).
fn orient(item: &Item, v: Vec2) -> Vec2 {
    let look = &img(item).look;
    let f = Vec2::new(
        if look.flip_h { -v.x } else { v.x },
        if look.flip_v { -v.y } else { v.y },
    );
    match look.quarter_turns % 4 {
        0 => f,
        1 => Vec2::new(-f.y, f.x),
        2 => Vec2::new(-f.x, -f.y),
        _ => Vec2::new(f.y, -f.x),
    }
}

/// `(R·F)⁻¹·v`: turn back counter-clockwise, then flip.
fn unorient(item: &Item, v: Vec2) -> Vec2 {
    let look = &img(item).look;
    let r = match look.quarter_turns % 4 {
        0 => v,
        1 => Vec2::new(v.y, -v.x),
        2 => Vec2::new(-v.x, -v.y),
        _ => Vec2::new(-v.y, v.x),
    };
    Vec2::new(
        if look.flip_h { -r.x } else { r.x },
        if look.flip_v { -r.y } else { r.y },
    )
}

/// Source pixel size at the item's scale (the full, uncropped image).
fn scaled_source(item: &Item) -> Vec2 {
    img(item).size * img(item).scale
}

/// Board position of source-normalized point `u`.
pub fn source_to_world(item: &Item, u: Vec2) -> Vec2 {
    let s = scaled_source(item);
    let d = u - img(item).look.crop_or_full().center();
    item.bounds().center() + orient(item, Vec2::new(d.x * s.x, d.y * s.y))
}

/// Source-normalized coordinates of board point `w` (inverse of [`source_to_world`]).
pub fn world_to_source(item: &Item, w: Vec2) -> Vec2 {
    let s = scaled_source(item);
    let d = unorient(item, w - item.bounds().center());
    img(item).look.crop_or_full().center() + Vec2::new(d.x / s.x, d.y / s.y)
}

/// Board rect covered by source-normalized rect `r`.
pub fn source_rect_to_world(item: &Item, r: &Rect) -> Rect {
    span(source_to_world(item, r.min), source_to_world(item, r.max))
}

/// Source-normalized rect of board rect `r`.
pub fn world_rect_to_source(item: &Item, r: &Rect) -> Rect {
    span(world_to_source(item, r.min), world_to_source(item, r.max))
}

/// Where the whole (uncropped) image lies on the board, with the visible crop in place.
pub fn full_world_rect(item: &Item) -> Rect {
    source_rect_to_world(item, &unit_rect())
}

/// Whether `r` covers the whole unit square (within a tiny tolerance).
pub fn is_full(r: &Rect) -> bool {
    r.min.x <= FULL_EPSILON
        && r.min.y <= FULL_EPSILON
        && r.max.x >= 1.0 - FULL_EPSILON
        && r.max.y >= 1.0 - FULL_EPSILON
}

/// Whether two crops are the same within a tiny tolerance.
pub fn same_crop(a: &Rect, b: &Rect) -> bool {
    let close = |x: f64, y: f64| (x - y).abs() <= FULL_EPSILON;
    close(a.min.x, b.min.x)
        && close(a.min.y, b.min.y)
        && close(a.max.x, b.max.x)
        && close(a.max.y, b.max.y)
}

/// The item cropped to source-normalized `crop` (clamped to the unit square), positioned so
/// the kept region stays exactly where it is on the board. A crop covering the whole image
/// becomes `None`; an empty crop leaves the item unchanged.
/// Non-image items are returned unchanged.
pub fn with_crop(item: &Item, crop: &Rect) -> Item {
    let clamp = |v: f64| v.clamp(0.0, 1.0);
    let crop = Rect {
        min: Vec2::new(clamp(crop.min.x), clamp(crop.min.y)),
        max: Vec2::new(clamp(crop.max.x), clamp(crop.max.y)),
    };
    let finite = [crop.min.x, crop.min.y, crop.max.x, crop.max.y]
        .iter()
        .all(|v| v.is_finite());
    if item.as_image().is_none() || !finite || crop.width() <= 0.0 || crop.height() <= 0.0 {
        return item.clone();
    }
    let kept = source_rect_to_world(item, &crop);
    let mut out = item.clone();
    if let Some(img) = out.as_image_mut() {
        img.look.crop = (!is_full(&crop)).then_some(crop);
    }
    out.position = kept.min;
    out
}

/// The item without its crop, positioned so the previously visible region stays in place.
pub fn uncropped(item: &Item) -> Item {
    with_crop(item, &unit_rect())
}

/// What a press on the crop frame grabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropHandle {
    /// Inside the frame: move it.
    Move,
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl CropHandle {
    /// The eight resize handles.
    pub const RESIZE: [CropHandle; 8] = [
        CropHandle::TopLeft,
        CropHandle::TopRight,
        CropHandle::BottomLeft,
        CropHandle::BottomRight,
        CropHandle::Top,
        CropHandle::Bottom,
        CropHandle::Left,
        CropHandle::Right,
    ];

    /// Which sides this handle moves: (left, top, right, bottom).
    fn sides(self) -> (bool, bool, bool, bool) {
        use CropHandle::*;
        match self {
            Move => (true, true, true, true),
            Top => (false, true, false, false),
            Bottom => (false, false, false, true),
            Left => (true, false, false, false),
            Right => (false, false, true, false),
            TopLeft => (true, true, false, false),
            TopRight => (false, true, true, false),
            BottomLeft => (true, false, false, true),
            BottomRight => (false, false, true, true),
        }
    }

    /// Where the handle sits on `frame` (`Move`: the center).
    pub fn position(self, frame: &Rect) -> Vec2 {
        let (l, t, r, b) = self.sides();
        let x = if l == r {
            frame.center().x
        } else if l {
            frame.min.x
        } else {
            frame.max.x
        };
        let y = if t == b {
            frame.center().y
        } else if t {
            frame.min.y
        } else {
            frame.max.y
        };
        Vec2::new(x, y)
    }

    /// CSS cursor name for hovering this handle.
    pub fn cursor(self) -> &'static str {
        use CropHandle::*;
        match self {
            Move => "move",
            Top | Bottom => "ns-resize",
            Left | Right => "ew-resize",
            TopLeft | BottomRight => "nwse-resize",
            TopRight | BottomLeft => "nesw-resize",
        }
    }
}

/// The handle of `frame` under `p` (same space, e.g. screen): corners within `radius` first,
/// then edges within `radius` of the edge line, then `Move` strictly inside the frame.
pub fn handle_at(frame: &Rect, p: Vec2, radius: f64) -> Option<CropHandle> {
    use CropHandle::*;
    let corner = [TopLeft, TopRight, BottomLeft, BottomRight]
        .into_iter()
        .map(|h| (h, (h.position(frame) - p).length()))
        .filter(|(_, d)| *d <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((h, _)) = corner {
        return Some(h);
    }
    let in_x = p.x >= frame.min.x - radius && p.x <= frame.max.x + radius;
    let in_y = p.y >= frame.min.y - radius && p.y <= frame.max.y + radius;
    let edges = [
        (Top, (p.y - frame.min.y).abs(), in_x),
        (Bottom, (p.y - frame.max.y).abs(), in_x),
        (Left, (p.x - frame.min.x).abs(), in_y),
        (Right, (p.x - frame.max.x).abs(), in_y),
    ];
    let edge = edges
        .into_iter()
        .filter(|(_, d, along)| *along && *d <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((h, _, _)) = edge {
        return Some(h);
    }
    frame.contains(p).then_some(Move)
}

/// The frame after dragging `handle` of `start` by `delta`, kept inside `bounds` and at
/// least `min_size` wide/high (capped at the bounds' size). `Move` translates the frame
/// without resizing it.
pub fn drag_frame(
    start: &Rect,
    bounds: &Rect,
    handle: CropHandle,
    delta: Vec2,
    min_size: f64,
) -> Rect {
    let min_w = min_size.max(0.0).min(bounds.width());
    let min_h = min_size.max(0.0).min(bounds.height());
    if handle == CropHandle::Move {
        let size = Vec2::new(
            start.width().min(bounds.width()),
            start.height().min(bounds.height()),
        );
        let x = (start.min.x + delta.x).clamp(bounds.min.x, bounds.max.x - size.x);
        let y = (start.min.y + delta.y).clamp(bounds.min.y, bounds.max.y - size.y);
        return Rect::from_origin_size(Vec2::new(x, y), size);
    }
    let (l, t, r, b) = handle.sides();
    let mut out = Rect {
        min: Vec2::new(start.min.x.max(bounds.min.x), start.min.y.max(bounds.min.y)),
        max: Vec2::new(start.max.x.min(bounds.max.x), start.max.y.min(bounds.max.y)),
    };
    if l {
        out.min.x =
            (start.min.x + delta.x).clamp(bounds.min.x, (out.max.x - min_w).max(bounds.min.x));
    }
    if r {
        out.max.x =
            (start.max.x + delta.x).clamp((out.min.x + min_w).min(bounds.max.x), bounds.max.x);
    }
    if t {
        out.min.y =
            (start.min.y + delta.y).clamp(bounds.min.y, (out.max.y - min_h).max(bounds.min.y));
    }
    if b {
        out.max.y =
            (start.max.y + delta.y).clamp((out.min.y + min_h).min(bounds.max.y), bounds.max.y);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{AssetId, ItemId, Look};
    #[allow(unused_imports)]
    use crate::board::{ImageData, ItemKind, TestImage};

    fn item(turns: u8, flip_h: bool, flip_v: bool, crop: Option<Rect>) -> Item {
        Item {
            id: ItemId(1),
            position: Vec2::new(13.0, -7.5),
            frame: None,
            kind: ItemKind::Image(ImageData {
                asset: AssetId::from_bytes(b"a"),
                size: Vec2::new(200.0, 100.0),
                scale: 1.5,
                look: Look {
                    quarter_turns: turns,
                    flip_h,
                    flip_v,
                    crop,
                    grayscale: false,
                },
                name: None,
                added: None,
            }),
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect {
            min: Vec2::new(x0, y0),
            max: Vec2::new(x1, y1),
        }
    }

    /// All 8 rotation × flip combinations (flip_v is redundant with turns+flip_h but tested too).
    fn combos() -> Vec<(u8, bool, bool)> {
        let mut v = Vec::new();
        for t in 0..4 {
            for fh in [false, true] {
                for fv in [false, true] {
                    v.push((t, fh, fv));
                }
            }
        }
        v
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn vclose(a: Vec2, b: Vec2) -> bool {
        close(a.x, b.x) && close(a.y, b.y)
    }

    fn rclose(a: &Rect, b: &Rect) -> bool {
        vclose(a.min, b.min) && vclose(a.max, b.max)
    }

    #[test]
    fn visible_crop_maps_to_item_bounds() {
        let crop = rect(0.1, 0.2, 0.7, 0.9);
        for (t, fh, fv) in combos() {
            for c in [None, Some(crop)] {
                let it = item(t, fh, fv, c);
                let w = source_rect_to_world(&it, &it.im().look.crop_or_full());
                assert!(rclose(&w, &it.bounds()), "{t} {fh} {fv} {c:?}: {w:?}");
            }
        }
    }

    #[test]
    fn known_corner_positions() {
        // 200x100 at scale 1.5 → 300x150, position (13, -7.5).
        let p = Vec2::new(13.0, -7.5);
        // No turn: source top-left is the top-left.
        assert!(vclose(
            source_to_world(&item(0, false, false, None), Vec2::ZERO),
            p
        ));
        // Flipped horizontally: source top-left is the top-right.
        assert!(vclose(
            source_to_world(&item(0, true, false, None), Vec2::ZERO),
            p + Vec2::new(300.0, 0.0)
        ));
        // One clockwise turn (display 150x300): source top-left goes to the top-right.
        assert!(vclose(
            source_to_world(&item(1, false, false, None), Vec2::ZERO),
            p + Vec2::new(150.0, 0.0)
        ));
        // Three turns: source top-left goes to the bottom-left.
        assert!(vclose(
            source_to_world(&item(3, false, false, None), Vec2::ZERO),
            p + Vec2::new(0.0, 300.0)
        ));
        // Half turn: bottom-right.
        assert!(vclose(
            source_to_world(&item(2, false, false, None), Vec2::ZERO),
            p + Vec2::new(300.0, 150.0)
        ));
    }

    #[test]
    fn world_source_round_trips_for_all_orientations() {
        let pts = [
            Vec2::new(0.0, 0.0),
            Vec2::new(0.3, 0.8),
            Vec2::new(1.0, 0.25),
        ];
        for (t, fh, fv) in combos() {
            for c in [None, Some(rect(0.1, 0.2, 0.7, 0.9))] {
                let it = item(t, fh, fv, c);
                for u in pts {
                    let back = world_to_source(&it, source_to_world(&it, u));
                    assert!(vclose(back, u), "{t} {fh} {fv}: {u:?} -> {back:?}");
                }
                let w = rect(20.0, 0.0, 90.0, 60.0);
                let back = source_rect_to_world(&it, &world_rect_to_source(&it, &w));
                assert!(rclose(&back, &w), "{t} {fh} {fv}: {back:?}");
            }
        }
    }

    #[test]
    fn full_rect_contains_crop_and_has_rotated_size() {
        for (t, fh, fv) in combos() {
            let it = item(t, fh, fv, Some(rect(0.25, 0.5, 0.75, 1.0)));
            let full = full_world_rect(&it);
            let expect = if t % 2 == 1 {
                Vec2::new(150.0, 300.0)
            } else {
                Vec2::new(300.0, 150.0)
            };
            assert!(vclose(full.size(), expect));
            let b = it.bounds();
            assert!(full.contains(b.min) && full.contains(b.max));
        }
    }

    #[test]
    fn apply_keeps_region_in_place_and_reset_restores() {
        let new_crop = rect(0.1, 0.3, 0.6, 0.95);
        for (t, fh, fv) in combos() {
            let orig = item(t, fh, fv, None);
            let region = source_rect_to_world(&orig, &new_crop);
            let cropped = with_crop(&orig, &new_crop);
            assert_eq!(cropped.im().look.crop, Some(new_crop));
            assert!(cropped.im().look.is_valid());
            assert!(rclose(&cropped.bounds(), &region), "{t} {fh} {fv}");
            // Same mapping before and after: the pixels did not move.
            let u = Vec2::new(0.4, 0.5);
            assert!(vclose(
                source_to_world(&cropped, u),
                source_to_world(&orig, u)
            ));

            let reset = uncropped(&cropped);
            assert_eq!(reset.im().look.crop, None);
            assert!(vclose(reset.position, orig.position), "{t} {fh} {fv}");
            assert_eq!(reset.im().size, orig.im().size);
            assert_eq!(reset.im().scale, orig.im().scale);
        }
    }

    #[test]
    fn recrop_of_cropped_item_keeps_region() {
        for (t, fh, fv) in combos() {
            let it = item(t, fh, fv, Some(rect(0.2, 0.2, 0.8, 0.8)));
            let new_crop = rect(0.0, 0.5, 0.5, 1.0);
            let region = source_rect_to_world(&it, &new_crop);
            let out = with_crop(&it, &new_crop);
            assert!(rclose(&out.bounds(), &region));
            assert!(rclose(&full_world_rect(&out), &full_world_rect(&it)));
        }
    }

    #[test]
    fn full_crop_becomes_none_and_bad_crop_is_ignored() {
        let it = item(1, true, false, Some(rect(0.2, 0.2, 0.8, 0.8)));
        let out = with_crop(&it, &rect(-1e-12, 0.0, 1.0 + 1e-12, 1.0));
        assert_eq!(out.im().look.crop, None);
        assert!(rclose(&out.bounds(), &full_world_rect(&it)));
        // Out-of-range crops are clamped to the image.
        let out = with_crop(&it, &rect(-0.5, 0.5, 0.5, 2.0));
        assert_eq!(out.im().look.crop, Some(rect(0.0, 0.5, 0.5, 1.0)));
        // Empty or non-finite crops change nothing.
        assert_eq!(with_crop(&it, &rect(0.5, 0.5, 0.5, 0.9)), it);
        assert_eq!(with_crop(&it, &rect(f64::NAN, 0.0, 1.0, 1.0)), it);
    }

    #[test]
    fn uncropped_without_crop_is_identity() {
        let it = item(2, false, true, None);
        assert_eq!(uncropped(&it), it);
    }

    #[test]
    fn crop_equality_helpers() {
        assert!(is_full(&unit_rect()));
        assert!(!is_full(&rect(0.0, 0.0, 0.99, 1.0)));
        assert!(same_crop(
            &rect(0.1, 0.2, 0.3, 0.4),
            &rect(0.1 + 1e-12, 0.2, 0.3, 0.4)
        ));
        assert!(!same_crop(
            &rect(0.1, 0.2, 0.3, 0.4),
            &rect(0.11, 0.2, 0.3, 0.4)
        ));
    }

    #[test]
    fn handle_hit_testing() {
        let f = rect(100.0, 100.0, 200.0, 160.0);
        assert_eq!(
            handle_at(&f, Vec2::new(102.0, 98.0), 8.0),
            Some(CropHandle::TopLeft)
        );
        assert_eq!(
            handle_at(&f, Vec2::new(200.0, 160.0), 8.0),
            Some(CropHandle::BottomRight)
        );
        assert_eq!(
            handle_at(&f, Vec2::new(150.0, 103.0), 8.0),
            Some(CropHandle::Top)
        );
        assert_eq!(
            handle_at(&f, Vec2::new(150.0, 165.0), 8.0),
            Some(CropHandle::Bottom)
        );
        assert_eq!(
            handle_at(&f, Vec2::new(95.0, 130.0), 8.0),
            Some(CropHandle::Left)
        );
        assert_eq!(
            handle_at(&f, Vec2::new(205.0, 130.0), 8.0),
            Some(CropHandle::Right)
        );
        assert_eq!(
            handle_at(&f, Vec2::new(150.0, 130.0), 8.0),
            Some(CropHandle::Move)
        );
        assert_eq!(handle_at(&f, Vec2::new(250.0, 130.0), 8.0), None);
        assert_eq!(handle_at(&f, Vec2::new(150.0, 50.0), 8.0), None);
        // Edges only count along their extent.
        assert_eq!(handle_at(&f, Vec2::new(300.0, 100.0), 8.0), None);
    }

    #[test]
    fn handle_positions() {
        let f = rect(0.0, 0.0, 10.0, 20.0);
        assert_eq!(CropHandle::Top.position(&f), Vec2::new(5.0, 0.0));
        assert_eq!(CropHandle::Right.position(&f), Vec2::new(10.0, 10.0));
        assert_eq!(CropHandle::BottomLeft.position(&f), Vec2::new(0.0, 20.0));
        assert_eq!(CropHandle::Move.position(&f), Vec2::new(5.0, 10.0));
    }

    #[test]
    fn drag_resizes_the_grabbed_sides() {
        let b = rect(0.0, 0.0, 100.0, 100.0);
        let f = rect(20.0, 20.0, 80.0, 80.0);
        let d = Vec2::new(5.0, -5.0);
        assert_eq!(
            drag_frame(&f, &b, CropHandle::TopLeft, d, 4.0),
            rect(25.0, 15.0, 80.0, 80.0)
        );
        assert_eq!(
            drag_frame(&f, &b, CropHandle::Right, d, 4.0),
            rect(20.0, 20.0, 85.0, 80.0)
        );
        assert_eq!(
            drag_frame(&f, &b, CropHandle::Bottom, d, 4.0),
            rect(20.0, 20.0, 80.0, 75.0)
        );
        assert_eq!(
            drag_frame(&f, &b, CropHandle::Move, d, 4.0),
            rect(25.0, 15.0, 85.0, 75.0)
        );
    }

    #[test]
    fn drag_clamps_to_bounds_and_min_size() {
        let b = rect(0.0, 0.0, 100.0, 100.0);
        let f = rect(20.0, 20.0, 80.0, 80.0);
        // Past the image edge.
        assert_eq!(
            drag_frame(&f, &b, CropHandle::TopLeft, Vec2::new(-50.0, -50.0), 4.0),
            rect(0.0, 0.0, 80.0, 80.0)
        );
        assert_eq!(
            drag_frame(
                &f,
                &b,
                CropHandle::BottomRight,
                Vec2::new(500.0, 500.0),
                4.0
            ),
            rect(20.0, 20.0, 100.0, 100.0)
        );
        // Past the opposite side: stops at the minimum size.
        assert_eq!(
            drag_frame(&f, &b, CropHandle::Left, Vec2::new(500.0, 0.0), 4.0),
            rect(76.0, 20.0, 80.0, 80.0)
        );
        assert_eq!(
            drag_frame(&f, &b, CropHandle::Top, Vec2::new(0.0, 500.0), 4.0),
            rect(20.0, 76.0, 80.0, 80.0)
        );
        // Moving stops at the edges without resizing.
        assert_eq!(
            drag_frame(&f, &b, CropHandle::Move, Vec2::new(-500.0, 500.0), 4.0),
            rect(0.0, 40.0, 60.0, 100.0)
        );
    }

    #[test]
    fn drag_min_size_larger_than_bounds_is_capped() {
        let b = rect(0.0, 0.0, 10.0, 10.0);
        let f = rect(0.0, 0.0, 10.0, 10.0);
        assert_eq!(
            drag_frame(&f, &b, CropHandle::Right, Vec2::new(-50.0, 0.0), 40.0),
            rect(0.0, 0.0, 10.0, 10.0)
        );
        // Min size against a side near the edge: never leaves the bounds.
        let f = rect(0.0, 0.0, 5.0, 5.0);
        let out = drag_frame(&f, &b, CropHandle::Left, Vec2::new(100.0, 0.0), 8.0);
        assert!(
            out.min.x >= 0.0 && out.width() >= 0.0 && out.max.x <= 10.0,
            "{out:?}"
        );
    }

    #[test]
    fn drag_frame_in_world_maps_to_valid_crop() {
        for (t, fh, fv) in combos() {
            let it = item(t, fh, fv, Some(rect(0.3, 0.3, 0.6, 0.6)));
            let full = full_world_rect(&it);
            let frame = drag_frame(
                &it.bounds(),
                &full,
                CropHandle::TopLeft,
                Vec2::new(-1e6, -1e6),
                8.0,
            );
            let crop = world_rect_to_source(&it, &frame);
            let out = with_crop(&it, &crop);
            assert!(out.im().look.is_valid(), "{t} {fh} {fv}: {crop:?}");
            assert!(rclose(&out.bounds(), &frame));
        }
    }
}
