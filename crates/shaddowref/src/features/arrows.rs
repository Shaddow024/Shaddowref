//! Arrows: drawing, the arrow tool (`a`), endpoint handles. TODO: implement.

use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk::{gdk, graphene};
use gtk4 as gtk;
use shaddowref_core::board::Item;
use shaddowref_core::camera::Camera;

/// Draw an arrow item. Placeholder: its bounding box diagonal as a thin rect.
pub fn draw(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let Some((from, _to)) = item.arrow_points() else {
        return;
    };
    let p = camera.world_to_screen(from);
    snapshot.append_color(
        &gdk::RGBA::new(0.9, 0.7, 0.4, 1.0),
        &graphene::Rect::new(p.x as f32 - 3.0, p.y as f32 - 3.0, 6.0, 6.0),
    );
}

/// `a`: start the arrow tool. TODO.
pub fn start_tool(_canvas: &CanvasWidget) {
    tracing::warn!("arrows are not implemented yet");
}
