//! Pure geometry for frames and arrows: arrowheads, endpoint handles, frame placement,
//! the title strip, and which items a drag carries along.

use crate::board::{Board, Item, ItemId};
use crate::geometry::{Rect, Vec2};

/// Arrowhead length, in line widths.
pub const HEAD_LENGTH: f64 = 4.0;
/// Arrowhead half-width (base center to a base corner), in line widths.
pub const HEAD_HALF_WIDTH: f64 = 1.75;

/// One end of an arrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    From,
    To,
}

/// A filled triangular arrowhead. `base` is the middle of the back edge: the shaft should
/// end there so its cap doesn't poke through the tip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrowHead {
    pub tip: Vec2,
    pub left: Vec2,
    pub right: Vec2,
    pub base: Vec2,
}

/// The head of an arrow from `from` to `to` drawn with line `width` (any consistent unit,
/// e.g. screen pixels). The head is [`HEAD_LENGTH`] widths long, but never longer than the
/// arrow itself. `None` for a zero-length arrow or a non-positive width.
pub fn arrowhead(from: Vec2, to: Vec2, width: f64) -> Option<ArrowHead> {
    let d = to - from;
    let len = d.length();
    if !(len.is_finite() && width.is_finite()) || len <= 0.0 || width <= 0.0 {
        return None;
    }
    let dir = d / len;
    let normal = Vec2::new(-dir.y, dir.x);
    let head_len = (HEAD_LENGTH * width).min(len);
    // A shortened head keeps its proportions.
    let half = HEAD_HALF_WIDTH * width * head_len / (HEAD_LENGTH * width);
    let base = to - dir * head_len;
    Some(ArrowHead {
        tip: to,
        left: base + normal * half,
        right: base - normal * half,
        base,
    })
}

/// Which endpoint handle (centered on `from` / `to`) is within `radius` of `p`; the
/// nearer one if both are.
pub fn endpoint_at(from: Vec2, to: Vec2, p: Vec2, radius: f64) -> Option<Endpoint> {
    let df = (from - p).length();
    let dt = (to - p).length();
    match (df <= radius, dt <= radius) {
        (true, true) if dt <= df => Some(Endpoint::To),
        (true, _) => Some(Endpoint::From),
        (false, true) => Some(Endpoint::To),
        (false, false) => None,
    }
}

/// `item` (an arrow) with one endpoint moved to world point `p`, re-normalized, keeping its
/// id, color and width. `None` if it isn't an arrow or the result would be degenerate.
pub fn with_endpoint_moved(item: &Item, end: Endpoint, p: Vec2) -> Option<Item> {
    let data = item.as_arrow()?;
    let (from, to) = item.arrow_points()?;
    let (from, to) = match end {
        Endpoint::From => (p, to),
        Endpoint::To => (from, p),
    };
    let mut moved = Item::arrow(item.id, from, to);
    if let Some(a) = moved.as_arrow_mut() {
        a.color = data.color;
        a.width = data.width;
    }
    moved.is_valid().then_some(moved)
}

/// A frame rect around `bounds` with `margin` on every side.
pub fn frame_around(bounds: Rect, margin: f64) -> Rect {
    let m = Vec2::new(margin, margin);
    Rect {
        min: bounds.min - m,
        max: bounds.max + m,
    }
}

/// A rect of `size` centered on `center`.
pub fn centered_rect(center: Vec2, size: Vec2) -> Rect {
    Rect::from_origin_size(center - size / 2.0, size)
}

/// The header band of a frame with bounds `frame`: full width, `header_height` high (capped
/// at the frame's height), inside the top edge. The title is drawn there.
pub fn header_rect(frame: Rect, header_height: f64) -> Rect {
    Rect {
        min: frame.min,
        max: Vec2::new(frame.max.x, frame.min.y + header_height.min(frame.height())),
    }
}

