//! Click-through mode (Space t, `shaddowref --click-through`).
//!
//! While enabled, the window's surface has an empty input region, so the compositor sends
//! every pointer event to the windows below (handy for tracing over the board). The canvas
//! is dimmed as a reminder. Keyboard input still works while the window is focused; to turn
//! the mode off without focus, run `shaddowref --click-through`, which activates the
//! [`ACTION_NAME`] application action in the running instance.
//!
//! The state lives on the window as the [`CSS_CLASS`] style class.

use crate::canvas::CanvasWidget;
use gtk::{glib, prelude::*};
use gtk4 as gtk;

/// GApplication action (`app.toggle-click-through`) that toggles the mode.
pub const ACTION_NAME: &str = "toggle-click-through";
/// Style class marking a window that is in click-through mode.
pub const CSS_CLASS: &str = "click-through";
/// Canvas opacity while the mode is on.
const DIMMED_OPACITY: f64 = 0.6;

/// Toggle click-through for the window that contains `canvas`.
pub fn toggle(canvas: &CanvasWidget) {
    let Some(window) = canvas.root().and_downcast::<gtk::Window>() else {
        tracing::warn!("click-through: canvas is not in a window");
        return;
    };
    let enable = !window.has_css_class(CSS_CLASS);
    if enable {
        window.add_css_class(CSS_CLASS);
    } else {
        window.remove_css_class(CSS_CLASS);
    }
    canvas.set_opacity(if enable { DIMMED_OPACITY } else { 1.0 });
    apply_input_region(&window);
    tracing::info!(
        "click-through {}",
        if enable {
            "on (run `shaddowref --click-through` or press Space t to turn it off)"
        } else {
            "off"
        }
    );
}

/// Keep the input region in sync when the window's surface is (re)created, (re)mapped
/// or resized, so GTK or the compositor can't silently restore pointer input.
/// Call once per window.
pub fn install(window: &gtk::Window) {
    window.connect_realize(|window| {
        if let Some(surface) = window.surface() {
            let weak = window.downgrade();
            surface.connect_layout(move |_, _, _| {
                if let Some(window) = weak.upgrade()
                    && window.has_css_class(CSS_CLASS)
                {
                    // After GTK's own handling of the new size.
                    glib::idle_add_local_once(move || apply_input_region(&window));
                }
            });
        }
    });
    window.connect_map(apply_input_region);
}

/// Set the surface's input region from the window's state: empty (click-through) or the
/// default (`None` = the whole surface accepts input).
fn apply_input_region(window: &gtk::Window) {
    let Some(surface) = window.surface() else {
        return;
    };
    if window.has_css_class(CSS_CLASS) {
        surface.set_input_region(Some(&gtk::cairo::Region::create()));
    } else {
        surface.set_input_region(None::<&gtk::cairo::Region>);
    }
}
