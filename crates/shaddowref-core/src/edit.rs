//! Pure geometry for interactive editing: selection handles, scaling, and drag previews.

use crate::board::{Board, Command, Item, ItemId};
use crate::geometry::{Rect, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Corner; 4] = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];

    pub fn of(self, r: &Rect) -> Vec2 {
        match self {
            Corner::TopLeft => r.min,
            Corner::TopRight => Vec2::new(r.max.x, r.min.y),
            Corner::BottomLeft => Vec2::new(r.min.x, r.max.y),
            Corner::BottomRight => r.max,
        }
    }

    pub fn opposite(self) -> Corner {
        match self {
            Corner::TopLeft => Corner::BottomRight,
            Corner::TopRight => Corner::BottomLeft,
            Corner::BottomLeft => Corner::TopRight,
            Corner::BottomRight => Corner::TopLeft,
        }
    }
}

/// Which corner handle of `r` (screen space) is within `radius` of `p`, if any.
pub fn corner_at(r: &Rect, p: Vec2, radius: f64) -> Option<Corner> {
    Corner::ALL
        .into_iter()
        .map(|c| (c, (c.of(r) - p).length()))
        .filter(|(_, d)| *d <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c)
}

/// Uniform scale factor when dragging `corner` (initially at `corner_start`) to `pointer`
/// while `anchor` stays fixed: the pointer's projection onto the anchor→corner diagonal.
/// Never below `min_factor`.
pub fn scale_factor_for_drag(
    anchor: Vec2,
    corner_start: Vec2,
    pointer: Vec2,
    min_factor: f64,
) -> f64 {
    let diag = corner_start - anchor;
    let len2 = diag.dot(diag);
    if len2 < 1e-12 {
        return 1.0;
    }
    ((pointer - anchor).dot(diag) / len2).max(min_factor)
}

/// The item turned by a quarter (clockwise if `clockwise`), keeping its center in place.
/// Non-image items are returned unchanged.
pub fn rotated(item: &Item, clockwise: bool) -> Item {
    let center = item.bounds().center();
    let mut it = item.clone();
    let Some(img) = it.as_image_mut() else {
        return it;
    };
    let step = if clockwise { 1 } else { 3 };
    img.look.quarter_turns = (img.look.quarter_turns + step) % 4;
    it.position = center - it.display_size() / 2.0;
    it
}

/// The item mirrored horizontally (`horizontal`) or vertically, as seen on screen.
/// Accounts for rotation: a horizontal flip of a quarter-turned image flips its source vertically.
/// Non-image items are returned unchanged.
pub fn flipped(item: &Item, horizontal: bool) -> Item {
    let mut it = item.clone();
    let Some(img) = it.as_image_mut() else {
        return it;
    };
    // Flips apply to the source before rotation; a quarter turn swaps the screen axes.
    let source_horizontal = horizontal != (img.look.quarter_turns % 2 == 1);
    if source_horizontal {
        img.look.flip_h = !img.look.flip_h;
    } else {
        img.look.flip_v = !img.look.flip_v;
    }
    it
}

/// A not-yet-committed transform of the selection, shown while dragging.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Preview {
    Move(Vec2),
    Scale { anchor: Vec2, factor: f64 },
}

impl Preview {
    /// The item as it would look with this preview applied.
    pub fn apply_to(&self, item: &Item) -> Item {
        match *self {
            Preview::Move(delta) => {
                let mut it = item.clone();
                it.position += delta;
                it
            }
            Preview::Scale { anchor, factor } => item.resized_about(anchor, factor),
        }
    }

