//! Arrows: drawing, the arrow tool (`a`), and endpoint handles.
//!
//! - Drawing ([`draw`]) strokes the shaft in screen space (`width × zoom`, at least
//!   [`MIN_LINE_PX`]) with round caps and fills a triangular head at `to`. The head geometry
//!   is `shaddowref_core::shapes::arrowhead`.
//! - The arrow tool is a canvas mode: the next primary drag draws an arrow (shown as the
//!   canvas "sketch" while dragging) and commits one `AddItem` on release. Space/middle
//!   panning keeps working; `Escape` leaves the mode.
//! - A lone selected arrow shows round handles on both ends instead of corner handles;
//!   dragging one previews the moved arrow and commits one `Replace` on release.

use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk::{gdk, graphene, gsk};
use gtk4 as gtk;
use shaddowref_core::board::{Command, Item, ItemId};
use shaddowref_core::camera::Camera;
use shaddowref_core::config::Color;
use shaddowref_core::geometry::Vec2;
use shaddowref_core::shapes::{self, Endpoint};

/// Thinnest line drawn, whatever the zoom (pixels).
const MIN_LINE_PX: f64 = 1.5;
/// Drags shorter than this (pixels) don't create an arrow.
pub const MIN_DRAG_PX: f64 = 6.0;
/// Radius of the endpoint handles (pixels).
const HANDLE_RADIUS: f32 = 5.5;
/// Hit radius of the endpoint handles (pixels).
const HANDLE_HIT_PX: f64 = 10.0;
/// Extra width of the selection highlight under a selected arrow (pixels).
const HIGHLIGHT_EXTRA_PX: f64 = 6.0;
const ACCENT: gdk::RGBA = gdk::RGBA::new(0.35, 0.6, 1.0, 1.0);

fn rgba(c: Color) -> gdk::RGBA {
    gdk::RGBA::new(
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
        f32::from(c.a) / 255.0,
    )
}

/// The arrow's endpoints on screen and its line width there.
fn screen_geometry(item: &Item, camera: &Camera) -> Option<(Vec2, Vec2, f64)> {
    let (from, to) = item.arrow_points()?;
    let width = (item.as_arrow()?.width * camera.zoom()).max(MIN_LINE_PX);
    Some((
        camera.world_to_screen(from),
        camera.world_to_screen(to),
        width,
    ))
}

fn line_path(a: Vec2, b: Vec2) -> gsk::Path {
    let builder = gsk::PathBuilder::new();
    builder.move_to(a.x as f32, a.y as f32);
    builder.line_to(b.x as f32, b.y as f32);
    builder.to_path()
}

fn round_stroke(width: f64) -> gsk::Stroke {
    let stroke = gsk::Stroke::new(width as f32);
    stroke.set_line_cap(gsk::LineCap::Round);
    stroke.set_line_join(gsk::LineJoin::Round);
    stroke
}

/// Draw an arrow item through `camera`: the shaft up to the head, then the filled head.
/// Width (screen px) and opacity of the dark outline around arrows.
const OUTLINE_PX: f64 = 1.25;
const OUTLINE_ALPHA: f32 = 0.55;

pub fn draw(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let Some((from, to, width)) = screen_geometry(item, camera) else {
        return;
    };
    let Some(color) = item.as_arrow().map(|a| rgba(a.color)) else {
        return;
    };
    let Some(head) = shapes::arrowhead(from, to, width) else {
        return;
    };
    let builder = gsk::PathBuilder::new();
    builder.move_to(head.tip.x as f32, head.tip.y as f32);
    builder.line_to(head.left.x as f32, head.left.y as f32);
    builder.line_to(head.right.x as f32, head.right.y as f32);
    builder.close();
    let head_path = builder.to_path();
    let has_shaft = (head.base - from).length() > 0.0;

    // A thin dark outline first, so arrows stay visible on images of any colour.
    let outline = gdk::RGBA::new(0.0, 0.0, 0.0, OUTLINE_ALPHA);
    if has_shaft {
        snapshot.append_stroke(
            &line_path(from, head.base),
            &round_stroke(width + 2.0 * OUTLINE_PX),
            &outline,
        );
    }
    snapshot.append_stroke(&head_path, &round_stroke(2.0 * OUTLINE_PX), &outline);

    if has_shaft {
        snapshot.append_stroke(&line_path(from, head.base), &round_stroke(width), &color);
    }
    snapshot.append_fill(&head_path, gsk::FillRule::Winding, &color);
}

