//! Text notes: creating, editing in place, rendering, styling. TODO: implement.

use gtk::prelude::*;
use gtk::{gdk, graphene};
use gtk4 as gtk;
use shaddowref_core::board::Item;
use shaddowref_core::camera::Camera;

/// Draw a note item through `camera`. Placeholder: a translucent box.
pub fn draw(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let b = item.bounds();
    let tl = camera.world_to_screen(b.min);
    let size = b.size() * camera.zoom();
    snapshot.append_color(
        &gdk::RGBA::new(1.0, 0.95, 0.6, 0.3),
        &graphene::Rect::new(tl.x as f32, tl.y as f32, size.x as f32, size.y as f32),
    );
}

use crate::canvas::CanvasWidget;

/// Space m: add a note at the pointer. TODO.
pub fn add(_canvas: &CanvasWidget) {
    tracing::warn!("notes are not implemented yet");
}

/// Enter / double-click: edit the selected note in place. TODO.
pub fn edit(_canvas: &CanvasWidget) {
    tracing::warn!("notes are not implemented yet");
}

/// Ctrl+B on selected notes. TODO.
pub fn toggle_bold(_canvas: &CanvasWidget) {
    tracing::warn!("notes are not implemented yet");
}

/// Ctrl+U on selected notes. TODO.
pub fn toggle_underline(_canvas: &CanvasWidget) {
    tracing::warn!("notes are not implemented yet");
}
