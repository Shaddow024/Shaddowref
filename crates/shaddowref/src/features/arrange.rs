//! Auto-arrange (Space l): pack images neatly, like PureRef's "arrange".
//!
//! Targets the selection if at least two images are selected, otherwise every image. Only
//! positions change (scale and look are kept), applied as one undo step.

use crate::canvas::CanvasWidget;
use shaddowref_core::board::{Command, Geometry, ImageItem};
use shaddowref_core::geometry::Rect;
use shaddowref_core::layout;

/// Space between packed images, in world units.
const GAP: f64 = 20.0;

pub fn run(canvas: &CanvasWidget) {
    let selection = canvas.selection();
    let whole_board = selection.len() < 2;
    // Board (z) order, so ties in the packing are stable regardless of click order.
    let targets: Vec<ImageItem> = canvas
        .items()
        .into_iter()
        .filter(|it| whole_board || selection.contains(&it.id))
        .collect();
    if targets.len() < 2 {
        return;
    }

    let Some(origin) = targets
        .iter()
        .map(ImageItem::bounds)
        .reduce(|a, b| a.union(&b))
        .map(|r: Rect| r.min)
    else {
        return;
    };

    let sizes: Vec<_> = targets.iter().map(ImageItem::display_size).collect();
    let viewport = canvas.viewport();
    let aspect = if viewport.x > 0.0 && viewport.y > 0.0 {
        viewport.x / viewport.y
    } else {
        1.0
    };
    let positions = layout::pack(&sizes, GAP, aspect);

    let geoms: Vec<Geometry> = targets
        .iter()
        .zip(positions)
        .map(|(it, p)| Geometry {
            id: it.id,
            position: origin + p,
            scale: it.scale,
        })
        .collect();
    tracing::debug!(count = geoms.len(), whole_board, "arrange");
    // Already arranged: don't record a no-op undo step (or mark the board dirty).
    let unchanged = targets
        .iter()
        .zip(&geoms)
        .all(|(it, g)| it.position == g.position);
    if unchanged {
        tracing::debug!("arrange: nothing moved");
        return;
    }
    canvas.apply_command(Command::SetGeometry(geoms));

    if whole_board {
        canvas.frame_all();
    }
}
