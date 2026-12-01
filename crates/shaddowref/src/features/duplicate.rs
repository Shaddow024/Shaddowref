//! Duplicate the selection (`ctrl+d`), as one undo step, and select the copies.
//!
//! The rules (frames bring their members, membership, stacking, offset, image metadata)
//! are in `shaddowref_core::duplicate`. The copies are offset by a grid-aligned step that
//! is at least a few pixels on screen at the current zoom.

use crate::canvas::CanvasWidget;
use shaddowref_core::duplicate;

pub fn run(canvas: &CanvasWidget) {
    let selection = canvas.selection();
    if selection.is_empty() {
        tracing::info!("duplicate: nothing is selected");
        return;
    }
    let board = canvas.imp_board_snapshot();
    let offset = duplicate::offset(canvas.config().canvas.grid_size, canvas.zoom());
    let now = crate::canvas::unix_now();
    let Some(dup) =
        duplicate::duplicate(&board, &selection, offset, now, || canvas.alloc_item_id())
    else {
        return;
    };
    canvas.apply_command(dup.command);
    tracing::info!("duplicated {} element(s)", dup.copies.len());
    canvas.set_selection(dup.copies);
}
