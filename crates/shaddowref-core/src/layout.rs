//! Auto-arrange: shelf (row) packing of rectangles into a block of a given aspect ratio.
//!
//! Algorithm: sort the rectangles by height (descending, stable), then for a set of candidate
//! row widths fill rows left to right, starting a new row when the next rectangle would cross
//! the width. Rows are top-aligned; `gap` separates neighbours and rows. Each candidate layout
//! gets a [`score`] and the lowest wins (ties: the narrower candidate, so it is deterministic).

use crate::board::{Item, ItemKind};
use crate::geometry::Vec2;

/// How much a fully wasted bounding box costs, relative to the aspect error (see [`score`]).
const WASTE_WEIGHT: f64 = 1.0;
/// Geometric samples between the widest rectangle and a single row.
const WIDTH_SAMPLES: usize = 64;

/// Top-left positions (same order as `sizes`) of a packing whose bounding box starts at (0,0).
pub fn pack(sizes: &[Vec2], gap: f64, target_aspect: f64) -> Vec<Vec2> {
    pack_with_bounds(sizes, gap, target_aspect).0
}

/// Like [`pack`], also returning the size of the packed block's bounding box.
pub fn pack_with_bounds(sizes: &[Vec2], gap: f64, target_aspect: f64) -> (Vec<Vec2>, Vec2) {
    if sizes.is_empty() {
        return (Vec::new(), Vec2::ZERO);
    }
    let clean = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
    let sizes: Vec<Vec2> = sizes
        .iter()
        .map(|s| Vec2::new(clean(s.x), clean(s.y)))
        .collect();
    let gap = clean(gap);
    let target = if target_aspect.is_finite() && target_aspect > 0.0 {
        target_aspect.clamp(1e-6, 1e6)
    } else {
        1.0
    };

    let mut order: Vec<usize> = (0..sizes.len()).collect();
    // Stable sort: equal heights keep their input order.
    order.sort_by(|&a, &b| sizes[b].y.total_cmp(&sizes[a].y));

    let mut best: Option<(f64, Vec<Vec2>, Vec2)> = None;
    for width in candidate_widths(&sizes, &order, gap) {
        let (pos, bounds) = shelf(&sizes, &order, gap, width);
        let s = score(&sizes, bounds, target);
        if best.as_ref().is_none_or(|(b, _, _)| s < *b) {
            best = Some((s, pos, bounds));
        }
    }
    match best {
        Some((_, pos, bounds)) => (pos, bounds),
        None => (vec![Vec2::ZERO; sizes.len()], Vec2::ZERO),
    }
}

