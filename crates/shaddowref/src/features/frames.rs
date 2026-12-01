//! Frames: titled rectangles that group an area. TODO: implement drawing, creation (`b`),
//! carrying contents while dragging, and title editing.

use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk::{gdk, graphene};
use gtk4 as gtk;
use shaddowref_core::board::Item;
use shaddowref_core::camera::Camera;

/// Draw a frame item. Placeholder: an outline.
pub fn draw(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let b = item.bounds();
    let tl = camera.world_to_screen(b.min);
    let size = b.size() * camera.zoom();
    let rect = graphene::Rect::new(tl.x as f32, tl.y as f32, size.x as f32, size.y as f32);
    let c = gdk::RGBA::new(0.55, 0.55, 0.55, 1.0);
    snapshot.append_border(
        &gtk::gsk::RoundedRect::from_rect(rect, 0.0),
        &[1.5; 4],
        &[c; 4],
    );
}

/// `b`: frame around the selection, or a new frame at the pointer. TODO.
pub fn add(_canvas: &CanvasWidget) {
    tracing::warn!("frames are not implemented yet");
}