/// Selection highlight: a wider, light stroke along the line (drawn under the arrow).
pub fn draw_highlight(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let Some((from, to, width)) = screen_geometry(item, camera) else {
        return;
    };
    let mut color = ACCENT;
    color.set_alpha(0.55);
    snapshot.append_stroke(
        &line_path(from, to),
        &round_stroke(width + HIGHLIGHT_EXTRA_PX),
        &color,
    );
}

/// The two round endpoint handles of a lone selected arrow.
pub fn draw_handles(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let Some((from, to, _)) = screen_geometry(item, camera) else {
        return;
    };
    for p in [from, to] {
        let r = HANDLE_RADIUS;
        let rect = graphene::Rect::new(p.x as f32 - r, p.y as f32 - r, 2.0 * r, 2.0 * r);
        let rounded = gsk::RoundedRect::from_rect(rect, r);
        snapshot.push_rounded_clip(&rounded);
        snapshot.append_color(&gdk::RGBA::WHITE, &rect);
        snapshot.pop();
        snapshot.append_border(&rounded, &[1.5; 4], &[ACCENT; 4]);
    }
}

// ---- endpoint handles ----

/// The selection if it is exactly one arrow.
pub fn lone_selected_arrow(canvas: &CanvasWidget) -> Option<Item> {
    match canvas.selection()[..] {
        [id] => canvas.item(id).filter(|it| it.as_arrow().is_some()),
        _ => None,
    }
}

/// The endpoint handle of the lone selected arrow under screen point `p`.
pub fn handle_at(canvas: &CanvasWidget, p: Vec2) -> Option<(ItemId, Endpoint)> {
    let item = lone_selected_arrow(canvas)?;
    let (from, to) = item.arrow_points()?;
    let end = shapes::endpoint_at(
        canvas.world_to_screen(from),
        canvas.world_to_screen(to),
        p,
        HANDLE_HIT_PX,
    )?;
    Some((item.id, end))
}

/// While dragging endpoint `end` of arrow `id`: show it at world point `p`.
pub fn drag_endpoint(canvas: &CanvasWidget, id: ItemId, end: Endpoint, p: Vec2) {
    let moved = canvas
        .item(id)
        .and_then(|it| shapes::with_endpoint_moved(&it, end, p));
    // A degenerate position keeps the previous preview.
    if moved.is_some() {
        canvas.set_sketch(moved);
    }
}

/// End of an endpoint drag: commit the previewed arrow as one step.
pub fn finish_endpoint(canvas: &CanvasWidget, id: ItemId) {
    let Some(moved) = canvas.take_sketch().filter(|s| s.id == id) else {
        return;
    };
    if canvas.item(id).is_some_and(|old| old != moved) {
        canvas.apply_command(Command::Replace(vec![moved]));
        canvas.notify_state_changed();
    }
}

// ---- the arrow tool ----

/// `a`: the next primary drag draws an arrow. `Escape` cancels.
pub fn start_tool(canvas: &CanvasWidget) {
    if crate::features::crop::active(canvas) {
        return;
    }
    canvas.set_arrow_tool(true);
}

pub fn tool_active(canvas: &CanvasWidget) -> bool {
    canvas.arrow_tool()
}

/// Leave the arrow tool without drawing anything.
pub fn cancel_tool(canvas: &CanvasWidget) {
    canvas.take_sketch();
    canvas.set_arrow_tool(false);
}

/// While drawing: preview an arrow from world `start` to world `end`.
pub fn drag_new(canvas: &CanvasWidget, start: Vec2, end: Vec2) {
    let sketch = Item::arrow(ItemId(u64::MAX), start, end);
    canvas.set_sketch(sketch.is_valid().then_some(sketch));
}

/// Release while drawing: add the arrow (one step), select it, and leave the tool. A drag
/// shorter than [`MIN_DRAG_PX`] adds nothing and keeps the tool active.
pub fn finish_new(canvas: &CanvasWidget, start: Vec2, end: Vec2) {
    canvas.take_sketch();
    let screen_len = (canvas.world_to_screen(end) - canvas.world_to_screen(start)).length();
    if screen_len < MIN_DRAG_PX {
        return;
    }
    let item = Item::arrow(canvas.alloc_item_id(), start, end);
    if !item.is_valid() {
        return;
    }
    let id = item.id;
    canvas.apply_command(Command::AddItem(item));
    canvas.set_arrow_tool(false);
    canvas.set_selection(vec![id]);
}
