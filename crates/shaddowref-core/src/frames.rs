//! Frames that work like Blender's node-editor frames: elements are *members* of a frame
//! (`Item::frame`), the frame moves its members along and grows to fit them, and dragging
//! elements onto a frame adds them to it.
//!
//! Frames nest: a frame can be a member of another frame (never of itself or of one of its
//! own descendants, which `Board::apply` enforces). Moving a frame moves its whole subtree,
//! a growing frame grows its ancestors, every frame is drawn above its parent
//! ([`order_frames_above_parents`]), and the box shade alternates by depth ([`box_shade`]).

use crate::board::{Board, Command, FrameData, Item, ItemId};
use crate::geometry::{Rect, Vec2};
use std::collections::{HashMap, HashSet};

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

/// The smallest rectangle frame `id` may have: everything inside it (members and their
/// descendants) with the same padding and header as when fitting. `None` for a frame
/// without members (or if `id` isn't a frame).
pub fn content_rect(board: &Board, id: ItemId) -> Option<Rect> {
    let f = board.item(id)?.as_frame()?;
    let inside = descendants(board, id);
    let content = board.bounds_of(&inside)?;
    Some(rect_around(f, content))
}

/// The smallest size a frame can be resized to: the header plus as much body again, and
/// twice the header height wide.
pub fn min_size(f: &FrameData) -> Vec2 {
    let h = f.header_height();
    Vec2::new(2.0 * h, 2.0 * h)
}

/// The frame rectangle while dragging `handle` of `start` to world point `pointer`: the
/// grabbed side(s) follow the pointer, the others stay. Width and height change
/// independently; the rectangle never gets smaller than `min_size`, never stops
/// containing `min_rect` (the frame's [`content_rect`]), and its sides never cross.
pub fn resized_rect(
    start: Rect,
    handle: crate::edit::ResizeHandle,
    pointer: Vec2,
    min_rect: Option<Rect>,
    min_size: Vec2,
) -> Rect {
    if !(pointer.x.is_finite() && pointer.y.is_finite()) {
        return start;
    }
    let (left, top, right, bottom) = handle.sides();
    let mut out = start;
    // Each moving side: towards the pointer, but no closer to the opposite side than the
    // minimum size and never into the contents.
    if left {
        let mut limit = start.max.x - min_size.x;
        if let Some(m) = min_rect {
            limit = limit.min(m.min.x);
        }
        out.min.x = pointer.x.min(limit);
    }
    if right {
        let mut limit = start.min.x + min_size.x;
        if let Some(m) = min_rect {
            limit = limit.max(m.max.x);
        }
        out.max.x = pointer.x.max(limit);
    }
    if top {
        let mut limit = start.max.y - min_size.y;
        if let Some(m) = min_rect {
            limit = limit.min(m.min.y);
        }
        out.min.y = pointer.y.min(limit);
    }
    if bottom {
        let mut limit = start.min.y + min_size.y;
        if let Some(m) = min_rect {
            limit = limit.max(m.max.y);
        }
        out.max.y = pointer.y.max(limit);
    }
    out
}

/// The command for a finished free resize of frame `id` to `rect`, as one undo step: the
/// frame's new rectangle, plus its ancestors grown to fit it. `None` if `id` isn't a frame
/// or nothing changes. Members never move.
pub fn resize_command(board: &Board, id: ItemId, rect: Rect) -> Option<Command> {
    let frame = board.item(id).filter(|f| f.as_frame().is_some())?;
    let resized = with_rect(frame, rect);
    if resized == *frame || !resized.is_valid() {
        return None;
    }
    let mut steps = Steps::new(board);
    steps.push(Command::Replace(vec![resized]))?;
    if let Some(p) = live_frame(board, frame) {
        steps.grow(&[p]);
    }
    steps.finish()
}

