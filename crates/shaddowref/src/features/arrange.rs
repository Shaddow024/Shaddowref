//! Auto-arrange (Space l): pack images neatly, like PureRef's "arrange".
//!
//! Targets the selection if at least two images are selected, otherwise every image. Only
//! positions change (scale and look are kept), applied as one undo step.

use crate::canvas::CanvasWidget;
use shaddowref_core::board::{Command, Geometry, Item};
use shaddowref_core::geometry::Rect;
use shaddowref_core::layout;

/// Space between packed images, in world units.
const GAP: f64 = 20.0;

pub fn run(canvas: &CanvasWidget) {
    let selection = canvas.selection();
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
