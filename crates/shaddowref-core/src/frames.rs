//! Frames that work like Blender's node-editor frames: elements are *members* of a frame
//! (`Item::frame`), the frame moves its members along and grows to fit them, and dragging
//! elements onto a frame adds them to it.

use crate::board::{Board, Command, FrameData, Item, ItemId};
use crate::geometry::{Rect, Vec2};

/// Space between a frame's edge and its members, in world units (scales with the title).
pub fn padding(f: &FrameData) -> f64 {
    f.title_font_size
}

/// The frame rectangle that holds `content` with padding, plus the header band on top.
pub fn rect_around(f: &FrameData, content: Rect) -> Rect {
    let p = padding(f);
    Rect {
        min: content.min - Vec2::new(p, p + f.header_height()),
        max: content.max + Vec2::new(p, p),
    }
}

/// `frame` grown (never shrunk) so it holds `content`.
pub fn expanded(frame: &Item, content: Rect) -> Item {
    let Some(f) = frame.as_frame() else {
        return frame.clone();
    };
    let r = frame.bounds().union(&rect_around(f, content));
    with_rect(frame, r)
}

/// `frame` resized to hold exactly `content` (padding and header included).
pub fn exactly_fitted(frame: &Item, content: Rect) -> Item {
    let Some(f) = frame.as_frame() else {
        return frame.clone();
    };
    with_rect(frame, rect_around(f, content))
}

fn with_rect(frame: &Item, r: Rect) -> Item {
    let mut it = frame.clone();
    it.position = r.min;
    if let Some(f) = it.as_frame_mut() {
        f.size = r.size();
    }
    it
}

/// The frame `item` belongs to, if that frame still exists.
pub fn live_frame(board: &Board, item: &Item) -> Option<ItemId> {
    item.frame
        .filter(|&f| f != item.id && board.item(f).is_some_and(|i| i.as_frame().is_some()))
}

/// Topmost frame whose area contains world point `p`, ignoring `exclude`.
pub fn frame_at(board: &Board, p: Vec2, exclude: &[ItemId]) -> Option<ItemId> {
    board
        .items()
        .iter()
        .rev()
        .filter(|i| i.as_frame().is_some() && !exclude.contains(&i.id))
        .find(|i| i.bounds().contains(p))
        .map(|i| i.id)
}

/// A new frame `id` fitted around the (non-frame) elements `ids`, which become its members.
/// It goes to the bottom of the z-order. `None` if `ids` has no such elements.
pub fn create_around(board: &Board, id: ItemId, ids: &[ItemId], title: &str) -> Option<Command> {
    let members: Vec<&Item> = ids
        .iter()
        .filter_map(|&i| board.item(i))
        .filter(|i| i.as_frame().is_none())
        .collect();
    let content = members
        .iter()
        .map(|i| i.bounds())
        .reduce(|a, b| a.union(&b))?;
    let frame = exactly_fitted(&Item::frame(id, content, title), content);
    let adopted: Vec<Item> = members
        .iter()
        .map(|i| {
            let mut i = (*i).clone();
            i.frame = Some(id);
            i
        })
        .collect();
    Some(Command::Batch(vec![
        Command::Insert(vec![(0, frame)]),
        Command::Replace(adopted),
    ]))
}

/// What a finished move drag does to the dragged elements' frame membership.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Membership {
    /// Stay in whatever frame they're in (which grows to fit them).
    Keep,
    /// Join this frame (which grows to fit them).
    Join(ItemId),
    /// Leave their frame.
    Leave,
}

/// Membership for a drag: dropping on a frame joins it, elsewhere keeps the current frame.
/// `toggled` (F pressed during the drag) flips that to "leave".
pub fn drag_membership(hovered: Option<ItemId>, toggled: bool) -> Membership {
    match (hovered, toggled) {
        (_, true) => Membership::Leave,
        (Some(f), false) => Membership::Join(f),
        (None, false) => Membership::Keep,
    }
}

