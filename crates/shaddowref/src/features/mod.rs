//! Self-contained M7 features. Each module owns its feature end to end.

pub mod arrange;
pub mod arrows;
pub mod copy;
pub mod crop;
pub mod drag_out;
pub mod duplicate;
pub mod export;
pub mod frames;
pub mod grid;
pub mod help;
pub mod info_bar;
pub mod notes;
pub mod overflow_layout;
pub mod text_controls;
pub mod text_style;

/// Commit any in-place editor (note text, frame title), so its text counts as a board change
/// before saving, opening, closing or applying external (IPC) changes.
pub fn finish_all_editing(canvas: &crate::canvas::CanvasWidget) {
    notes::finish_editing(canvas);
    frames::finish_editing(canvas);
}
