//! The background grid (`space g` toggles it). Style and spacing come from
//! `[canvas] grid_style` / `grid_size`; the toggle is runtime-only (never written to config).
//! The pure math (adaptive density, phase, snapping, colour) is in `shaddowref_core::grid`.
//!
//! Drawn with one repeat node around a single cell, so the cost doesn't depend on how many
//! dots or lines are visible. Not drawn in PNG export.

use crate::canvas::CanvasWidget;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, prelude::*};
use gtk4 as gtk;
use shaddowref_core::camera::Camera;
use shaddowref_core::config::{CanvasConfig, Color, GridStyle};
use shaddowref_core::geometry::Vec2;
use shaddowref_core::grid;

/// Opacity of grid lines over the background.
const LINE_ALPHA: f64 = 0.08;
/// Opacity of grid dots (smaller marks, so a bit stronger).
const DOT_ALPHA: f64 = 0.16;
/// Side of a grid dot (pixels).
const DOT_PX: f32 = 2.0;
/// Width of a grid line (pixels).
const LINE_PX: f32 = 1.0;

/// Flip the runtime grid visibility and redraw.
pub fn toggle(canvas: &CanvasWidget) {
    let imp = canvas.imp();
    imp.grid_toggled.set(!imp.grid_toggled.get());
    let style = grid::effective_style(canvas.config().canvas.grid_style, imp.grid_toggled.get());
    tracing::debug!(?style, "grid toggled");
    canvas.queue_draw();
}

fn rgba(c: Color) -> gdk::RGBA {
    gdk::RGBA::new(
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        c.a as f32 / 255.0,
    )
}

/// Draw the grid over the whole viewport (call right after the background).
pub(crate) fn draw(
    snapshot: &gtk::Snapshot,
    config: &CanvasConfig,
    toggled: bool,
    camera: &Camera,
    viewport: Vec2,
) {
    let style = grid::effective_style(config.grid_style, toggled);
    if style == GridStyle::None || viewport.x <= 0.0 || viewport.y <= 0.0 {
        return;
    }
    let zoom = camera.zoom();
    let Some(step) = grid::adaptive_step(config.grid_size, zoom, grid::MIN_SPACING_PX) else {
        return;
    };
    let cell = (step * zoom) as f32;
    let pan = camera.pan();
    // Screen position of the first grid point at or after the top-left corner.
    let px = (grid::phase(pan.x, step) * zoom) as f32;
    let py = (grid::phase(pan.y, step) * zoom) as f32;
    let bounds = graphene::Rect::new(0.0, 0.0, viewport.x as f32, viewport.y as f32);

    match style {
        GridStyle::Dots => {
            let color = rgba(grid::color_for(config.background, DOT_ALPHA));
            // A cell centred on a grid point, with the dot in its middle.
            let child = graphene::Rect::new(px - cell / 2.0, py - cell / 2.0, cell, cell);
            snapshot.push_repeat(&bounds, Some(&child));
            snapshot.append_color(
                &color,
                &graphene::Rect::new(px - DOT_PX / 2.0, py - DOT_PX / 2.0, DOT_PX, DOT_PX),
            );
            snapshot.pop();
        }
        GridStyle::Lines => {
            let color = rgba(grid::color_for(config.background, LINE_ALPHA));
            // A cell whose top-left corner is a grid point: its left and top edges.
            let (x, y) = (px.round(), py.round());
            let child = graphene::Rect::new(x, y, cell, cell);
            snapshot.push_repeat(&bounds, Some(&child));
            snapshot.append_color(&color, &graphene::Rect::new(x, y, LINE_PX, cell));
            snapshot.append_color(
                &color,
                &graphene::Rect::new(x + LINE_PX, y, (cell - LINE_PX).max(0.0), LINE_PX),
            );
            snapshot.pop();
        }
        GridStyle::None => {}
    }
}