/// What a move drag of `ids` carries: the ids plus everything inside any frame among them,
/// nested frames' contents included (each once, in the given order then board order), and
/// whether a frame is involved
/// (then the drag must not raise the items: frames would cover their contents).
pub fn drag_targets(board: &Board, ids: &[ItemId]) -> (Vec<ItemId>, bool) {
    let mut out: Vec<ItemId> = Vec::with_capacity(ids.len());
    let mut has_frame = false;
    for &id in ids {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    for &id in ids {
        if board.item(id).is_some_and(|i| i.as_frame().is_some()) {
            has_frame = true;
            for c in crate::frames::descendants(board, id) {
                if !out.contains(&c) {
                    out.push(c);
                }
            }
        }
    }
    (out, has_frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{AssetId, Command};
    use crate::config::Color;

    const EPS: f64 = 1e-9;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::from_origin_size(v(x, y), v(w, h))
    }

    fn close(a: Vec2, b: Vec2) -> bool {
        (a - b).length() < EPS
    }

    #[test]
    fn arrowhead_points_along_the_arrow() {
        let h = arrowhead(v(0.0, 0.0), v(100.0, 0.0), 2.0).unwrap();
        assert!(close(h.tip, v(100.0, 0.0)));
        assert!(close(h.base, v(92.0, 0.0)), "4 widths back");
        assert!(close(h.left, v(92.0, 3.5)));
        assert!(close(h.right, v(92.0, -3.5)));
    }

    #[test]
    fn arrowhead_follows_direction() {
        let h = arrowhead(v(0.0, 100.0), v(0.0, 0.0), 1.0).unwrap();
        assert!(close(h.tip, v(0.0, 0.0)));
        assert!(close(h.base, v(0.0, 4.0)));
        assert!(((h.left - h.right).length() - 3.5).abs() < EPS);
    }

    #[test]
    fn arrowhead_shrinks_on_short_arrows() {
        let h = arrowhead(v(0.0, 0.0), v(4.0, 0.0), 2.0).unwrap();
        assert!(close(h.base, v(0.0, 0.0)), "no longer than the arrow");
        assert!((h.left.y - 1.75).abs() < EPS, "proportions kept");
    }

    #[test]
    fn arrowhead_degenerate() {
        assert!(arrowhead(v(1.0, 1.0), v(1.0, 1.0), 2.0).is_none());
        assert!(arrowhead(v(0.0, 0.0), v(1.0, 1.0), 0.0).is_none());
    }

    #[test]
    fn endpoint_handles_hit_test() {
        let (a, b) = (v(0.0, 0.0), v(100.0, 0.0));
        assert_eq!(endpoint_at(a, b, v(3.0, 4.0), 6.0), Some(Endpoint::From));
        assert_eq!(endpoint_at(a, b, v(97.0, 0.0), 6.0), Some(Endpoint::To));
        assert_eq!(endpoint_at(a, b, v(50.0, 0.0), 6.0), None);
        // Overlapping handles: the nearer wins.
        let (a, b) = (v(0.0, 0.0), v(4.0, 0.0));
        assert_eq!(endpoint_at(a, b, v(1.0, 0.0), 6.0), Some(Endpoint::From));
        assert_eq!(endpoint_at(a, b, v(3.0, 0.0), 6.0), Some(Endpoint::To));
    }

    #[test]
    fn moving_an_endpoint_renormalizes_and_keeps_style() {
        let mut a = Item::arrow(ItemId(7), v(10.0, 10.0), v(50.0, 30.0));
        a.as_arrow_mut().unwrap().color = Some(Color::rgb(1, 2, 3));
        a.as_arrow_mut().unwrap().width = 9.0;
        let m = with_endpoint_moved(&a, Endpoint::From, v(80.0, 0.0)).unwrap();
        assert_eq!(m.id, ItemId(7));
        assert_eq!(m.arrow_points(), Some((v(80.0, 0.0), v(50.0, 30.0))));
        assert_eq!(m.position, v(50.0, 0.0));
        assert_eq!(m.as_arrow().unwrap().color, Some(Color::rgb(1, 2, 3)));
        assert_eq!(m.as_arrow().unwrap().width, 9.0);
        let m = with_endpoint_moved(&a, Endpoint::To, v(0.0, 0.0)).unwrap();
        assert_eq!(m.arrow_points(), Some((v(10.0, 10.0), v(0.0, 0.0))));
    }

    #[test]
    fn moving_an_endpoint_onto_the_other_is_rejected() {
        let a = Item::arrow(ItemId(1), v(0.0, 0.0), v(10.0, 0.0));
        assert!(with_endpoint_moved(&a, Endpoint::To, v(0.0, 0.0)).is_none());
        let f = Item::frame(ItemId(2), rect(0.0, 0.0, 10.0, 10.0), "");
        assert!(with_endpoint_moved(&f, Endpoint::To, v(5.0, 5.0)).is_none());
    }

    #[test]
    fn frame_rects() {
        assert_eq!(
            frame_around(rect(10.0, 20.0, 100.0, 50.0), 5.0),
            rect(5.0, 15.0, 110.0, 60.0)
        );
        assert_eq!(
            centered_rect(v(0.0, 0.0), v(400.0, 300.0)),
            rect(-200.0, -150.0, 400.0, 300.0)
        );
    }

    #[test]
    fn header_rect_matches_the_hit_test() {
        let fr = rect(0.0, 100.0, 200.0, 100.0);
        let frame = Item::frame(ItemId(1), fr, "T");
        let h = frame.as_frame().unwrap().header_height();
        let header = header_rect(fr, h);
        assert_eq!(header, rect(0.0, 100.0, 200.0, h));
        assert!(
            frame.hit(v(50.0, 100.0 + h * 0.9), 0.5),
            "inside the header"
        );
        assert!(
            !frame.hit(v(50.0, 100.0 + h + 5.0), 0.5),
            "below the header"
        );
    }

    #[test]
    fn dragging_a_frame_carries_its_contents_once() {
        let mut b = Board::new();
        let frame = Item::frame(b.alloc_id(), rect(0.0, 0.0, 100.0, 100.0), "");
        let inside = Item::image(
            b.alloc_id(),
            AssetId::from_bytes(b"x"),
            v(10.0, 10.0),
            v(20.0, 20.0),
        );
        let outside = Item::image(
            b.alloc_id(),
            AssetId::from_bytes(b"x"),
            v(200.0, 10.0),
            v(20.0, 20.0),
        );
        let (fid, iid, oid) = (frame.id, inside.id, outside.id);
        let mut inside = inside;
        inside.frame = Some(fid); // a member of the frame
        for it in [frame, inside, outside] {
            b.apply(Command::AddItem(it)).unwrap();
        }
        assert_eq!(drag_targets(&b, &[fid]), (vec![fid, iid], true));
        assert_eq!(
            drag_targets(&b, &[iid, fid, oid]),
            (vec![iid, fid, oid], true),
            "selected contents aren't duplicated"
        );
        assert_eq!(drag_targets(&b, &[oid]), (vec![oid], false));
    }

    #[test]
    fn dragging_a_frame_carries_nested_frames_and_their_members() {
        let f = |id: u64, parent: Option<u64>| {
            let mut f = Item::frame(ItemId(id), rect(0.0, 0.0, 100.0, 100.0), "");
            f.frame = parent.map(ItemId);
            f
        };
        let mut deep = Item::image(
            ItemId(4),
            AssetId::from_bytes(b"x"),
            v(10.0, 10.0),
            v(5.0, 5.0),
        );
        deep.frame = Some(ItemId(3));
        let b = Board::from_items(vec![f(1, None), f(2, Some(1)), f(3, Some(2)), deep]).unwrap();
        assert_eq!(
            drag_targets(&b, &[ItemId(1)]),
            (vec![ItemId(1), ItemId(2), ItemId(3), ItemId(4)], true)
        );
        assert_eq!(
            drag_targets(&b, &[ItemId(2)]),
            (vec![ItemId(2), ItemId(3), ItemId(4)], true)
        );
    }
}
