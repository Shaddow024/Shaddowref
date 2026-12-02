//! Duplicating elements (`ctrl+d`), as one undo step.
//!
//! - A selected frame brings everything inside it, nested frames included (like moving it
//!   does, see [`drag_targets`](crate::shapes::drag_targets)).
//! - The copies get fresh ids and are offset by a small world `offset` so they're visible.
//! - Stacking: copies of frames go right above their originals (frames stay at the back, behind
//!   other elements); every other copy goes on top of everything, in its original's relative order.
//! - Membership: a copy of a member of a duplicated frame belongs to the frame's copy (so a
//!   nested subtree is copied with its structure). A copy whose frame was *not* duplicated
//!   stays in that (original) frame, which grows to fit it, and so do its ancestors.
//!   Copies of nested frames end up above their parents' copies, as frames must.
//! - Arrows aren't attached to elements, so they're copied as they are.
//! - Images keep their file name; `added` is set to `now`, since the copy was added now.

use crate::board::{Board, Command, Item, ItemId};
use crate::frames::{grow_to_fit, live_frame};
use crate::geometry::Vec2;
use std::collections::{HashMap, HashSet};

/// Smallest on-screen offset (pixels) of a copy from its original.
pub const MIN_OFFSET_PX: f64 = 16.0;
/// Offset (pixels) used when the grid size is unusable.
pub const FALLBACK_OFFSET_PX: f64 = 24.0;

/// The command that duplicates elements, and the ids of the copies (to select them).
#[derive(Debug, Clone, PartialEq)]
pub struct Duplication {
    pub command: Command,
    /// The copies, in z-order (bottom to top).
    pub copies: Vec<ItemId>,
}

/// World offset of the copies: the smallest multiple of the grid size (doubling, like the
/// drawn grid) that is at least [`MIN_OFFSET_PX`] on screen at `zoom`, so grid-aligned
/// elements stay aligned. Falls back to [`FALLBACK_OFFSET_PX`] on screen.
pub fn offset(grid_size: f64, zoom: f64) -> Vec2 {
    let step = crate::grid::adaptive_step(grid_size, zoom, MIN_OFFSET_PX).unwrap_or_else(|| {
        if zoom.is_finite() && zoom > 0.0 {
            FALLBACK_OFFSET_PX / zoom
        } else {
            FALLBACK_OFFSET_PX
        }
    });
    Vec2::new(step, step)
}

