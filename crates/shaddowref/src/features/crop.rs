//! Interactive crop tool (c) and reset crop (Shift+c).
//!
//! `c` with exactly one image selected enters crop mode: the image is shown uncropped (the
//! visible part stays where it is), dimmed outside a crop frame with 4 corner and 4 edge
//! handles. Drag a handle to resize the frame, drag inside it to move it. `Enter` applies,
//! `Escape` cancels, and a click outside the image applies. While cropping, only navigation
//! (pan/zoom/frame) keys and panning with the mouse work.
//!
//! The frame is kept in world coordinates inside the full image's world rect; the math
//! (world ↔ source-normalized, applying/removing a crop in place) is in
//! `shaddowref_core::crop`. Each apply/reset is one `Command::Replace`.

use crate::canvas::CanvasWidget;
use gtk::{gdk, graphene, gsk, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::{Command, Item, ItemId};
use shaddowref_core::camera::Camera;
use shaddowref_core::crop::{self, CropHandle};
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_core::keymap::Action;

/// Smallest frame width/height while dragging (screen pixels).
const MIN_FRAME_PX: f64 = 8.0;
/// Hit radius around frame handles and edges (screen pixels).
const HANDLE_HIT_RADIUS: f64 = 10.0;
/// Side length of the drawn handles (screen pixels).
const HANDLE_SIZE: f64 = 9.0;
const ACCENT: (f32, f32, f32) = (0.35, 0.6, 1.0);

/// State of crop mode for one image.
#[derive(Debug, Clone)]
pub struct CropSession {
    pub id: ItemId,
    /// The item as it was when crop mode started. If the board's item no longer equals it,
    /// the session is dropped (see `CanvasWidget::crop_session`).
    pub original: Item,
    /// `CanvasWidget::generation` when the session started.
    pub generation: u64,
    /// The uncropped item, positioned so the current crop region stays in place.
    pub full: Item,
    /// The crop frame in world coordinates, inside `full.bounds()`.
    pub frame: Rect,
}

pub fn start(canvas: &CanvasWidget) {
    let sel = canvas.selection();
    let [id] = sel[..] else {
        tracing::info!("crop: select exactly one image (got {})", sel.len());
        return;
    };
    let Some(original) = canvas.item(id).filter(|it| it.as_image().is_some()) else {
        tracing::info!("crop: only images can be cropped");
        return;
    };
    let full = crop::uncropped(&original);
    let session = CropSession {
        id,
        frame: original.bounds(),
        full,
        original,
        generation: canvas.generation(),
    };
    canvas.replace_crop_session(Some(session));
    tracing::debug!(?id, "crop mode");
}

pub fn reset(canvas: &CanvasWidget) {
    let sel = canvas.selection();
    let items: Vec<Item> = sel
        .iter()
        .filter_map(|&id| canvas.item(id))
        .filter(|it| it.as_image().is_some_and(|img| img.look.crop.is_some()))
        .map(|it| crop::uncropped(&it))
        .collect();
    if items.is_empty() {
        tracing::debug!("reset crop: nothing cropped in the selection");
        return;
    }
    canvas.apply_command(Command::Replace(items));
}

/// Whether crop mode is active (for a still-valid image).
pub fn active(canvas: &CanvasWidget) -> bool {
    canvas.crop_session().is_some()
}

/// Leave crop mode, committing the frame as the image's crop (one undo step if it changed).
pub fn apply(canvas: &CanvasWidget) {
    let Some(s) = canvas.crop_session() else {
        return;
    };
    canvas.replace_crop_session(None);
    let new_crop = crop::world_rect_to_source(&s.original, &s.frame);
    let old_crop = s
        .original
        .as_image()
        .map_or_else(crop::unit_rect, |img| img.look.crop_or_full());
    if crop::same_crop(&new_crop, &old_crop) {
        return;
    }
    let item = crop::with_crop(&s.original, &new_crop);
    if item != s.original {
        canvas.apply_command(Command::Replace(vec![item]));
    }
}

/// Leave crop mode without changing anything.
pub fn cancel(canvas: &CanvasWidget) {
    canvas.replace_crop_session(None);
}

/// Keyboard actions that still work in crop mode (navigation only).
pub fn allows_action(action: Action) -> bool {
    action.is_scalable()
        || matches!(
            action,
            Action::ZoomReset
                | Action::FrameAll
                | Action::FrameSelection
                // Undo/redo change the item, which ends crop mode (see `crop_session`).
                | Action::Undo
                | Action::Redo
                | Action::SaveBoard
                | Action::SaveBoardAs
        )
}

fn to_screen(camera: &Camera, r: &Rect) -> Rect {
    Rect::from_origin_size(camera.world_to_screen(r.min), r.size() * camera.zoom())
}

/// A primary press at screen point `p` in crop mode: the handle it grabs and the frame at
/// the start of the drag. A press outside the image applies the crop; a press on the dimmed
/// part of the image does nothing.
pub fn press(canvas: &CanvasWidget, p: Vec2) -> Option<(CropHandle, Rect)> {
    let s = canvas.crop_session()?;
    let camera = canvas.camera();
    let frame = to_screen(&camera, &s.frame);
    if let Some(handle) = crop::handle_at(&frame, p, HANDLE_HIT_RADIUS) {
        return Some((handle, s.frame));
    }
    if !to_screen(&camera, &s.full.bounds()).contains(p) {
        apply(canvas);
    }
    None
}

/// Update the frame for a drag of `handle` by `offset` screen pixels from `start` (world).
pub fn drag_to(canvas: &CanvasWidget, handle: CropHandle, start: Rect, offset: Vec2) {
    let Some(mut s) = canvas.crop_session() else {
        return;
    };
    let zoom = canvas.camera().zoom();
    s.frame = crop::drag_frame(
        &start,
        &s.full.bounds(),
        handle,
        offset / zoom,
        MIN_FRAME_PX / zoom,
    );
    canvas.replace_crop_session(Some(s));
}

/// Put the frame back (a cancelled drag).
pub fn set_frame(canvas: &CanvasWidget, frame: Rect) {
    if let Some(mut s) = canvas.crop_session() {
        s.frame = frame;
        canvas.replace_crop_session(Some(s));
    }
}

/// Cursor for hovering screen point `p` in crop mode.
pub fn hover_cursor(canvas: &CanvasWidget, p: Vec2) -> Option<&'static str> {
    let s = canvas.crop_session()?;
    let frame = to_screen(&canvas.camera(), &s.frame);
    crop::handle_at(&frame, p, HANDLE_HIT_RADIUS).map(CropHandle::cursor)
}