    /// The command that commits this preview for `ids`. `None` if it would change nothing.
    pub fn to_command(&self, board: &Board, ids: &[ItemId]) -> Option<Command> {
        if ids.is_empty() {
            return None;
        }
        match *self {
            Preview::Move(delta) if delta == Vec2::ZERO => None,
            Preview::Move(delta) => {
                let ids: Vec<ItemId> = ids
                    .iter()
                    .copied()
                    .filter(|&id| board.item(id).is_some())
                    .collect();
                (!ids.is_empty()).then_some(Command::Move { ids, delta })
            }
            Preview::Scale { factor: 1.0, .. } => None,
            Preview::Scale { .. } => {
                let items: Vec<Item> = ids
                    .iter()
                    .filter_map(|&id| board.item(id))
                    .map(|it| self.apply_to(it))
                    .collect();
                (!items.is_empty()).then_some(Command::Replace(items))
            }
        }
    }
}

/// The command that commits a finished drag: the preview's command, plus (if `raise`)
/// bringing `ids` to the front, combined into one undo step. `None` if nothing changes.
pub fn commit_drag(
    board: &Board,
    preview: &Preview,
    ids: &[ItemId],
    raise: bool,
) -> Option<Command> {
    let change = preview.to_command(board, ids)?;
    if !raise {
        return Some(change);
    }
    let order = board.order_bring_to_front(ids);
    let unchanged = order.iter().eq(board.items().iter().map(|i| &i.id));
    if unchanged {
        Some(change)
    } else {
        Some(Command::Batch(vec![change, Command::Reorder(order)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::AssetId;
    #[allow(unused_imports)]
    use crate::board::{ImageData, ItemKind, TestImage};

    const EPS: f64 = 1e-9;

    fn rect() -> Rect {
        Rect::from_origin_size(Vec2::new(10.0, 20.0), Vec2::new(100.0, 50.0))
    }

    fn item(id: u64, pos: (f64, f64), scale: f64) -> Item {
        Item {
            id: ItemId(id),
            position: Vec2::new(pos.0, pos.1),
            frame: None,
            kind: ItemKind::Image(ImageData {
                asset: AssetId::from_bytes(b"x"),
                size: Vec2::new(100.0, 50.0),
                scale,
                look: Default::default(),
                name: None,
                added: None,
            }),
        }
    }

    #[test]
    fn edits_keep_the_image_name_and_added_time() {
        let mut it = item(0, (10.0, 20.0), 1.0);
        let img = it.as_image_mut().unwrap();
        img.name = Some("forest.jpg".into());
        img.added = Some(1_764_590_400);
        let crop = Rect::from_origin_size(Vec2::new(0.1, 0.1), Vec2::new(0.5, 0.5));
        let edited = [
            rotated(&it, true),
            flipped(&it, true),
            crate::crop::with_crop(&it, &crop),
            crate::crop::uncropped(&crate::crop::with_crop(&it, &crop)),
            it.resized_about(Vec2::ZERO, 2.0),
            Preview::Move(Vec2::new(5.0, 5.0)).apply_to(&it),
        ];
        for e in &edited {
            assert_eq!(e.im().name.as_deref(), Some("forest.jpg"));
            assert_eq!(e.im().added, Some(1_764_590_400));
            assert!(it.can_be_replaced_by(e));
        }
    }

    #[test]
    fn rotate_keeps_center_and_cycles() {
        let it = item(0, (10.0, 20.0), 1.0); // 100 x 50
        let center = it.bounds().center();
        let r = rotated(&it, true);
        assert_eq!(r.im().look.quarter_turns, 1);
        assert_eq!(r.bounds().size(), Vec2::new(50.0, 100.0));
        assert!((r.bounds().center() - center).length() < 1e-9);
        let back = rotated(&r, false);
        assert_eq!(back.im().look.quarter_turns, 0);
        assert!((back.position - it.position).length() < 1e-9);
        let ccw = rotated(&it, false);
        assert_eq!(ccw.im().look.quarter_turns, 3);
        let mut four = it.clone();
        for _ in 0..4 {
            four = rotated(&four, true);
        }
        assert_eq!(four.im().look.quarter_turns, 0);
    }

    #[test]
    fn flip_toggles_and_respects_rotation() {
        let it = item(0, (0.0, 0.0), 1.0);
        let h = flipped(&it, true);
        assert!(h.im().look.flip_h && !h.im().look.flip_v);
        assert_eq!(h.bounds(), it.bounds(), "flipping doesn't move the image");
        assert!(!flipped(&h, true).im().look.flip_h, "flip twice = identity");
        let mut turned = it.clone();
        turned.imm().look.quarter_turns = 1;
        let th = flipped(&turned, true);
        assert!(
            th.im().look.flip_v && !th.im().look.flip_h,
            "on-screen horizontal = source vertical when turned"
        );
    }

    #[test]
    fn corners_and_opposites() {
        let r = rect();
        assert_eq!(Corner::TopLeft.of(&r), Vec2::new(10.0, 20.0));
        assert_eq!(Corner::TopRight.of(&r), Vec2::new(110.0, 20.0));
        assert_eq!(Corner::BottomLeft.of(&r), Vec2::new(10.0, 70.0));
        assert_eq!(Corner::BottomRight.of(&r), Vec2::new(110.0, 70.0));
        for c in Corner::ALL {
            assert_eq!(c.opposite().opposite(), c);
            assert_ne!(c.opposite(), c);
        }
        assert_eq!(Corner::TopLeft.opposite(), Corner::BottomRight);
        assert_eq!(Corner::TopRight.opposite(), Corner::BottomLeft);
    }

    #[test]
    fn corner_at_detects_nearby_handles_only() {
        let r = rect();
        assert_eq!(
            corner_at(&r, Vec2::new(112.0, 72.0), 5.0),
            Some(Corner::BottomRight)
        );
        assert_eq!(
            corner_at(&r, Vec2::new(8.0, 18.0), 5.0),
            Some(Corner::TopLeft)
        );
        assert_eq!(corner_at(&r, Vec2::new(60.0, 45.0), 5.0), None);
        assert_eq!(corner_at(&r, Vec2::new(120.0, 72.0), 5.0), None);
    }

    #[test]
    fn corner_at_prefers_closest_on_tiny_rects() {
        let r = Rect::from_origin_size(Vec2::ZERO, Vec2::new(4.0, 4.0));
        assert_eq!(
            corner_at(&r, Vec2::new(3.5, 3.5), 10.0),
            Some(Corner::BottomRight)
        );
    }

    #[test]
    fn scale_factor_projection() {
        let a = Vec2::new(0.0, 0.0);
        let c = Vec2::new(100.0, 50.0);
        assert!((scale_factor_for_drag(a, c, Vec2::new(200.0, 100.0), 0.01) - 2.0).abs() < EPS);
        assert!((scale_factor_for_drag(a, c, Vec2::new(50.0, 25.0), 0.01) - 0.5).abs() < EPS);
        // Off-diagonal pointer projects onto the diagonal.
        let f = scale_factor_for_drag(a, c, Vec2::new(100.0, 0.0), 0.01);
        assert!((f - 0.8).abs() < EPS, "{f}");
    }

    #[test]
    fn scale_factor_clamps_and_survives_degenerate_input() {
        let a = Vec2::new(0.0, 0.0);
        let c = Vec2::new(100.0, 50.0);
        assert_eq!(
            scale_factor_for_drag(a, c, Vec2::new(-50.0, -50.0), 0.05),
            0.05
        );
        assert_eq!(
            scale_factor_for_drag(a, a, Vec2::new(10.0, 10.0), 0.05),
            1.0
        );
    }

    #[test]
    fn preview_move() {
        let it = item(0, (10.0, 10.0), 1.0);
        let moved = Preview::Move(Vec2::new(5.0, -5.0)).apply_to(&it);
        assert_eq!(moved.position, Vec2::new(15.0, 5.0));
        assert_eq!(moved.im().scale, 1.0);
    }

    #[test]
    fn preview_scale_about_anchor() {
        let it = item(0, (10.0, 10.0), 1.0);
        let p = Preview::Scale {
            anchor: Vec2::new(0.0, 0.0),
            factor: 2.0,
        };
        let s = p.apply_to(&it);
        assert_eq!(s.position, Vec2::new(20.0, 20.0));
        assert_eq!(s.im().scale, 2.0);
        // An item at the anchor keeps its corner there.
        let at_anchor = item(1, (0.0, 0.0), 0.5);
        assert_eq!(p.apply_to(&at_anchor).position, Vec2::ZERO);
    }

    #[test]
    fn preview_commits_to_matching_command() {
        let mut b = Board::new();
        b.apply(Command::AddItem(item(0, (10.0, 10.0), 1.0)))
            .unwrap();
        b.apply(Command::AddItem(item(1, (200.0, 10.0), 1.0)))
            .unwrap();
        let ids = [ItemId(0), ItemId(1)];

        let mv = Preview::Move(Vec2::new(3.0, 4.0));
        assert_eq!(
            mv.to_command(&b, &ids),
            Some(Command::Move {
                ids: ids.to_vec(),
                delta: Vec2::new(3.0, 4.0)
            })
        );

        let sc = Preview::Scale {
            anchor: Vec2::ZERO,
            factor: 2.0,
        };
        let Some(Command::Replace(items)) = sc.to_command(&b, &ids) else {
            panic!("expected Replace");
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].position, Vec2::new(20.0, 20.0));
        assert_eq!(items[0].im().scale, 2.0);
    }

    fn two_items() -> Board {
        let mut b = Board::new();
        b.apply(Command::AddItem(item(0, (0.0, 0.0), 1.0))).unwrap();
        b.apply(Command::AddItem(item(1, (200.0, 0.0), 1.0)))
            .unwrap();
        b
    }

    #[test]
    fn commit_drag_raises_bottom_item_in_one_step() {
        let b = two_items();
        let mv = Preview::Move(Vec2::new(5.0, 0.0));
        assert_eq!(
            commit_drag(&b, &mv, &[ItemId(0)], true),
            Some(Command::Batch(vec![
                Command::Move {
                    ids: vec![ItemId(0)],
                    delta: Vec2::new(5.0, 0.0)
                },
                Command::Reorder(vec![ItemId(1), ItemId(0)]),
            ]))
        );
    }

    #[test]
    fn commit_drag_without_raise_or_already_on_top_is_just_the_move() {
        let b = two_items();
        let mv = Preview::Move(Vec2::new(5.0, 0.0));
        let plain = Some(Command::Move {
            ids: vec![ItemId(0)],
            delta: Vec2::new(5.0, 0.0),
        });
        assert_eq!(commit_drag(&b, &mv, &[ItemId(0)], false), plain);
        let on_top = Some(Command::Move {
            ids: vec![ItemId(1)],
            delta: Vec2::new(5.0, 0.0),
        });
        assert_eq!(commit_drag(&b, &mv, &[ItemId(1)], true), on_top);
    }

    #[test]
    fn commit_drag_no_op_move_changes_nothing_even_with_raise() {
        let b = two_items();
        assert_eq!(
            commit_drag(&b, &Preview::Move(Vec2::ZERO), &[ItemId(0)], true),
            None
        );
    }

    #[test]
    fn no_op_previews_produce_no_command() {
        let mut b = Board::new();
        b.apply(Command::AddItem(item(0, (0.0, 0.0), 1.0))).unwrap();
        let ids = [ItemId(0)];
        assert_eq!(Preview::Move(Vec2::ZERO).to_command(&b, &ids), None);
        assert_eq!(
            Preview::Scale {
                anchor: Vec2::ZERO,
                factor: 1.0
            }
            .to_command(&b, &ids),
            None
        );
        assert_eq!(Preview::Move(Vec2::new(1.0, 0.0)).to_command(&b, &[]), None);
        // Ids that no longer exist (deleted mid-drag) yield no command, not an empty one.
        let gone = [ItemId(42)];
        assert_eq!(
            Preview::Scale {
                anchor: Vec2::ZERO,
                factor: 2.0
            }
            .to_command(&b, &gone),
            None
        );
    }
}