/// What pressing F during a move drag would do to the dragged elements' frame, for the hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleEffect {
    /// Take them out of the frame they're in.
    Leave,
    /// Not join the hovered frame (they aren't in one).
    DontJoin,
    /// Join the hovered frame.
    Join,
    /// Stay in the frame they're in.
    Stay,
}

/// The effect of pressing F now, given the hovered frame, the frame the dragged elements are
/// in (`current`) and whether F is already toggled. `None` when F changes nothing.
pub fn toggle_effect(
    hovered: Option<ItemId>,
    current: Option<ItemId>,
    toggled: bool,
) -> Option<ToggleEffect> {
    let result = |m: Membership| match m {
        Membership::Keep => current,
        Membership::Join(f) => Some(f),
        Membership::Leave => None,
    };
    let now = result(drag_membership(hovered, toggled));
    let after = result(drag_membership(hovered, !toggled));
    if now == after {
        return None;
    }
    Some(match after {
        None if current.is_some() => ToggleEffect::Leave,
        None => ToggleEffect::DontJoin,
        Some(f) if Some(f) == current => ToggleEffect::Stay,
        Some(_) => ToggleEffect::Join,
    })
}

/// The command for a finished move drag, as one undo step: move `moving` (everything that
/// moves, including the members of dragged frames) by `delta`, apply `membership` to
/// `members` (the dragged non-frame elements), grow the affected frames to fit their
/// members, and bring the moved non-frame elements to the front if `raise`.
/// `None` if nothing changes.
pub fn commit_move(
    board: &Board,
    moving: &[ItemId],
    members: &[ItemId],
    delta: Vec2,
    membership: Membership,
    raise: bool,
) -> Option<Command> {
    let mut sim = board.clone();
    let mut cmds = Vec::new();
    let mut push = |sim: &mut Board, cmd: Command| -> Option<()> {
        sim.apply(cmd.clone()).ok()?;
        cmds.push(cmd);
        Some(())
    };
    if delta != Vec2::ZERO && !moving.is_empty() {
        push(
            &mut sim,
            Command::Move {
                ids: moving.to_vec(),
                delta,
            },
        )?;
    }

    // Membership of the dragged (non-frame) elements.
    let members: Vec<ItemId> = members
        .iter()
        .copied()
        .filter(|&m| sim.item(m).is_some_and(|i| i.as_frame().is_none()))
        .collect();
    let target = match membership {
        Membership::Join(f) if sim.item(f).is_some_and(|i| i.as_frame().is_some()) => Some(f),
        _ => None,
    };
    let changed: Vec<Item> = members
        .iter()
        .filter_map(|&m| sim.item(m))
        .filter_map(|it| {
            let new = match membership {
                Membership::Keep => it.frame,
                Membership::Join(_) => target.or(it.frame),
                Membership::Leave => None,
            };
            (new != it.frame).then(|| {
                let mut it = it.clone();
                it.frame = new;
                it
            })
        })
        .collect();
    if !changed.is_empty() {
        push(&mut sim, Command::Replace(changed))?;
    }

    // Grow the frames the dragged elements now belong to.
    let mut frames: Vec<ItemId> = Vec::new();
    for &m in &members {
        if let Some(f) = sim.item(m).and_then(|it| live_frame(&sim, it))
            && !frames.contains(&f)
        {
            frames.push(f);
        }
    }
    let grown: Vec<Item> = frames
        .iter()
        .filter_map(|&f| {
            let frame = sim.item(f)?;
            let content = sim.bounds_of(&sim.contents_of_frame(f))?;
            let g = expanded(frame, content);
            (g != *frame).then_some(g)
        })
        .collect();
    if !grown.is_empty() {
        push(&mut sim, Command::Replace(grown))?;
    }

    if raise {
        let lift: Vec<ItemId> = moving
            .iter()
            .copied()
            .filter(|&i| sim.item(i).is_some_and(|it| it.as_frame().is_none()))
            .collect();
        let order = sim.order_bring_to_front(&lift);
        if !order.iter().eq(sim.items().iter().map(|i| &i.id)) {
            push(&mut sim, Command::Reorder(order))?;
        }
    }

    match cmds.len() {
        0 => None,
        1 => cmds.pop(),
        _ => Some(Command::Batch(cmds)),
    }
}

