//! Auto-arrange (Space l): pack images neatly, like PureRef's "arrange".
//!
//! Targets the selection if at least two images are selected, otherwise every image. Only
//! positions change (scale and look are kept), applied as one undo step.

use crate::canvas::CanvasWidget;
use shaddowref_core::board::{Command, Geometry, Item, ItemId};
use shaddowref_core::geometry::Rect;
use shaddowref_core::layout;

/// Space between packed images, in world units.
const GAP: f64 = 20.0;

/// Arranging only frames packs each frame's members inside it (and fits the frame).
/// `None` if `ids` aren't all frames.
pub fn plan_frames(
    board: &shaddowref_core::board::Board,
    ids: &[ItemId],
    aspect: f64,
) -> Option<Option<Command>> {
    let all_frames = !ids.is_empty()
        && ids
            .iter()
            .all(|&id| board.item(id).is_some_and(|it| it.as_frame().is_some()));
    if !all_frames {
        return None;
    }
    let cmds: Vec<Command> = ids
        .iter()
        .filter_map(|&id| shaddowref_core::frames::arrange_in_frame(board, id, aspect))
        .collect();
    Some(match cmds.len() {
        0 => None,
        1 => cmds.into_iter().next(),
        _ => Some(Command::Batch(cmds)),
    })
}

pub fn run(canvas: &CanvasWidget) {
    let selection = canvas.selection();
    // Only frames selected: arrange inside them.
    if let Some(cmd) = plan_frames(
        &canvas.imp_board_snapshot(),
        &selection,
        view_aspect(canvas),
    ) {
        if let Some(cmd) = cmd {
            canvas.apply_command(cmd);
        }
        return;
    }
    let whole_board = selection.len() < 2;
    // Board (z) order, so ties in the packing are stable regardless of click order.
    let all = canvas.items();
    let chosen: Vec<Item> = all
        .iter()
        .filter(|it| whole_board || selection.contains(&it.id))
        .cloned()
        .collect();
    // Frames and arrows stay put; a whole-board arrange also keeps framed groups intact.
    let targets = shaddowref_core::layout::arrange_candidates(&all, &chosen, whole_board);
    let Some(geoms) = plan(&targets, view_aspect(canvas)) else {
        return;
    };
    tracing::debug!(count = geoms.len(), whole_board, "arrange");
    canvas.apply_command(Command::SetGeometry(geoms));

    if whole_board {
        canvas.frame_all();
    }
}

/// Aspect ratio (width / height) of the view, 1 if it has no size yet.
pub fn view_aspect(canvas: &CanvasWidget) -> f64 {
    let viewport = canvas.viewport();
    if viewport.x > 0.0 && viewport.y > 0.0 {
        viewport.x / viewport.y
    } else {
        1.0
    }
}

/// New positions that pack `targets` (in board order) towards `target_aspect`, starting at
/// their current top-left. `None` if there is nothing to do: fewer than two targets, or
/// they are already arranged (so no no-op undo step is recorded).
pub fn plan(targets: &[Item], target_aspect: f64) -> Option<Vec<Geometry>> {
    if targets.len() < 2 {
        return None;
    }
    let origin = targets
        .iter()
        .map(Item::bounds)
        .reduce(|a, b| a.union(&b))
        .map(|r: Rect| r.min)?;
    let sizes: Vec<_> = targets.iter().map(Item::display_size).collect();
    let positions = layout::pack(&sizes, GAP, target_aspect);
    let geoms: Vec<Geometry> = targets
        .iter()
        .zip(positions)
        .map(|(it, p)| Geometry {
            id: it.id,
            position: origin + p,
        })
        .collect();
    let unchanged = targets
        .iter()
        .zip(&geoms)
        .all(|(it, g)| it.position == g.position);
    if unchanged {
        tracing::debug!("arrange: nothing moved");
        return None;
    }
    Some(geoms)
}
