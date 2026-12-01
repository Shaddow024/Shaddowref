//! Self-contained M7 features. Each module owns its feature end to end.

pub mod arrange;
pub mod arrows;
pub mod click_through;
pub mod crop;
pub mod export;
pub mod frames;
pub mod help;
pub mod info_bar;
pub mod note_controls;
pub mod notes;

/// Commit any in-place editor (note text, frame title), so its text counts as a board change
/// before saving, opening, closing or applying external (IPC) changes.
pub fn finish_all_editing(canvas: &crate::canvas::CanvasWidget) {
    notes::finish_editing(canvas);
    frames::finish_editing(canvas);
}