/// Pack frame `id`'s members inside it (towards `aspect`) and fit the frame exactly around
/// them, as one undo step. `None` without members.
pub fn arrange_in_frame(board: &Board, id: ItemId, aspect: f64) -> Option<Command> {
    let frame = board.item(id).filter(|f| f.as_frame().is_some())?;
    let f = frame.as_frame()?;
    let members: Vec<&Item> = board
        .contents_of_frame(id)
        .iter()
        .filter_map(|&m| board.item(m))
        .collect();
    if members.is_empty() {
        return None;
    }
    let sizes: Vec<Vec2> = members.iter().map(|m| m.display_size()).collect();
    let (offsets, block) = crate::layout::pack_with_bounds(&sizes, padding(f), aspect);
    let origin = frame.position + Vec2::new(padding(f), padding(f) + f.header_height());
    let geoms: Vec<crate::board::Geometry> = members
        .iter()
        .zip(offsets)
        .map(|(m, o)| crate::board::Geometry {
            id: m.id,
            position: origin + o,
        })
        .collect();
    let content = Rect::from_origin_size(origin, block);
    let fitted = exactly_fitted(frame, content);
    let mut cmds = vec![Command::SetGeometry(geoms)];
    if fitted != *frame {
        cmds.push(Command::Replace(vec![fitted]));
    }
    Some(Command::Batch(cmds))
}