/// Score of a layout; lower is better:
///
/// `|ln(aspect / target)| + WASTE_WEIGHT * (1 - fill)`
///
/// where `aspect` is the bounding box's width/height and `fill` is the total rectangle area
/// divided by the bounding-box area (0..1). The log makes "twice too wide" and "twice too tall"
/// equally bad; the fill term breaks near-ties in favour of tighter packings.
fn score(sizes: &[Vec2], bounds: Vec2, target: f64) -> f64 {
    let tiny = f64::MIN_POSITIVE;
    let aspect_err = (bounds.x.max(tiny) / bounds.y.max(tiny) / target)
        .ln()
        .abs();
    let area: f64 = sizes.iter().map(|s| s.x * s.y).sum();
    let box_area = bounds.x * bounds.y;
    let fill = if box_area > 0.0 && box_area.is_finite() {
        (area / box_area).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let s = aspect_err + WASTE_WEIGHT * (1.0 - fill);
    if s.is_finite() { s } else { f64::MAX }
}

/// Row widths to try, ascending and deduplicated: every prefix of the sorted order laid out in
/// one row (so grids of equal items are hit exactly), plus geometric samples in between.
fn candidate_widths(sizes: &[Vec2], order: &[usize], gap: f64) -> Vec<f64> {
    let max_w = sizes.iter().map(|s| s.x).fold(0.0, f64::max);
    let mut out = Vec::with_capacity(order.len() + WIDTH_SAMPLES + 1);
    let mut run = 0.0;
    for (k, &i) in order.iter().enumerate() {
        run += sizes[i].x + if k > 0 { gap } else { 0.0 };
        out.push(run.max(max_w));
    }
    let total = run.max(max_w);
    if max_w > 0.0 && total > max_w {
        let ratio = total / max_w;
        for k in 0..=WIDTH_SAMPLES {
            out.push(max_w * ratio.powf(k as f64 / WIDTH_SAMPLES as f64));
        }
    }
    out.retain(|w| w.is_finite());
    out.sort_by(f64::total_cmp);
    out.dedup();
    if out.is_empty() {
        out.push(0.0);
    }
    out
}

/// Shelf-pack `order` into rows no wider than `width` (a lone item may exceed it).
fn shelf(sizes: &[Vec2], order: &[usize], gap: f64, width: f64) -> (Vec<Vec2>, Vec2) {
    let slack = width * 1e-9;
    let mut pos = vec![Vec2::ZERO; sizes.len()];
    let (mut x, mut y, mut row_h, mut bound_w) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let mut row_empty = true;
    for &i in order {
        let s = sizes[i];
        if !row_empty && x + gap + s.x > width + slack {
            y += row_h + gap;
            x = 0.0;
            row_h = 0.0;
            row_empty = true;
        }
        if !row_empty {
            x += gap;
        }
        pos[i] = Vec2::new(x, y);
        x += s.x;
        row_h = row_h.max(s.y);
        bound_w = bound_w.max(x);
        row_empty = false;
    }
    (pos, Vec2::new(bound_w, y + row_h))
}

/// Which of `targets` arrange may move. Only images and notes are packed: frames and arrows
/// stay where they are (packing them would break groupings and detach arrows). With
/// `whole_board`, elements inside a frame (`all` is the whole board) are left alone too, so
/// frame groups survive an "arrange everything".
pub fn arrange_candidates(all: &[Item], targets: &[Item], whole_board: bool) -> Vec<Item> {
    let frames: Vec<_> = all
        .iter()
        .filter(|i| i.as_frame().is_some())
        .map(Item::bounds)
        .collect();
    let in_a_frame = |it: &Item| {
        let b = it.bounds();
        frames
            .iter()
            .any(|f| f.contains(b.min) && f.contains(b.max))
    };
    targets
        .iter()
        .filter(|i| matches!(i.kind, ItemKind::Image(_) | ItemKind::Note(_)))
        .filter(|i| !(whole_board && in_a_frame(i)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::board::{AssetId, Item, ItemId};
    use crate::geometry::Rect;

    fn img(id: u64, x: f64, y: f64) -> Item {
        Item::image(
            ItemId(id),
            AssetId::from_bytes(b"x"),
            Vec2::new(x, y),
            Vec2::new(10.0, 10.0),
        )
    }

    #[test]
    fn arrange_skips_frames_arrows_and_framed_elements() {
        let frame = Item::frame(
            ItemId(0),
            Rect::from_origin_size(Vec2::ZERO, Vec2::new(100.0, 100.0)),
            "",
        );
        let inside = img(1, 10.0, 10.0);
        let outside = img(2, 500.0, 0.0);
        let note = Item::note(ItemId(3), Vec2::new(300.0, 0.0), "n", Vec2::new(50.0, 20.0));
        let arrow = Item::arrow(ItemId(4), Vec2::new(200.0, 200.0), Vec2::new(250.0, 250.0));
        let all = vec![frame, inside, outside, note, arrow];
        let ids = |v: Vec<Item>| v.into_iter().map(|i| i.id.0).collect::<Vec<_>>();
        assert_eq!(ids(arrange_candidates(&all, &all, true)), vec![2, 3]);
        // An explicit selection may include framed elements, but never frames or arrows.
        assert_eq!(ids(arrange_candidates(&all, &all, false)), vec![1, 2, 3]);
    }

    use super::*;

    const GAP: f64 = 20.0;

    /// Deterministic pseudo-random sizes (LCG, no rand crate).
    fn sizes(seed: u64, n: usize, lo: f64, hi: f64) -> Vec<Vec2> {
        let mut s = seed;
        let mut next = || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            lo + (hi - lo) * ((s >> 11) as f64 / (1u64 << 53) as f64)
        };
        (0..n).map(|_| Vec2::new(next(), next())).collect()
    }

    fn assert_valid(sizes: &[Vec2], gap: f64, aspect: f64) {
        let (pos, bounds) = pack_with_bounds(sizes, gap, aspect);
        assert_eq!(pos.len(), sizes.len());
        let eps = 1e-6 * (1.0 + bounds.x.max(bounds.y));
        for (p, s) in pos.iter().zip(sizes) {
            assert!(p.x.is_finite() && p.y.is_finite());
            assert!(p.x >= -eps && p.y >= -eps, "{p:?} outside bounds");
            assert!(p.x + s.x <= bounds.x + eps, "{p:?} {s:?} past {bounds:?}");
            assert!(p.y + s.y <= bounds.y + eps, "{p:?} {s:?} past {bounds:?}");
        }
        for i in 0..pos.len() {
            for j in (i + 1)..pos.len() {
                let (a, sa, b, sb) = (pos[i], sizes[i], pos[j], sizes[j]);
                let separated = a.x + sa.x + gap <= b.x + eps
                    || b.x + sb.x + gap <= a.x + eps
                    || a.y + sa.y + gap <= b.y + eps
                    || b.y + sb.y + gap <= a.y + eps;
                assert!(
                    separated,
                    "rects {i} and {j} overlap: {a:?}{sa:?} {b:?}{sb:?}"
                );
            }
        }
    }

    #[test]
    fn empty_gives_empty() {
        assert!(pack(&[], GAP, 1.0).is_empty());
    }

    #[test]
    fn single_at_origin() {
        assert_eq!(pack(&[Vec2::new(300.0, 200.0)], GAP, 1.6), vec![Vec2::ZERO]);
    }

    #[test]
    fn length_matches_input() {
        for n in 0..30 {
            assert_eq!(pack(&sizes(n as u64, n, 10.0, 500.0), GAP, 1.5).len(), n);
        }
    }

    #[test]
    fn no_overlap_and_inside_bounds() {
        for seed in 0..40u64 {
            let n = 1 + (seed as usize * 7) % 37;
            for aspect in [0.3, 1.0, 16.0 / 9.0, 5.0] {
                assert_valid(&sizes(seed, n, 5.0, 800.0), GAP, aspect);
            }
        }
        assert_valid(&sizes(99, 25, 5.0, 800.0), 0.0, 1.0);
    }

    #[test]
    fn wide_target_gives_wider_layout() {
        let s = sizes(7, 20, 50.0, 400.0);
        let (_, wide) = pack_with_bounds(&s, GAP, 4.0);
        let (_, tall) = pack_with_bounds(&s, GAP, 0.25);
        assert!(wide.x / wide.y > tall.x / tall.y, "{wide:?} vs {tall:?}");
    }

    #[test]
    fn identical_sizes_form_square_grid() {
        let s = vec![Vec2::new(100.0, 100.0); 9];
        let pos = pack(&s, GAP, 1.0);
        let mut xs: Vec<i64> = pos.iter().map(|p| p.x.round() as i64).collect();
        let mut ys: Vec<i64> = pos.iter().map(|p| p.y.round() as i64).collect();
        xs.sort();
        xs.dedup();
        ys.sort();
        ys.dedup();
        assert_eq!((xs.len(), ys.len()), (3, 3));

        let s = vec![Vec2::new(100.0, 100.0); 16];
        let (_, b) = pack_with_bounds(&s, GAP, 1.0);
        assert!((b.x / b.y - 1.0).abs() < 0.01, "{b:?}");
    }

    #[test]
    fn deterministic() {
        let s = sizes(3, 30, 10.0, 600.0);
        assert_eq!(pack(&s, GAP, 1.3), pack(&s, GAP, 1.3));
    }

    #[test]
    fn extreme_sizes_stay_finite() {
        let s = vec![
            Vec2::new(1e12, 1e-9),
            Vec2::new(1e-12, 1e12),
            Vec2::new(0.0, 0.0),
            Vec2::new(1e-6, 1e-6),
            Vec2::new(3e9, 2e9),
        ];
        for aspect in [1e-9, 1.0, 1e9, 0.0, f64::NAN] {
            let (pos, b) = pack_with_bounds(&s, GAP, aspect);
            assert!(b.x.is_finite() && b.y.is_finite());
            assert!(pos.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
        }
        assert_valid(&s, GAP, 1.0);
    }
}