/// Duplicate `selection` (plus the members of selected frames) by `offset`. `alloc` hands
/// out fresh item ids (one per copy); `now` becomes the copied images' `added` time.
/// `None` if nothing (existing) is selected.
pub fn duplicate(
    board: &Board,
    selection: &[ItemId],
    offset: Vec2,
    now: Option<i64>,
    mut alloc: impl FnMut() -> ItemId,
) -> Option<Duplication> {
    let (targets, _) = crate::shapes::drag_targets(board, selection);
    // Originals in board (z) order.
    let originals: Vec<&Item> = board
        .items()
        .iter()
        .filter(|i| targets.contains(&i.id))
        .collect();
    if originals.is_empty() {
        return None;
    }
    let ids: HashMap<ItemId, ItemId> = originals.iter().map(|i| (i.id, alloc())).collect();

    let copy_of = |orig: &Item| -> Item {
        let mut it = orig.clone();
        it.id = ids[&orig.id];
        it.position += offset;
        // Members of a duplicated frame join its copy; others stay where they were.
        it.frame = orig.frame.map(|f| ids.get(&f).copied().unwrap_or(f));
        if let Some(img) = it.as_image_mut() {
            img.added = now;
        }
        it
    };

    // The final z-order: frame copies right above their originals, the rest on top.
    let mut order: Vec<Item> = Vec::with_capacity(board.items().len() + originals.len());
    let mut on_top = Vec::new();
    for it in board.items() {
        order.push(it.clone());
        if ids.contains_key(&it.id) {
            if it.as_frame().is_some() {
                order.push(copy_of(it));
            } else {
                on_top.push(copy_of(it));
            }
        }
    }
    order.extend(on_top);
    let new_ids: HashSet<ItemId> = ids.values().copied().collect();
    let inserts: Vec<(usize, Item)> = order
        .into_iter()
        .enumerate()
        .filter(|(_, it)| new_ids.contains(&it.id))
        .collect();
    let copies = inserts.iter().map(|(_, it)| it.id).collect();

    let mut sim = board.clone();
    let insert = Command::Insert(inserts);
    sim.apply(insert.clone()).ok()?;

    // Frames that got a copy of a member without being duplicated grow to fit it.
    let mut frames: Vec<ItemId> = Vec::new();
    for it in &originals {
        if let Some(f) = live_frame(board, it)
            && !ids.contains_key(&f)
            && !frames.contains(&f)
        {
            frames.push(f);
        }
    }
    let command = match grow_to_fit(&mut sim, &frames) {
        None => insert,
        Some(grown) => Command::Batch(vec![insert, grown]),
    };
    Some(Duplication { command, copies })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::AssetId;
    use crate::geometry::Rect;

    const OFF: Vec2 = Vec2::new(20.0, 20.0);

    fn image(id: u64, x: f64) -> Item {
        let mut it = Item::image(
            ItemId(id),
            AssetId::from_bytes(&id.to_le_bytes()),
            Vec2::new(x, 0.0),
            Vec2::new(10.0, 10.0),
        );
        if let Some(img) = it.as_image_mut() {
            img.name = Some(format!("img{id}.png"));
            img.added = Some(1000);
        }
        it
    }

    fn frame(id: u64, rect: Rect) -> Item {
        Item::frame(ItemId(id), rect, "F")
    }

    fn member(mut it: Item, frame: u64) -> Item {
        it.frame = Some(ItemId(frame));
        it
    }

    /// Duplicate on a copy of `board` and return the result board and copies.
    fn run(board: &Board, sel: &[u64]) -> Option<(Board, Vec<ItemId>)> {
        let mut ids_board = board.clone();
        let sel: Vec<ItemId> = sel.iter().map(|&i| ItemId(i)).collect();
        let d = duplicate(board, &sel, OFF, Some(2000), || ids_board.alloc_id())?;
        let mut out = board.clone();
        out.apply(d.command).expect("command applies");
        Some((out, d.copies))
    }

    fn order(b: &Board) -> Vec<u64> {
        b.items().iter().map(|i| i.id.0).collect()
    }

    #[test]
    fn nothing_selected_is_none() {
        let board = Board::from_items(vec![image(1, 0.0)]).unwrap();
        assert!(run(&board, &[]).is_none());
        assert!(run(&board, &[42]).is_none());
    }

    #[test]
    fn copies_get_new_ids_offset_and_go_on_top_in_order() {
        let board =
            Board::from_items(vec![image(1, 0.0), image(2, 50.0), image(3, 100.0)]).unwrap();
        let (out, copies) = run(&board, &[3, 1]).unwrap();
        assert_eq!(copies, vec![ItemId(4), ItemId(5)]);
        // Copies keep their originals' relative order (1 below 3) and go on top.
        assert_eq!(order(&out), vec![1, 2, 3, 4, 5]);
        let c1 = out.item(ItemId(4)).unwrap();
        assert_eq!(c1.position, Vec2::new(0.0, 0.0) + OFF);
        let c3 = out.item(ItemId(5)).unwrap();
        assert_eq!(c3.position, Vec2::new(100.0, 0.0) + OFF);
        // Originals unchanged.
        assert_eq!(out.item(ItemId(1)), board.item(ItemId(1)));
    }

    #[test]
    fn images_keep_name_and_get_added_now() {
        let board = Board::from_items(vec![image(1, 0.0)]).unwrap();
        let (out, copies) = run(&board, &[1]).unwrap();
        let img = out.item(copies[0]).unwrap().as_image().unwrap().clone();
        assert_eq!(img.name.as_deref(), Some("img1.png"));
        assert_eq!(img.added, Some(2000));
        assert_eq!(
            img.asset,
            board.item(ItemId(1)).unwrap().asset().cloned().unwrap()
        );
    }

    #[test]
    fn frame_brings_members_and_copies_belong_to_frame_copy() {
        let f = frame(
            1,
            Rect::from_origin_size(Vec2::new(-20.0, -40.0), Vec2::new(200.0, 100.0)),
        );
        let a = member(image(2, 0.0), 1);
        let b = member(image(3, 50.0), 1);
        let other = image(4, 500.0);
        let board = Board::from_items(vec![f, a, b, other]).unwrap();
        let (out, copies) = run(&board, &[1]).unwrap();
        assert_eq!(copies.len(), 3);
        // Frame copy right above the frame; member copies on top.
        assert_eq!(order(&out), vec![1, 5, 2, 3, 4, 6, 7]);
        let fc = ItemId(5);
        assert!(out.item(fc).unwrap().as_frame().is_some());
        assert_eq!(out.item(ItemId(6)).unwrap().frame, Some(fc));
        assert_eq!(out.item(ItemId(7)).unwrap().frame, Some(fc));
        assert_eq!(out.contents_of_frame(ItemId(1)), vec![ItemId(2), ItemId(3)]);
        // The original frame doesn't change.
        assert_eq!(out.item(ItemId(1)), board.item(ItemId(1)));
        assert_eq!(
            out.item(fc).unwrap().position,
            board.item(ItemId(1)).unwrap().position + OFF
        );
    }

    #[test]
    fn member_without_its_frame_stays_in_it_and_frame_grows() {
        let fr = Rect::from_origin_size(Vec2::new(-30.0, -60.0), Vec2::new(70.0, 100.0));
        let f = frame(1, fr);
        let a = member(image(2, 0.0), 1);
        let board = Board::from_items(vec![f, a]).unwrap();
        let (out, copies) = run(&board, &[2]).unwrap();
        let copy = out.item(copies[0]).unwrap();
        assert_eq!(copy.frame, Some(ItemId(1)));
        let frame_after = out.item(ItemId(1)).unwrap().bounds();
        assert!(frame_after.contains(copy.bounds().max), "{frame_after:?}");
        assert!(frame_after.contains(fr.min));
        // One undo step: the inverse restores the board exactly.
        let mut ids_board = board.clone();
        let d = duplicate(&board, &[ItemId(2)], OFF, None, || ids_board.alloc_id()).unwrap();
        let mut b = board.clone();
        let inv = b.apply(d.command).unwrap();
        b.apply(inv).unwrap();
        assert_eq!(b.items(), board.items());
    }

    #[test]
    fn duplicating_a_nested_frame_copies_its_subtree_and_grows_the_ancestors() {
        let r = |x: f64, w: f64| Rect::from_origin_size(Vec2::new(x, -100.0), Vec2::new(w, 300.0));
        // 1 ⊃ 2 ⊃ 3 (frames), image 4 in 3.
        let board = Board::from_items(vec![
            frame(1, r(-200.0, 600.0)),
            member(frame(2, r(-150.0, 300.0)), 1),
            member(frame(3, r(-100.0, 150.0)), 2),
            member(image(4, 0.0), 3),
        ])
        .unwrap();
        let (out, copies) = run(&board, &[2]).unwrap();
        assert_eq!(copies.len(), 3, "frames 2, 3 and image 4");
        // Copies: 2 → 5, 3 → 6, 4 → 7. The copy of 2 stays in 1; the rest are remapped.
        assert_eq!(out.item(ItemId(5)).unwrap().frame, Some(ItemId(1)));
        assert_eq!(out.item(ItemId(6)).unwrap().frame, Some(ItemId(5)));
        assert_eq!(out.item(ItemId(7)).unwrap().frame, Some(ItemId(6)));
        // Every frame is above its parent.
        assert_eq!(crate::frames::order_frames_above_parents(&out), None);
        let fb = out.item(ItemId(1)).unwrap().bounds();
        let cb = out.item(ItemId(5)).unwrap().bounds();
        assert!(
            fb.contains(cb.min) && fb.contains(cb.max),
            "1 grew around the copy"
        );
    }

    #[test]
    fn arrows_are_copied() {
        let arrow = Item::arrow(ItemId(1), Vec2::new(0.0, 0.0), Vec2::new(30.0, 10.0));
        let board = Board::from_items(vec![arrow]).unwrap();
        let (out, copies) = run(&board, &[1]).unwrap();
        let (from, to) = out.item(copies[0]).unwrap().arrow_points().unwrap();
        assert_eq!(from, OFF);
        assert_eq!(to, Vec2::new(30.0, 10.0) + OFF);
    }

    #[test]
    fn offset_follows_grid_and_stays_visible() {
        assert_eq!(offset(20.0, 1.0), Vec2::new(20.0, 20.0));
        // Zoomed out: a coarser multiple of the grid size, still >= 16 px on screen.
        let o = offset(20.0, 0.25);
        assert_eq!(o, Vec2::new(80.0, 80.0));
        // Unusable grid size: 24 px on screen.
        assert_eq!(offset(0.0, 2.0), Vec2::new(12.0, 12.0));
    }
}