/// For boards from before memberships existed: if no element belongs to a frame yet, every
/// element fully inside a frame joins the smallest such frame.
pub fn assign_by_containment(items: &mut [Item]) {
    if items.iter().any(|i| i.frame.is_some()) {
        return;
    }
    let frames: Vec<(ItemId, Rect)> = items
        .iter()
        .filter(|i| i.as_frame().is_some())
        .map(|i| (i.id, i.bounds()))
        .collect();
    for it in items.iter_mut().filter(|i| i.as_frame().is_none()) {
        let b = it.bounds();
        it.frame = frames
            .iter()
            .filter(|(_, f)| f.contains(b.min) && f.contains(b.max))
            .min_by(|a, b| (a.1.width() * a.1.height()).total_cmp(&(b.1.width() * b.1.height())))
            .map(|(id, _)| *id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::AssetId;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::from_origin_size(Vec2::new(x, y), Vec2::new(w, h))
    }

    fn img(id: u64, x: f64, y: f64) -> Item {
        Item::image(
            ItemId(id),
            AssetId::from_bytes(b"x"),
            Vec2::new(x, y),
            Vec2::new(100.0, 50.0),
        )
    }

    fn frame(id: u64, r: Rect) -> Item {
        Item::frame(ItemId(id), r, "F")
    }

    fn board(items: Vec<Item>) -> Board {
        Board::from_items(items).unwrap()
    }

    fn member(mut it: Item, f: u64) -> Item {
        it.frame = Some(ItemId(f));
        it
    }

    fn apply(b: &Board, cmd: Command) -> Board {
        let mut b = b.clone();
        b.apply(cmd).unwrap();
        b
    }

    #[test]
    fn rect_around_adds_padding_and_header() {
        let f = Item::frame(ItemId(0), rect(0.0, 0.0, 1.0, 1.0), "");
        let fd = f.as_frame().unwrap();
        let (p, h) = (padding(fd), fd.header_height());
        let r = rect_around(fd, rect(100.0, 100.0, 50.0, 20.0));
        assert_eq!(
            r,
            rect(100.0 - p, 100.0 - p - h, 50.0 + 2.0 * p, 20.0 + 2.0 * p + h)
        );
    }

    #[test]
    fn expanded_only_grows() {
        let f = frame(0, rect(0.0, 0.0, 1000.0, 1000.0));
        assert_eq!(
            expanded(&f, rect(100.0, 100.0, 10.0, 10.0)).bounds(),
            f.bounds(),
            "already fits"
        );
        let grown = expanded(&f, rect(900.0, 900.0, 300.0, 300.0));
        let fd = grown.as_frame().unwrap();
        let p = padding(fd);
        assert_eq!(grown.bounds().min, Vec2::ZERO, "keeps the old top-left");
        assert_eq!(grown.bounds().max, Vec2::new(1200.0 + p, 1200.0 + p));
        let fitted = exactly_fitted(&f, rect(100.0, 100.0, 10.0, 10.0));
        assert!(fitted.bounds().width() < 100.0, "exact fit shrinks too");
    }

    #[test]
    fn membership_needs_a_live_frame() {
        let b = board(vec![
            frame(0, rect(0.0, 0.0, 10.0, 10.0)),
            member(img(1, 0.0, 0.0), 0),
            member(img(2, 0.0, 0.0), 9),
        ]);
        assert_eq!(live_frame(&b, b.item(ItemId(1)).unwrap()), Some(ItemId(0)));
        assert_eq!(
            live_frame(&b, b.item(ItemId(2)).unwrap()),
            None,
            "frame 9 doesn't exist"
        );
        assert_eq!(b.contents_of_frame(ItemId(0)), vec![ItemId(1)]);
    }

    #[test]
    fn frame_at_finds_topmost_frame_area() {
        let b = board(vec![
            frame(0, rect(0.0, 0.0, 500.0, 500.0)),
            frame(1, rect(100.0, 100.0, 100.0, 100.0)),
        ]);
        assert_eq!(frame_at(&b, Vec2::new(150.0, 150.0), &[]), Some(ItemId(1)));
        assert_eq!(
            frame_at(&b, Vec2::new(150.0, 150.0), &[ItemId(1)]),
            Some(ItemId(0))
        );
        assert_eq!(frame_at(&b, Vec2::new(600.0, 0.0), &[]), None);
    }

    #[test]
    fn create_around_fits_and_adopts_members_at_the_bottom() {
        let b = board(vec![img(1, 100.0, 100.0), img(2, 300.0, 100.0)]);
        let after = apply(
            &b,
            create_around(&b, ItemId(7), &[ItemId(1), ItemId(2)], "Group").unwrap(),
        );
        assert_eq!(after.items()[0].id, ItemId(7), "frame at the bottom");
        let f = after.item(ItemId(7)).unwrap();
        assert_eq!(f.as_frame().unwrap().title, "Group");
        let content = rect(100.0, 100.0, 300.0, 50.0);
        assert_eq!(f.bounds(), rect_around(f.as_frame().unwrap(), content));
        assert_eq!(
            after.contents_of_frame(ItemId(7)),
            vec![ItemId(1), ItemId(2)]
        );
        assert!(create_around(&b, ItemId(8), &[], "x").is_none());
    }

    #[test]
    fn toggle_effect_rules() {
        use ToggleEffect::*;
        let (a, b) = (Some(ItemId(1)), Some(ItemId(2)));
        // Not in a frame, nothing hovered: F does nothing.
        assert_eq!(toggle_effect(None, None, false), None);
        assert_eq!(toggle_effect(None, None, true), None);
        // Not in a frame, over one: F means don't join; again: join.
        assert_eq!(toggle_effect(a, None, false), Some(DontJoin));
        assert_eq!(toggle_effect(a, None, true), Some(Join));
        // In a frame, outside it: F takes them out; again: they stay.
        assert_eq!(toggle_effect(None, a, false), Some(Leave));
        assert_eq!(toggle_effect(None, a, true), Some(Stay));
        // Over their own frame: same.
        assert_eq!(toggle_effect(a, a, false), Some(Leave));
        assert_eq!(toggle_effect(a, a, true), Some(Stay));
        // In one frame, over another: F leaves both; again: join the hovered one.
        assert_eq!(toggle_effect(b, a, false), Some(Leave));
        assert_eq!(toggle_effect(b, a, true), Some(Join));
    }

    #[test]
    fn drag_membership_rules() {
        let f = Some(ItemId(3));
        assert_eq!(drag_membership(f, false), Membership::Join(ItemId(3)));
        assert_eq!(drag_membership(f, true), Membership::Leave);
        assert_eq!(drag_membership(None, false), Membership::Keep);
        assert_eq!(drag_membership(None, true), Membership::Leave);
    }

    #[test]
    fn dropping_on_a_frame_joins_and_grows_it() {
        let b = board(vec![
            frame(0, rect(0.0, 0.0, 300.0, 300.0)),
            img(1, 500.0, 0.0),
        ]);
        // Move the image so it overlaps the frame's right edge, joining the frame.
        let cmd = commit_move(
            &b,
            &[ItemId(1)],
            &[ItemId(1)],
            Vec2::new(-300.0, 100.0),
            Membership::Join(ItemId(0)),
            false,
        )
        .unwrap();
        let after = apply(&b, cmd);
        assert_eq!(after.item(ItemId(1)).unwrap().frame, Some(ItemId(0)));
        let fb = after.item(ItemId(0)).unwrap().bounds();
        let ib = after.item(ItemId(1)).unwrap().bounds();
        assert!(
            fb.contains(ib.min) && fb.contains(ib.max),
            "frame grew to fit"
        );
    }

    #[test]
    fn keep_grows_the_current_frame_and_leave_does_not() {
        let b = board(vec![
            frame(0, rect(0.0, 0.0, 300.0, 300.0)),
            member(img(1, 50.0, 100.0), 0),
        ]);
        let keep = apply(
            &b,
            commit_move(
                &b,
                &[ItemId(1)],
                &[ItemId(1)],
                Vec2::new(500.0, 0.0),
                Membership::Keep,
                false,
            )
            .unwrap(),
        );
        assert_eq!(keep.item(ItemId(1)).unwrap().frame, Some(ItemId(0)));
        assert!(keep.item(ItemId(0)).unwrap().bounds().width() > 500.0);
        let leave = apply(
            &b,
            commit_move(
                &b,
                &[ItemId(1)],
                &[ItemId(1)],
                Vec2::new(500.0, 0.0),
                Membership::Leave,
                false,
            )
            .unwrap(),
        );
        assert_eq!(leave.item(ItemId(1)).unwrap().frame, None);
        assert_eq!(
            leave.item(ItemId(0)).unwrap().bounds(),
            rect(0.0, 0.0, 300.0, 300.0)
        );
    }

    #[test]
    fn commit_move_is_one_undoable_step() {
        let b = board(vec![
            frame(0, rect(0.0, 0.0, 300.0, 300.0)),
            img(1, 500.0, 0.0),
        ]);
        let cmd = commit_move(
            &b,
            &[ItemId(1)],
            &[ItemId(1)],
            Vec2::new(-300.0, 100.0),
            Membership::Join(ItemId(0)),
            true,
        )
        .unwrap();
        let mut after = b.clone();
        let inverse = after.apply(cmd).unwrap();
        after.apply(inverse).unwrap();
        assert_eq!(after.items(), b.items());
    }

    #[test]
    fn nothing_to_do_is_none_and_frames_never_join_frames() {
        let b = board(vec![
            frame(0, rect(0.0, 0.0, 300.0, 300.0)),
            frame(1, rect(400.0, 0.0, 100.0, 100.0)),
        ]);
        assert!(commit_move(&b, &[ItemId(1)], &[], Vec2::ZERO, Membership::Keep, false).is_none());
        let after = apply(
            &b,
            commit_move(
                &b,
                &[ItemId(1)],
                &[],
                Vec2::new(-300.0, 50.0),
                Membership::Join(ItemId(0)),
                false,
            )
            .unwrap(),
        );
        assert_eq!(after.item(ItemId(1)).unwrap().frame, None);
    }

    #[test]
    fn raise_never_lifts_frames() {
        let b = board(vec![
            img(1, 0.0, 0.0),
            frame(0, rect(500.0, 0.0, 300.0, 300.0)),
            img(2, 900.0, 0.0),
        ]);
        let after = apply(
            &b,
            commit_move(
                &b,
                &[ItemId(1)],
                &[ItemId(1)],
                Vec2::new(5.0, 0.0),
                Membership::Keep,
                true,
            )
            .unwrap(),
        );
        let order: Vec<u64> = after.items().iter().map(|i| i.id.0).collect();
        assert_eq!(
            order,
            vec![0, 2, 1],
            "the moved image goes on top, the frame stays below"
        );
    }

    #[test]
    fn arrange_in_frame_packs_members_inside_and_fits_the_frame() {
        let b = board(vec![
            frame(0, rect(0.0, 0.0, 2000.0, 2000.0)),
            member(img(1, 1500.0, 1500.0), 0),
            member(img(2, 100.0, 900.0), 0),
            img(3, 5000.0, 0.0),
        ]);
        let after = apply(&b, arrange_in_frame(&b, ItemId(0), 1.0).unwrap());
        let fb = after.item(ItemId(0)).unwrap().bounds();
        for id in [1, 2] {
            let ib = after.item(ItemId(id)).unwrap().bounds();
            assert!(
                fb.contains(ib.min) && fb.contains(ib.max),
                "member {id} inside"
            );
        }
        assert!(fb.width() < 2000.0, "frame fitted to the packed members");
        assert_eq!(
            after.item(ItemId(3)).unwrap().position,
            Vec2::new(5000.0, 0.0),
            "non-members untouched"
        );
        assert!(
            arrange_in_frame(
                &board(vec![frame(0, rect(0.0, 0.0, 10.0, 10.0))]),
                ItemId(0),
                1.0
            )
            .is_none()
        );
    }

    #[test]
    fn a_deleted_frames_id_is_never_reused_after_reload() {
        let b = board(vec![img(1, 0.0, 0.0), img(2, 300.0, 0.0)]);
        let with_frame = apply(
            &b,
            create_around(&b, ItemId(3), &[ItemId(1), ItemId(2)], "F").unwrap(),
        );
        let deleted = apply(&with_frame, Command::Remove(vec![ItemId(3)]));
        // Save + reload: only the items survive (members still reference frame 3).
        let mut reloaded = Board::from_items(deleted.items().to_vec()).unwrap();
        let id = reloaded.alloc_id();
        assert!(id.0 > 3, "id {id:?} would adopt the old members");
        let mut b2 = deleted.clone();
        let mut ghost = img(9, 0.0, 0.0);
        ghost.frame = Some(ItemId(40));
        b2.apply(Command::AddItem(ghost)).unwrap();
        assert!(
            b2.alloc_id().0 > 40,
            "membership refs count for id allocation"
        );
    }

    #[test]
    fn containment_migration_only_when_no_memberships_exist() {
        let mut items = vec![
            frame(0, rect(0.0, 0.0, 1000.0, 1000.0)),
            frame(1, rect(10.0, 10.0, 400.0, 400.0)),
            img(2, 20.0, 20.0),
            img(3, 600.0, 600.0),
            img(4, 5000.0, 0.0),
        ];
        assign_by_containment(&mut items);
        let fr = |i: usize| items[i].frame;
        assert_eq!(fr(2), Some(ItemId(1)), "smallest containing frame");
        assert_eq!(fr(3), Some(ItemId(0)));
        assert_eq!(fr(4), None);
        assert_eq!(fr(1), None, "frames don't join frames");
        // Already has memberships: left alone.
        let mut items = vec![
            frame(0, rect(0.0, 0.0, 1000.0, 1000.0)),
            img(2, 20.0, 20.0),
            member(img(3, 5000.0, 0.0), 0),
        ];
        assign_by_containment(&mut items);
        assert_eq!(items[1].frame, None);
    }
}