/// `frame` with its rectangle set to `r` (non-frames unchanged).
pub fn with_rect(frame: &Item, r: Rect) -> Item {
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

/// Every element's live frame (see [`live_frame`]), in one pass.
fn parents(board: &Board) -> HashMap<ItemId, ItemId> {
    let frames: HashSet<ItemId> = board
        .items()
        .iter()
        .filter(|i| i.as_frame().is_some())
        .map(|i| i.id)
        .collect();
    board
        .items()
        .iter()
        .filter_map(|i| {
            i.frame
                .filter(|f| *f != i.id && frames.contains(f))
                .map(|f| (i.id, f))
        })
        .collect()
}

/// The frames `id` is in, nearest first (empty for a top-level element).
pub fn ancestors(board: &Board, id: ItemId) -> Vec<ItemId> {
    let mut out = Vec::new();
    let mut cur = board.item(id).and_then(|it| live_frame(board, it));
    // The board has no loops; the length cap only guards against bugs.
    while let Some(f) = cur
        && out.len() < board.items().len()
        && f != id
        && !out.contains(&f)
    {
        out.push(f);
        cur = board.item(f).and_then(|it| live_frame(board, it));
    }
    out
}

/// How deeply `id` is nested: 0 for a top-level element, 1 inside one frame, and so on.
pub fn frame_depth(board: &Board, id: ItemId) -> usize {
    ancestors(board, id).len()
}

/// [`frame_depth`] of every frame, in one pass (for drawing).
pub fn frame_depths(board: &Board) -> HashMap<ItemId, usize> {
    let parents = parents(board);
    let mut depths: HashMap<ItemId, usize> = HashMap::new();
    for frame in board.items().iter().filter(|i| i.as_frame().is_some()) {
        // Walk up to a frame with a known depth (or the top), then fill in on the way down.
        let mut chain = vec![frame.id];
        let mut base = 0;
        while let Some(&p) = parents.get(chain.last().unwrap_or(&frame.id)) {
            if let Some(&d) = depths.get(&p) {
                base = d + 1;
                break;
            }
            if chain.contains(&p) || chain.len() > board.items().len() {
                break; // no loops on a board; guards against bugs
            }
            chain.push(p);
        }
        for (i, id) in chain.iter().rev().enumerate() {
            depths.entry(*id).or_insert(base + i);
        }
    }
    depths
}

/// Everything inside frame `id`: its members, their members, and so on, in z-order (bottom
/// to top). Empty if `id` isn't a frame.
pub fn descendants(board: &Board, id: ItemId) -> Vec<ItemId> {
    if !board.item(id).is_some_and(|f| f.as_frame().is_some()) {
        return Vec::new();
    }
    let parents = parents(board);
    let mut children: HashMap<ItemId, Vec<ItemId>> = HashMap::new();
    for (&child, &parent) in &parents {
        children.entry(parent).or_default().push(child);
    }
    let mut found: HashSet<ItemId> = HashSet::new();
    let mut stack = vec![id];
    while let Some(f) = stack.pop() {
        for &c in children.get(&f).into_iter().flatten() {
            if c != id && found.insert(c) {
                stack.push(c);
            }
        }
    }
    board
        .items()
        .iter()
        .map(|i| i.id)
        .filter(|i| found.contains(i))
        .collect()
}

/// Whether `item` may become a member of `frame`: `frame` is a frame, and neither `item`
/// itself nor one of its descendants.
pub fn can_join(board: &Board, item: ItemId, frame: ItemId) -> bool {
    board.item(frame).is_some_and(|f| f.as_frame().is_some())
        && frame != item
        && !ancestors(board, frame).contains(&item)
}

/// The elements of `ids` that aren't inside another frame of `ids` (the ones a drag or a new
/// frame takes as a whole), in the given order.
pub fn drag_roots(board: &Board, ids: &[ItemId]) -> Vec<ItemId> {
    let mut out: Vec<ItemId> = Vec::with_capacity(ids.len());
    for &id in ids {
        if board.item(id).is_some()
            && !out.contains(&id)
            && !ancestors(board, id).iter().any(|a| ids.contains(a))
        {
            out.push(id);
        }
    }
    out
}

/// Grow `frames` to fit their members, then their parents to fit them, and so on up, on
/// `sim`. Returns the grown frames' final states (one `Replace` of them does the same to
/// the board `sim` was before), or `None` if nothing had to grow.
pub fn grow_to_fit(sim: &mut Board, frames: &[ItemId]) -> Option<Command> {
    let mut grown: Vec<Item> = Vec::new();
    let mut work: std::collections::VecDeque<ItemId> = frames.iter().copied().collect();
    // Each frame can only grow because of its subtree; the cap only guards against bugs.
    let mut budget = (sim.items().len() + 1) * (frames.len() + 1);
    while let Some(f) = work.pop_front() {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let Some(frame) = sim.item(f).filter(|i| i.as_frame().is_some()) else {
            continue;
        };
        let Some(content) = sim.bounds_of(&sim.contents_of_frame(f)) else {
            continue;
        };
        let g = expanded(frame, content);
        if g == *frame {
            continue;
        }
        let parent = live_frame(sim, &g);
        sim.apply(Command::Replace(vec![g.clone()])).ok()?;
        match grown.iter_mut().find(|i| i.id == f) {
            Some(slot) => *slot = g,
            None => grown.push(g),
        }
        if let Some(p) = parent {
            work.push_back(p);
        }
    }
    (!grown.is_empty()).then_some(Command::Replace(grown))
}

/// A z-order (bottom to top) in which every frame is above its parent frame, or `None` if
/// the board already is. A frame that is below its parent moves, with everything inside it
/// (keeping their relative order), to right above the parent.
pub fn order_frames_above_parents(board: &Board) -> Option<Vec<ItemId>> {
    let parents = parents(board);
    let is_frame = |id: &ItemId| board.item(*id).is_some_and(|i| i.as_frame().is_some());
    let original: Vec<ItemId> = board.items().iter().map(|i| i.id).collect();
    let mut order = original.clone();
    // Every step moves one subtree up and fixes at least one frame for good.
    for _ in 0..=order.len() {
        let index: HashMap<ItemId, usize> =
            order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let below_parent = order.iter().enumerate().find_map(|(i, id)| {
            let p = parents.get(id).filter(|_| is_frame(id))?;
            (index[p] > i).then_some((*id, *p))
        });
        let Some((f, p)) = below_parent else {
            break;
        };
        let mut subtree: HashSet<ItemId> = descendants(board, f).into_iter().collect();
        subtree.insert(f);
        let moved: Vec<ItemId> = order
            .iter()
            .copied()
            .filter(|i| subtree.contains(i))
            .collect();
        order.retain(|i| !subtree.contains(i));
        let at = order.iter().position(|&i| i == p)? + 1;
        order.splice(at..at, moved);
    }
    (order != original).then_some(order)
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

/// Collects commands as they're applied to a simulated board, so later steps see the
/// earlier ones; [`Steps::finish`] makes them one undo step.
struct Steps {
    sim: Board,
    cmds: Vec<Command>,
}

impl Steps {
    fn new(board: &Board) -> Self {
        Steps {
            sim: board.clone(),
            cmds: Vec::new(),
        }
    }

    fn push(&mut self, cmd: Command) -> Option<()> {
        self.sim.apply(cmd.clone()).ok()?;
        self.cmds.push(cmd);
        Some(())
    }

    /// Grow `frames` and their ancestors to fit (see [`grow_to_fit`]).
    fn grow(&mut self, frames: &[ItemId]) {
        if let Some(cmd) = grow_to_fit(&mut self.sim, frames) {
            self.cmds.push(cmd);
        }
    }

    /// Put frames above their parents again (see [`order_frames_above_parents`]).
    fn order_frames(&mut self) -> Option<()> {
        match order_frames_above_parents(&self.sim) {
            Some(order) => self.push(Command::Reorder(order)),
            None => Some(()),
        }
    }

    fn finish(mut self) -> Option<Command> {
        match self.cmds.len() {
            0 => None,
            1 => self.cmds.pop(),
            _ => Some(Command::Batch(self.cmds)),
        }
    }
}

/// A new frame `id` fitted around the elements `ids`, which become its members (elements
/// inside a selected frame stay in it). If they all belong to the same frame, the new frame
/// nests in that one (right above it in the z-order; it grows to fit); otherwise it is
/// top-level and goes to the bottom of the z-order. `None` if `ids` has no elements.
pub fn create_around(board: &Board, id: ItemId, ids: &[ItemId], title: &str) -> Option<Command> {
    let roots = drag_roots(board, ids);
    let members: Vec<&Item> = roots.iter().filter_map(|&i| board.item(i)).collect();
    let content = members
        .iter()
        .map(|i| i.bounds())
        .reduce(|a, b| a.union(&b))?;
    let first_parent = live_frame(board, members[0]);
    let parent =
        first_parent.filter(|_| members.iter().all(|m| live_frame(board, m) == first_parent));
    let mut frame = exactly_fitted(&Item::frame(id, content, title), content);
    frame.frame = parent;
    let index = parent
        .and_then(|p| board.items().iter().position(|i| i.id == p))
        .map_or(0, |i| i + 1);
    let adopted: Vec<Item> = members
        .iter()
        .map(|i| {
            let mut i = (*i).clone();
            i.frame = Some(id);
            i
        })
        .collect();
    let mut steps = Steps::new(board);
    steps.push(Command::Insert(vec![(index, frame)]))?;
    steps.push(Command::Replace(adopted))?;
    if let Some(p) = parent {
        steps.grow(&[p]);
    }
    steps.order_frames()?;
    steps.finish()
}

/// Remove `ids`. Members of a removed frame that stay move up to its nearest surviving
/// ancestor frame; without one they become top-level (their reference dangles, so undo
/// restores the grouping). One undo step.
pub fn remove(board: &Board, ids: &[ItemId]) -> Command {
    let gone: HashSet<ItemId> = ids.iter().copied().collect();
    let moved: Vec<Item> = board
        .items()
        .iter()
        .filter(|it| !gone.contains(&it.id))
        .filter_map(|it| {
            let f = live_frame(board, it).filter(|f| gone.contains(f))?;
            let heir = ancestors(board, f)
                .into_iter()
                .find(|a| !gone.contains(a))?;
            let mut it = it.clone();
            it.frame = Some(heir);
            Some(it)
        })
        .collect();
    let remove = Command::Remove(ids.to_vec());
    if moved.is_empty() {
        remove
    } else {
        Command::Batch(vec![Command::Replace(moved), remove])
    }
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
/// moves, including everything inside dragged frames) by `delta`, apply `membership` to
/// `members` (the dragged elements that may change frame: the [`drag_roots`] of the
/// selection, frames included; an element never joins itself or its own descendant), grow
/// the affected frames and their ancestors to fit, keep every frame above its parent, and
/// bring the moved non-frame elements to the front if `raise`. `None` if nothing changes.
pub fn commit_move(
    board: &Board,
    moving: &[ItemId],
    members: &[ItemId],
    delta: Vec2,
    membership: Membership,
    raise: bool,
) -> Option<Command> {
    let mut steps = Steps::new(board);
    if delta != Vec2::ZERO && !moving.is_empty() {
        steps.push(Command::Move {
            ids: moving.to_vec(),
            delta,
        })?;
    }

    // Membership of the dragged elements.
    let members: Vec<ItemId> = members
        .iter()
        .copied()
        .filter(|&m| steps.sim.item(m).is_some())
        .collect();
    let changed: Vec<Item> = members
        .iter()
        .filter_map(|&m| steps.sim.item(m))
        .filter_map(|it| {
            let new = match membership {
                Membership::Keep => it.frame,
                Membership::Join(f) if can_join(&steps.sim, it.id, f) => Some(f),
                Membership::Join(_) => it.frame,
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
        steps.push(Command::Replace(changed))?;
    }

    // Grow the frames the dragged elements now belong to (and their ancestors).
    let mut frames: Vec<ItemId> = Vec::new();
    for &m in &members {
        if let Some(f) = steps.sim.item(m).and_then(|it| live_frame(&steps.sim, it))
            && !frames.contains(&f)
        {
            frames.push(f);
        }
    }
    steps.grow(&frames);
    steps.order_frames()?;

    if raise {
        let lift: Vec<ItemId> = moving
            .iter()
            .copied()
            .filter(|&i| steps.sim.item(i).is_some_and(|it| it.as_frame().is_none()))
            .collect();
        let order = steps.sim.order_bring_to_front(&lift);
        if !order.iter().eq(steps.sim.items().iter().map(|i| &i.id)) {
            steps.push(Command::Reorder(order))?;
        }
    }
    steps.finish()
}

/// Pack frame `id`'s members inside it (towards `aspect`; member frames move as blocks with
/// everything inside them), fit the frame exactly around them and grow its ancestors if
/// needed, as one undo step. `None` without members.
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
    let mut geoms: Vec<crate::board::Geometry> = Vec::new();
    for (m, o) in members.iter().zip(offsets) {
        let position = origin + o;
        let delta = position - m.position;
        geoms.push(crate::board::Geometry { id: m.id, position });
        for d in descendants(board, m.id) {
            if let Some(it) = board.item(d) {
                geoms.push(crate::board::Geometry {
                    id: d,
                    position: it.position + delta,
                });
            }
        }
    }
    let content = Rect::from_origin_size(origin, block);
    let fitted = exactly_fitted(frame, content);
    let mut steps = Steps::new(board);
    steps.push(Command::SetGeometry(geoms))?;
    if fitted != *frame {
        steps.push(Command::Replace(vec![fitted]))?;
    }
    if let Some(p) = live_frame(board, frame) {
        steps.grow(&[p]);
    }
    steps.finish()
}

/// For boards from before memberships existed: if no element belongs to a frame yet, every
/// element fully inside a frame joins the smallest such frame. Frames join the smallest
/// strictly larger frame they're inside (so nesting can't loop).
pub fn assign_by_containment(items: &mut [Item]) {
    if items.iter().any(|i| i.frame.is_some()) {
        return;
    }
    let area = |r: &Rect| r.width() * r.height();
    let frames: Vec<(ItemId, Rect)> = items
        .iter()
        .filter(|i| i.as_frame().is_some())
        .map(|i| (i.id, i.bounds()))
        .collect();
    for it in items.iter_mut() {
        let b = it.bounds();
        let own_area = it.as_frame().map(|_| area(&b));
        it.frame = frames
            .iter()
            .filter(|(id, f)| *id != it.id && f.contains(b.min) && f.contains(b.max))
            .filter(|(_, f)| own_area.is_none_or(|a| area(f) > a))
            .min_by(|a, b| area(&a.1).total_cmp(&area(&b.1)))
            .map(|(id, _)| *id);
    }
}

/// Drop memberships until no frame is (indirectly) inside itself, for hand-edited files.
pub fn break_cycles(items: &mut [Item]) {
    while let Some(id) = crate::board::membership_cycle(items) {
        match items.iter_mut().find(|i| i.id == id) {
            Some(it) => it.frame = None,
            None => return,
        }
    }
}

/// How a frame's box is drawn: a translucent layer over whatever is below it (the canvas, or
/// the parent frame's box).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShade {
    /// White (lightens) instead of black (darkens).
    pub light: bool,
    pub alpha: f64,
}

/// Top-level frames: really dark.
const TOP_SHADE: BoxShade = BoxShade {
    light: false,
    alpha: 0.75,
};
/// Odd depths: a light veil over the dark parent, so it reads a bit lighter.
const ODD_SHADE: BoxShade = BoxShade {
    light: true,
    alpha: 0.025,
};
/// Even depths below the top: darker again, about back to the top level's shade (on a dark
/// canvas; the parent is already darkened, so it needs less than [`TOP_SHADE`]).
const EVEN_SHADE: BoxShade = BoxShade {
    light: false,
    alpha: 0.6,
};
/// How much the black/white of a box is mixed towards the frame's colour.
pub const BOX_TINT: f64 = 0.05;

/// The box shade of a frame at nesting `depth` (see [`frame_depth`]): alternating dark and
/// a bit lighter, like Blender's nested frames.
pub fn box_shade(depth: usize) -> BoxShade {
    match depth {
        0 => TOP_SHADE,
        d if d % 2 == 1 => ODD_SHADE,
        _ => EVEN_SHADE,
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
    fn nothing_to_do_is_none_and_frames_join_frames_only_as_members() {
        let b = board(vec![
            frame(0, rect(0.0, 0.0, 300.0, 300.0)),
            frame(1, rect(400.0, 0.0, 100.0, 100.0)),
        ]);
        assert!(commit_move(&b, &[ItemId(1)], &[], Vec2::ZERO, Membership::Keep, false).is_none());
        let moved = |members: &[ItemId]| {
            apply(
                &b,
                commit_move(
                    &b,
                    &[ItemId(1)],
                    members,
                    Vec2::new(-300.0, 50.0),
                    Membership::Join(ItemId(0)),
                    false,
                )
                .unwrap(),
            )
        };
        assert_eq!(moved(&[]).item(ItemId(1)).unwrap().frame, None);
        assert_eq!(
            moved(&[ItemId(1)]).item(ItemId(1)).unwrap().frame,
            Some(ItemId(0))
        );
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
        assert_eq!(fr(1), Some(ItemId(0)), "frames nest in larger frames");
        // Already has memberships: left alone.
        let mut items = vec![
            frame(0, rect(0.0, 0.0, 1000.0, 1000.0)),
            img(2, 20.0, 20.0),
            member(img(3, 5000.0, 0.0), 0),
        ];
        assign_by_containment(&mut items);
        assert_eq!(items[1].frame, None);
    }

    // ---- nesting ----

    /// 0 ⊃ 1 ⊃ 2 (frames), image 3 in 2, image 4 in 0, frame 5 top-level elsewhere.
    fn nested() -> Board {
        board(vec![
            frame(0, rect(0.0, 0.0, 1000.0, 1000.0)),
            member(frame(1, rect(100.0, 100.0, 600.0, 600.0)), 0),
            member(frame(2, rect(200.0, 200.0, 300.0, 300.0)), 1),
            member(img(3, 250.0, 300.0), 2),
            member(img(4, 800.0, 800.0), 0),
            frame(5, rect(2000.0, 0.0, 500.0, 500.0)),
        ])
    }

    fn ids(v: &[u64]) -> Vec<ItemId> {
        v.iter().map(|&i| ItemId(i)).collect()
    }

    fn order(b: &Board) -> Vec<u64> {
        b.items().iter().map(|i| i.id.0).collect()
    }

    fn inside(b: &Board, outer: u64, inner: u64) -> bool {
        let o = b.item(ItemId(outer)).unwrap().bounds();
        let i = b.item(ItemId(inner)).unwrap().bounds();
        o.contains(i.min) && o.contains(i.max)
    }

    #[test]
    fn depth_ancestors_and_descendants() {
        let b = nested();
        assert_eq!(frame_depth(&b, ItemId(0)), 0);
        assert_eq!(frame_depth(&b, ItemId(1)), 1);
        assert_eq!(frame_depth(&b, ItemId(2)), 2);
        assert_eq!(frame_depth(&b, ItemId(5)), 0);
        let all = frame_depths(&b);
        for id in [0, 1, 2, 5] {
            assert_eq!(all[&ItemId(id)], frame_depth(&b, ItemId(id)), "frame {id}");
        }
        assert!(!all.contains_key(&ItemId(3)), "frames only");
        assert_eq!(ancestors(&b, ItemId(3)), ids(&[2, 1, 0]));
        assert_eq!(descendants(&b, ItemId(0)), ids(&[1, 2, 3, 4]));
        assert_eq!(descendants(&b, ItemId(1)), ids(&[2, 3]));
        assert!(descendants(&b, ItemId(3)).is_empty(), "not a frame");
        assert!(can_join(&b, ItemId(2), ItemId(5)));
        assert!(can_join(&b, ItemId(5), ItemId(2)));
        assert!(!can_join(&b, ItemId(0), ItemId(2)), "own descendant");
        assert!(!can_join(&b, ItemId(1), ItemId(1)), "itself");
        assert!(!can_join(&b, ItemId(1), ItemId(3)), "not a frame");
        assert_eq!(drag_roots(&b, &ids(&[3, 1, 5])), ids(&[1, 5]));
    }

    #[test]
    fn dragging_a_frame_into_another_joins_grows_and_raises_it() {
        // Frame 1 (with its member 3) is below frame 5 in z-order.
        let b = board(vec![
            frame(1, rect(3000.0, 0.0, 200.0, 200.0)),
            member(img(3, 3050.0, 100.0), 1),
            frame(5, rect(0.0, 0.0, 300.0, 300.0)),
        ]);
        let (moving, _) = crate::shapes::drag_targets(&b, &ids(&[1]));
        let cmd = commit_move(
            &b,
            &moving,
            &ids(&[1]),
            Vec2::new(-2900.0, 200.0),
            Membership::Join(ItemId(5)),
            false,
        )
        .unwrap();
        let mut after = b.clone();
        let inv = after.apply(cmd).unwrap();
        assert_eq!(after.item(ItemId(1)).unwrap().frame, Some(ItemId(5)));
        assert!(
            inside(&after, 5, 1),
            "the parent grew around the child frame"
        );
        assert!(inside(&after, 1, 3), "the member moved along");
        assert_eq!(
            order(&after),
            vec![5, 1, 3],
            "child subtree right above its parent"
        );
        // One undo step.
        after.apply(inv).unwrap();
        assert_eq!(after.items(), b.items());
    }

    #[test]
    fn a_frame_never_joins_its_own_descendant() {
        let b = nested();
        let (moving, _) = crate::shapes::drag_targets(&b, &ids(&[0]));
        let after = apply(
            &b,
            commit_move(
                &b,
                &moving,
                &ids(&[0]),
                Vec2::new(10.0, 0.0),
                Membership::Join(ItemId(2)),
                false,
            )
            .unwrap(),
        );
        assert_eq!(after.item(ItemId(0)).unwrap().frame, None);
        assert_eq!(
            after.item(ItemId(3)).unwrap().position,
            Vec2::new(260.0, 300.0)
        );
    }

    #[test]
    fn growing_a_child_grows_its_ancestors() {
        let b = nested();
        // Image 3 (deep inside 2) moves far right and keeps its frame.
        let after = apply(
            &b,
            commit_move(
                &b,
                &ids(&[3]),
                &ids(&[3]),
                Vec2::new(3000.0, 0.0),
                Membership::Keep,
                false,
            )
            .unwrap(),
        );
        assert!(inside(&after, 2, 3));
        assert!(inside(&after, 1, 2));
        assert!(inside(&after, 0, 1));
    }

    #[test]
    fn create_around_frames_becomes_their_parent() {
        let b = board(vec![
            frame(1, rect(0.0, 0.0, 200.0, 200.0)),
            member(img(3, 50.0, 100.0), 1),
            frame(2, rect(500.0, 0.0, 200.0, 200.0)),
            img(4, 900.0, 0.0),
        ]);
        let after = apply(
            &b,
            create_around(&b, ItemId(9), &ids(&[1, 3, 2]), "P").unwrap(),
        );
        assert_eq!(after.item(ItemId(1)).unwrap().frame, Some(ItemId(9)));
        assert_eq!(after.item(ItemId(2)).unwrap().frame, Some(ItemId(9)));
        assert_eq!(
            after.item(ItemId(3)).unwrap().frame,
            Some(ItemId(1)),
            "stays in 1"
        );
        assert_eq!(after.item(ItemId(9)).unwrap().frame, None);
        assert!(inside(&after, 9, 1) && inside(&after, 9, 2));
        assert_eq!(order(&after)[0], 9, "new parent at the bottom");
    }

    #[test]
    fn create_around_members_of_one_frame_nests_inside_it() {
        let b = board(vec![
            img(7, 5000.0, 0.0),
            frame(0, rect(0.0, 0.0, 1000.0, 1000.0)),
            member(img(3, 100.0, 100.0), 0),
            member(img(4, 900.0, 900.0), 0),
        ]);
        let after = apply(&b, create_around(&b, ItemId(9), &ids(&[3, 4]), "").unwrap());
        assert_eq!(after.item(ItemId(9)).unwrap().frame, Some(ItemId(0)));
        assert_eq!(after.item(ItemId(3)).unwrap().frame, Some(ItemId(9)));
        assert!(inside(&after, 0, 9), "the parent grew around the new frame");
        assert_eq!(order(&after), vec![7, 0, 9, 3, 4], "right above its parent");
        // Different parents: the new frame is top-level and takes them out.
        let b = nested();
        let after = apply(&b, create_around(&b, ItemId(9), &ids(&[3, 4]), "").unwrap());
        assert_eq!(after.item(ItemId(9)).unwrap().frame, None);
        assert_eq!(after.item(ItemId(3)).unwrap().frame, Some(ItemId(9)));
    }

    #[test]
    fn removing_a_frame_hands_its_members_to_its_parent() {
        let b = nested();
        let after = apply(&b, remove(&b, &ids(&[1])));
        assert!(after.item(ItemId(1)).is_none());
        assert_eq!(after.item(ItemId(2)).unwrap().frame, Some(ItemId(0)));
        assert_eq!(after.item(ItemId(3)).unwrap().frame, Some(ItemId(2)));
        // Removing a chain: the nearest surviving ancestor takes them.
        let after = apply(&b, remove(&b, &ids(&[1, 2])));
        assert_eq!(after.item(ItemId(3)).unwrap().frame, Some(ItemId(0)));
        // A top-level frame: members become top-level (their reference dangles).
        let after = apply(&b, remove(&b, &ids(&[0])));
        assert_eq!(live_frame(&after, after.item(ItemId(1)).unwrap()), None);
        // Undo restores everything.
        let mut x = b.clone();
        let inv = x.apply(remove(&b, &ids(&[1]))).unwrap();
        x.apply(inv).unwrap();
        assert_eq!(x.items(), b.items());
    }

    #[test]
    fn arrange_in_frame_moves_member_frames_as_blocks() {
        let b = nested();
        let after = apply(&b, arrange_in_frame(&b, ItemId(0), 1.0).unwrap());
        let pos = |b: &Board, id: u64| b.item(ItemId(id)).unwrap().position;
        let d1 = pos(&after, 1) - pos(&b, 1);
        for id in [2, 3] {
            let d = pos(&after, id) - pos(&b, id);
            assert!(
                (d - d1).length() < 1e-9,
                "descendant {id} moved with its frame"
            );
        }
        assert!(inside(&after, 0, 1) && inside(&after, 0, 4));
    }

    #[test]
    fn frames_go_above_their_parents() {
        let b = board(vec![
            member(frame(1, rect(10.0, 50.0, 50.0, 50.0)), 0),
            member(img(3, 20.0, 60.0), 1),
            img(7, 900.0, 0.0),
            frame(0, rect(0.0, 0.0, 300.0, 300.0)),
            img(8, 900.0, 0.0),
        ]);
        assert_eq!(order_frames_above_parents(&b), Some(ids(&[7, 0, 1, 3, 8])));
        assert_eq!(order_frames_above_parents(&nested()), None);
    }

    #[test]
    fn cycles_in_loaded_items_are_broken() {
        let mut items = vec![
            member(frame(0, rect(0.0, 0.0, 10.0, 10.0)), 1),
            member(frame(1, rect(0.0, 0.0, 10.0, 10.0)), 0),
            member(img(2, 0.0, 0.0), 0),
        ];
        break_cycles(&mut items);
        assert!(Board::from_items(items.clone()).is_ok());
        assert_eq!(items[2].frame, Some(ItemId(0)));
    }

    // ---- free resizing ----

    use crate::edit::ResizeHandle;

    const NO_MIN: Vec2 = Vec2::new(10.0, 10.0);

    #[test]
    fn resized_rect_moves_only_the_grabbed_sides() {
        let start = rect(0.0, 0.0, 200.0, 100.0);
        let p = Vec2::new(300.0, 150.0);
        let r = |h| resized_rect(start, h, p, None, NO_MIN);
        assert_eq!(r(ResizeHandle::Right), rect(0.0, 0.0, 300.0, 100.0));
        assert_eq!(r(ResizeHandle::Bottom), rect(0.0, 0.0, 200.0, 150.0));
        assert_eq!(r(ResizeHandle::BottomRight), rect(0.0, 0.0, 300.0, 150.0));
        let q = Vec2::new(-50.0, -20.0);
        let r = |h| resized_rect(start, h, q, None, NO_MIN);
        assert_eq!(r(ResizeHandle::Left), rect(-50.0, 0.0, 250.0, 100.0));
        assert_eq!(r(ResizeHandle::Top), rect(0.0, -20.0, 200.0, 120.0));
        assert_eq!(r(ResizeHandle::TopLeft), rect(-50.0, -20.0, 250.0, 120.0));
        assert_eq!(
            resized_rect(
                start,
                ResizeHandle::TopRight,
                Vec2::new(250.0, 30.0),
                None,
                NO_MIN
            ),
            rect(0.0, 30.0, 250.0, 70.0),
            "width and height change independently"
        );
    }

    #[test]
    fn resized_rect_keeps_a_minimum_size_and_sides_never_cross() {
        let start = rect(0.0, 0.0, 200.0, 100.0);
        let min = Vec2::new(40.0, 30.0);
        assert_eq!(
            resized_rect(
                start,
                ResizeHandle::Right,
                Vec2::new(-500.0, 0.0),
                None,
                min
            ),
            rect(0.0, 0.0, 40.0, 100.0)
        );
        assert_eq!(
            resized_rect(
                start,
                ResizeHandle::TopLeft,
                Vec2::new(900.0, 900.0),
                None,
                min
            ),
            rect(160.0, 70.0, 40.0, 30.0)
        );
    }

    #[test]
    fn resized_rect_never_shrinks_below_its_contents() {
        let start = rect(0.0, 0.0, 500.0, 400.0);
        let content = rect(100.0, 50.0, 200.0, 150.0); // 100..300 x 50..200
        let r = |h, x, y| resized_rect(start, h, Vec2::new(x, y), Some(content), NO_MIN);
        assert_eq!(
            r(ResizeHandle::Right, 150.0, 0.0),
            rect(0.0, 0.0, 300.0, 400.0)
        );
        assert_eq!(
            r(ResizeHandle::Left, 250.0, 0.0),
            rect(100.0, 0.0, 400.0, 400.0)
        );
        assert_eq!(
            r(ResizeHandle::Top, 0.0, 120.0),
            rect(0.0, 50.0, 500.0, 350.0)
        );
        assert_eq!(
            r(ResizeHandle::BottomRight, 120.0, 60.0),
            rect(0.0, 0.0, 300.0, 200.0)
        );
        // Growing is free.
        assert_eq!(
            r(ResizeHandle::Right, 900.0, 0.0),
            rect(0.0, 0.0, 900.0, 400.0)
        );
        // Garbage input leaves the frame as it was.
        assert_eq!(r(ResizeHandle::Right, f64::NAN, 0.0), start);
    }

    #[test]
    fn content_rect_holds_members_and_descendants_with_header_and_padding() {
        let b = nested();
        let f0 = b.item(ItemId(0)).unwrap().as_frame().unwrap().clone();
        // Frame 0 holds frame 1 (100..700) and image 4 (800..900 x 800..850).
        let want = rect_around(&f0, rect(100.0, 100.0, 800.0, 750.0));
        assert_eq!(content_rect(&b, ItemId(0)), Some(want));
        assert_eq!(content_rect(&b, ItemId(5)), None, "no members");
        assert_eq!(content_rect(&b, ItemId(3)), None, "not a frame");
        let m = min_size(&f0);
        assert_eq!(m, Vec2::new(2.0, 2.0) * f0.header_height());
    }

    #[test]
    fn resize_command_changes_the_frame_and_grows_its_parents() {
        let b = nested();
        // Frame 2 (200..500) inside 1 (100..700) inside 0 (0..1000): grow 2 far right.
        let r = rect(200.0, 200.0, 2000.0, 300.0);
        let cmd = resize_command(&b, ItemId(2), r).unwrap();
        let mut after = b.clone();
        let inv = after.apply(cmd).unwrap();
        assert_eq!(after.item(ItemId(2)).unwrap().bounds(), r);
        assert!(inside(&after, 1, 2) && inside(&after, 0, 1), "parents grew");
        assert_eq!(
            after.item(ItemId(3)).unwrap(),
            b.item(ItemId(3)).unwrap(),
            "members don't move"
        );
        after.apply(inv).unwrap();
        assert_eq!(after.items(), b.items(), "one undo step");
        // Shrinking leaves the parents alone.
        let small = rect(240.0, 250.0, 150.0, 120.0);
        let after = apply(&b, resize_command(&b, ItemId(2), small).unwrap());
        assert_eq!(after.item(ItemId(2)).unwrap().bounds(), small);
        assert_eq!(
            after.item(ItemId(1)).unwrap().bounds(),
            b.item(ItemId(1)).unwrap().bounds()
        );
        let same = b.item(ItemId(2)).unwrap().bounds();
        assert_eq!(resize_command(&b, ItemId(2), same), None);
        assert_eq!(resize_command(&b, ItemId(3), small), None, "not a frame");
    }

    #[test]
    fn box_shades_alternate_by_depth() {
        // Composite each shade (tinted towards the default frame grey) over the one below,
        // starting at the default background.
        let bg = f64::from(0x17_u8) / 255.0;
        let grey = f64::from(FrameData::default_color().r) / 255.0;
        let over = |c: f64, s: BoxShade| {
            let base = if s.light { 1.0 } else { 0.0 };
            let base = base + (grey - base) * BOX_TINT;
            c * (1.0 - s.alpha) + base * s.alpha
        };
        let mut c = bg;
        let mut levels = Vec::new();
        for depth in 0..6 {
            c = over(c, box_shade(depth));
            levels.push(c);
        }
        assert!(levels[0] < bg * 0.5, "top level is really dark: {levels:?}");
        for d in 0..5 {
            if d % 2 == 0 {
                assert!(
                    levels[d + 1] > levels[d],
                    "depth {} lighter: {levels:?}",
                    d + 1
                );
            } else {
                assert!(
                    levels[d + 1] < levels[d],
                    "depth {} darker: {levels:?}",
                    d + 1
                );
            }
            assert!(
                levels[d + 1] < bg,
                "always darker than the canvas: {levels:?}"
            );
        }
        assert!(
            (levels[2] - levels[0]).abs() < 0.01,
            "dark again: {levels:?}"
        );
        assert!(
            (levels[3] - levels[1]).abs() < 0.01,
            "light again: {levels:?}"
        );
    }
}
