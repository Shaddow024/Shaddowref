//! Navigation input: pan, zoom, keyboard shortcuts.
//!
//! - Mouse wheel: zoom at cursor
//! - Touchpad two-finger scroll: pan; Ctrl+scroll or pinch: zoom
//! - Middle-drag, or Space + left-drag: pan
//! - Space tap: Helix-style space menu (`shaddowref_core::leader`)
//! - Keyboard: see `hotkeys.md` (bindings live in `shaddowref_core::keymap`)

use super::CanvasWidget;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, prelude::*};
use gtk4 as gtk;
use shaddowref_core::geometry::Vec2;
use shaddowref_core::keymap::{KeyCombo, Modifiers, Step};
use shaddowref_core::leader::Outcome;

/// Zoom sensitivity for smooth (touchpad) Ctrl+scroll, per scrolled pixel.
const SMOOTH_ZOOM_PER_PX: f64 = 0.01;

pub fn install(canvas: &CanvasWidget) {
    install_motion(canvas);
    install_scroll(canvas);
    install_pan_drag(canvas);
    install_pinch(canvas);
    install_keys(canvas);
}

fn install_motion(canvas: &CanvasWidget) {
    let motion = gtk::EventControllerMotion::new();
    let w = canvas.downgrade();
    motion.connect_motion(move |_, x, y| {
        if let Some(c) = w.upgrade() {
            c.imp().pointer.set(Some(Vec2::new(x, y)));
        }
    });
    let w = canvas.downgrade();
    motion.connect_leave(move |_| {
        if let Some(c) = w.upgrade() {
            c.imp().pointer.set(None);
        }
    });
    canvas.add_controller(motion);
}

fn install_scroll(canvas: &CanvasWidget) {
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    let w = canvas.downgrade();
    scroll.connect_scroll(move |ctrl, dx, dy| {
        let Some(c) = w.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let anchor = c.zoom_anchor();
        let ctrl_held = ctrl
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK);
        match ctrl.unit() {
            gdk::ScrollUnit::Wheel => {
                let speed = c.config().canvas.zoom_speed;
                c.zoom_at(anchor, speed.powf(-dy));
            }
            // Touchpad / smooth scrolling, deltas in surface pixels.
            _ if ctrl_held => c.zoom_at(anchor, (-dy * SMOOTH_ZOOM_PER_PX).exp()),
            _ => c.pan_by(Vec2::new(-dx, -dy)),
        }
        glib::Propagation::Stop
    });
    canvas.add_controller(scroll);
}

fn install_pan_drag(canvas: &CanvasWidget) {
    let drag = gtk::GestureDrag::new();
    drag.set_button(0); // any button; filtered in drag-begin

    let w = canvas.downgrade();
    drag.connect_drag_begin(move |g, _, _| {
        let Some(c) = w.upgrade() else { return };
        let mut leader = c.imp().leader.get();
        let is_pan = match g.current_button() {
            gdk::BUTTON_MIDDLE => true,
            gdk::BUTTON_PRIMARY => leader.is_held(),
            _ => false,
        };
        // Any click closes the space menu; Space+drag must not open it on release.
        leader.pointer_used();
        c.set_leader(leader);
        if !is_pan {
            g.set_state(gtk::EventSequenceState::Denied);
            return;
        }
        g.set_state(gtk::EventSequenceState::Claimed);
        c.imp().drag_applied.set(Vec2::ZERO);
        c.set_cursor_from_name(Some("grabbing"));
    });

    let w = canvas.downgrade();
    drag.connect_drag_update(move |_, ox, oy| {
        let Some(c) = w.upgrade() else { return };
        let offset = Vec2::new(ox, oy);
        let delta = offset - c.imp().drag_applied.replace(offset);
        c.pan_by(delta);
    });

    let w = canvas.downgrade();
    drag.connect_drag_end(move |_, _, _| {
        if let Some(c) = w.upgrade() {
            let cursor = if c.imp().leader.get().is_held() {
                Some("grab")
            } else {
                None
            };
            c.set_cursor_from_name(cursor);
        }
    });
    canvas.add_controller(drag);
}

fn install_pinch(canvas: &CanvasWidget) {
    let pinch = gtk::GestureZoom::new();
    let w = canvas.downgrade();
    pinch.connect_begin(move |_, _| {
        if let Some(c) = w.upgrade() {
            c.imp().pinch_applied.set(1.0);
        }
    });
    let w = canvas.downgrade();
    pinch.connect_scale_changed(move |g, scale| {
        let Some(c) = w.upgrade() else { return };
        let factor = scale / c.imp().pinch_applied.replace(scale);
        let anchor = g
            .bounding_box_center()
            .map(|(x, y)| Vec2::new(x, y))
            .unwrap_or_else(|| c.zoom_anchor());
        c.zoom_at(anchor, factor);
    });
    canvas.add_controller(pinch);
}

/// Turn a key event into the layout-independent combo the keymap uses.
///
/// Modifiers the layout consumed to produce the keysym are dropped, so `+` matches
/// `plus` both on layouts where it needs Shift and where it doesn't. Uppercase
/// letters become `shift+<lowercase>`.
fn key_combo(ctrl: &gtk::EventControllerKey, key: gdk::Key, state: gdk::ModifierType) -> KeyCombo {
    let consumed = ctrl
        .current_event()
        .and_then(|e| e.downcast::<gdk::KeyEvent>().ok())
        .map(|e| e.consumed_modifiers())
        .unwrap_or_else(gdk::ModifierType::empty);
    let state = state - consumed;
    let lower = key.to_lower();
    let mods = Modifiers {
        ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
        shift: state.contains(gdk::ModifierType::SHIFT_MASK) || lower != key,
        alt: state.contains(gdk::ModifierType::ALT_MASK),
        super_: state.contains(gdk::ModifierType::SUPER_MASK),
    };
    let name = lower.name().map(|n| n.to_string()).unwrap_or_default();
    KeyCombo::new(mods, &name)
}

fn install_keys(canvas: &CanvasWidget) {
    let keys = gtk::EventControllerKey::new();
    let w = canvas.downgrade();
    keys.connect_key_pressed(move |ctrl, key, _, state| {
        let Some(c) = w.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let combo = key_combo(ctrl, key, state);
        let mut leader = c.imp().leader.get();
        let outcome = if key == gdk::Key::space && combo.mods == Modifiers::default() {
            leader.space_pressed()
        } else {
            leader.key_pressed(&combo, &c.imp().keymap.borrow())
        };
        c.set_leader(leader);

        match outcome {
            Outcome::Run(action) => {
                tracing::trace!(?combo, ?action, "space menu action");
                c.run_action(action, Step::Normal);
                glib::Propagation::Stop
            }
            Outcome::Consumed => glib::Propagation::Stop,
            Outcome::Ignored => {
                let resolved = c.imp().keymap.borrow().resolve(&combo);
                match resolved {
                    Some((action, step)) => {
                        tracing::trace!(?combo, ?action, ?step, "key action");
                        c.run_action(action, step);
                        glib::Propagation::Stop
                    }
                    None => {
                        tracing::trace!(?combo, "unbound key");
                        glib::Propagation::Proceed
                    }
                }
            }
        }
    });
    let w = canvas.downgrade();
    keys.connect_key_released(move |_, key, _, _| {
        if key == gdk::Key::space
            && let Some(c) = w.upgrade()
        {
            let mut leader = c.imp().leader.get();
            leader.space_released();
            c.set_leader(leader);
        }
    });
    canvas.add_controller(keys);
}
