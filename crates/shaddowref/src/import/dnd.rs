//! Drag-and-drop onto the canvas.

use super::{Provider, gather, resolve, supported};
use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use shaddowref_core::geometry::Vec2;

pub fn install(canvas: &CanvasWidget) {
    // No format filter: we inspect what each drop offers in `accept`.
    let target = gtk::DropTargetAsync::new(None, gdk::DragAction::COPY);

    target.connect_accept(|_, drop| {
        // Our own drags (Alt+drag an image out, `features::drag_out`) are not imports.
        if drop.drag().is_some() {
            return false;
        }
        let formats = drop.formats();
        let ok = supported(&formats);
        tracing::debug!(
            accepted = ok,
            mime_types = ?formats.mime_types(),
            actions = ?drop.actions(),
            "drag offered"
        );
        ok
    });

    let w = canvas.downgrade();
    target.connect_drag_enter(move |_, _, _, _| {
        if let Some(c) = w.upgrade() {
            c.set_drop_hover(true);
        }
        gdk::DragAction::COPY
    });

    target.connect_drag_motion(|_, _, _, _| gdk::DragAction::COPY);

    let w = canvas.downgrade();
    target.connect_drag_leave(move |_, _| {
        if let Some(c) = w.upgrade() {
            c.set_drop_hover(false);
        }
    });

    let w = canvas.downgrade();
    target.connect_drop(move |_, drop, x, y| {
        let Some(canvas) = w.upgrade() else {
            return false;
        };
        canvas.set_drop_hover(false);
        let at = canvas.screen_to_world(Vec2::new(x, y));
        let cfg = canvas.config().import;
        let drop = drop.clone();
        let placeholder = canvas.add_placeholder(at);
        let generation = canvas.generation();
        glib::spawn_future_local(async move {
            let provider = Provider::Drop(drop.clone());
            let payloads = gather(&provider).await;
            // Release the source app before slow work (downloads, decoding).
            drop.finish(if payloads.is_empty() {
                gdk::DragAction::empty()
            } else {
                gdk::DragAction::COPY
            });
            let imgs = resolve(payloads, &cfg).await;
            canvas.remove_placeholder(placeholder);
            canvas.add_images_at(&imgs, at, generation);
        });
        true
    });

    canvas.add_controller(target);
}