fn grect(r: &Rect) -> graphene::Rect {
    graphene::Rect::new(
        r.min.x as f32,
        r.min.y as f32,
        r.width() as f32,
        r.height() as f32,
    )
}

fn outline(snapshot: &gtk::Snapshot, r: &Rect, width: f32, color: gdk::RGBA) {
    snapshot.append_border(
        &gsk::RoundedRect::from_rect(grect(r), 0.0),
        &[width; 4],
        &[color; 4],
    );
}

fn span(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect::from_origin_size(Vec2::new(x0, y0), Vec2::new(x1 - x0, y1 - y0))
}

/// Draw the session: the uncropped image, dimmed outside the frame, and the frame with handles.
pub fn draw(
    snapshot: &gtk::Snapshot,
    session: &CropSession,
    texture: Option<&gdk::Texture>,
    camera: &Camera,
    filter: gsk::ScalingFilter,
) {
    crate::canvas::render::draw_image(snapshot, &session.full, texture, camera, filter);

    let full = to_screen(camera, &session.full.bounds());
    let f = to_screen(camera, &session.frame);
    let dim = gdk::RGBA::new(0.0, 0.0, 0.0, 0.55);
    for r in [
        span(full.min.x, full.min.y, full.max.x, f.min.y),
        span(full.min.x, f.max.y, full.max.x, full.max.y),
        span(full.min.x, f.min.y, f.min.x, f.max.y),
        span(f.max.x, f.min.y, full.max.x, f.max.y),
    ] {
        if r.width() > 0.0 && r.height() > 0.0 {
            snapshot.append_color(&dim, &grect(&r));
        }
    }

    let accent = gdk::RGBA::new(ACCENT.0, ACCENT.1, ACCENT.2, 1.0);
    outline(snapshot, &full, 1.0, gdk::RGBA::new(1.0, 1.0, 1.0, 0.35));
    outline(snapshot, &f, 1.5, accent);
    for h in CropHandle::RESIZE {
        let center = h.position(&f);
        let size = Vec2::new(HANDLE_SIZE, HANDLE_SIZE);
        let r = Rect::from_origin_size(center - size / 2.0, size);
        snapshot.append_color(&gdk::RGBA::WHITE, &grect(&r));
        outline(snapshot, &r, 1.0, accent);
    }
}
