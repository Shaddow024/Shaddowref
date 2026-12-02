//! Drag an image out of the canvas into other programs: Alt + left-drag on an image.
//!
//! The canvas's own drag gesture (`canvas::input`) ignores Alt-presses on images, so this
//! `gtk::DragSource` gets the press. Its content is a [`content::DragContent`] provider that
//! captures the image (element, original bytes, a weak ref to the canvas) when the drag
//! starts and produces data **lazily**, only when a drop target asks for a format:
//!
//! - A file (`text/uri-list`, the Flatpak file-transfer portal, … — everything GDK can
//!   serialize a `gdk::FileList` to). On the first request the file is written to
//!   `$XDG_RUNTIME_DIR/shaddowref-drag/<key>/<name>` (see `transfer::drag_file`): the
//!   original bytes of an unmodified image, or for a cropped/rotated/flipped/grayscale image
//!   a PNG of its look (rendered on the UI thread, encoded and written on a worker thread).
//!   GDK then formats the file list for the target. Later or concurrent requests during the
//!   same drag reuse that one file; writes go through a unique temp file + rename. Without
//!   `$XDG_RUNTIME_DIR` no file formats are offered (never litter real disk). The files are
//!   left there: they're named by content, some targets (e.g. browser uploads) read the file
//!   after the drop, and `$XDG_RUNTIME_DIR` is cleared at logout.
//! - The original bytes as `image/<type>` (unmodified images only).
//! - The image as a texture, which GDK serializes to `image/png` etc. off the UI thread
//!   (an edited image is rendered once, on first request).
//!
//! Nothing is rendered or written when the drag starts or if no target asks for data.
//! Drops back onto our own canvas are ignored by `import::dnd`.

mod content;

use crate::canvas::CanvasWidget;
use crate::canvas::render::draw_item;
use gtk::{gdk, graphene, gsk, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::Item;
use shaddowref_core::camera::Camera;
use shaddowref_core::geometry::Vec2;
use std::cell::Cell;
use std::rc::Rc;

/// Longest side of the drag icon (pixels).
const ICON_PX: f64 = 160.0;

/// The image at screen point `p`, if the topmost element there is an image.
pub fn image_at(canvas: &CanvasWidget, p: Vec2) -> Option<Item> {
    let world = canvas.screen_to_world(p);
    let id = canvas
        .imp_board_snapshot()
        .hit_test(world, canvas.hit_tolerance())?;
    canvas.item(id).filter(|it| it.as_image().is_some())
}

pub fn install(canvas: &CanvasWidget) {
    let source = gtk::DragSource::new();
    source.set_button(gdk::BUTTON_PRIMARY);
    source.set_actions(gdk::DragAction::COPY);

    // Alt has to be held at the press; `prepare` runs later, once the pointer has moved.
    let alt_at_press = Rc::new(Cell::new(false));
    let alt = alt_at_press.clone();
    source.connect_begin(move |g, _| {
        alt.set(
            g.current_event_state()
                .contains(gdk::ModifierType::ALT_MASK),
        );
    });

    let w = canvas.downgrade();
    source.connect_prepare(move |source, x, y| {
        let canvas = w.upgrade()?;
        if !alt_at_press.get() {
            return None;
        }
        let item = image_at(&canvas, Vec2::new(x, y))?;
        let content = content::DragContent::new(&canvas, &item)?;
        if let Some((icon, hot)) = drag_icon(&canvas, &item, Vec2::new(x, y)) {
            source.set_icon(Some(&icon), hot.0, hot.1);
        }
        Some(content.upcast())
    });

    canvas.add_controller(source);
}

/// A small picture of `item` (with its look) and the hotspot under the pointer `p`.
fn drag_icon(canvas: &CanvasWidget, item: &Item, p: Vec2) -> Option<(gdk::Paintable, (i32, i32))> {
    let bounds = item.bounds();
    let longest = bounds.width().max(bounds.height());
    if !(longest.is_finite() && longest > 0.0) {
        return None;
    }
    let camera = Camera::new(bounds.min, ICON_PX / longest);
    let size = bounds.size() * camera.zoom();
    let snapshot = gtk::Snapshot::new();
    draw_item(
        &snapshot,
        item,
        &canvas.textures(),
        &camera,
        gsk::ScalingFilter::Trilinear,
        0,
    );
    let paintable =
        snapshot.to_paintable(Some(&graphene::Size::new(size.x as f32, size.y as f32)))?;
    let hot = camera.world_to_screen(canvas.screen_to_world(p));
    let clamp = |v: f64, max: f64| v.clamp(0.0, max).round() as i32;
    Some((paintable, (clamp(hot.x, size.x), clamp(hot.y, size.y))))
}
