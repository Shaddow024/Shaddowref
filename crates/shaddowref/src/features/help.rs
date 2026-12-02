//! Full-window help overlay listing all hotkeys, generated from the live keymap.
//!
//! It is an arrow-less, autohiding `gtk::Popover` parented to the window content and sized
//! to cover the window minus a margin. A popover (an `xdg_popup` on Wayland) stays inside
//! the main window, is positioned relative to it and grabs the keyboard, so it works
//! without the compositor placing a second toplevel. A separate transient window would be
//! placed, sized and decorated (focus ring, shadow) by niri and would make
//! `app.active_window()` stop being the main window.
//!
//! Closing: Escape, `?`/F1 (whatever is bound to [`Action::ShowHelp`]), a click anywhere,
//! or calling [`show`] again while it is open.

use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use shaddowref_core::keymap::{Action, DEFAULT_BINDINGS, KeyCombo, Keymap, Modifiers};

/// Gap between the window edge and the overlay panel, in pixels.
const MARGIN: i32 = 32;
/// Padding inside the panel (matches `popover.help-overlay > contents` in style.css).
const PADDING: i32 = 20;

thread_local! {
    static OPEN: std::cell::RefCell<glib::WeakRef<gtk::Popover>> = Default::default();
}

/// Static mouse/touchpad section (mirrors "Mouse & touchpad" in hotkeys.md).
const MOUSE: &[(&str, &str)] = &[
    ("Click", "Select an element"),
    ("Shift + click", "Toggle element in selection"),
    ("Drag element", "Move selection (brings it to front)"),
    ("Shift + drag element", "Move without changing stacking"),
    ("Ctrl while moving", "Snap to the grid"),
    ("Esc / right-click while dragging", "Cancel the drag"),
    ("Drag to the window edge", "Scroll the view"),
    ("Drag empty canvas", "Rubber-band select (Shift adds)"),
    (
        "Drag corner handle",
        "Scale (images) / resize text box (notes)",
    ),
    (
        "Drag a lone frame's corner / edge",
        "Resize it freely (Ctrl snaps)",
    ),
    ("Alt + drag image", "Drag it out to another app"),
    ("Double-click note", "Edit its text"),
    ("Wheel", "Zoom at cursor"),
    ("Middle-drag", "Pan"),
    ("Space + drag", "Pan"),
    ("Two-finger scroll", "Pan (touchpad)"),
    ("Pinch / Ctrl + scroll", "Zoom at cursor"),
];

/// Show the help overlay, or close it if it is already open.
pub fn show(canvas: &CanvasWidget) {
    // A note being edited would lose the keyboard to the overlay: commit it first.
    crate::features::finish_all_editing(canvas);
    if let Some(open) = OPEN.with(|o| o.borrow().upgrade()) {
        open.popdown();
        return;
    }
    // Parent to the window content (info bar + canvas), which spans the whole window.
    let parent: gtk::Widget = canvas.parent().unwrap_or_else(|| canvas.clone().upcast());
    let (w, h) = match canvas.root() {
        Some(root) => (root.width(), root.height()),
        None => (parent.width(), parent.height()),
    };

    let popover = gtk::Popover::builder()
        .has_arrow(false)
        .autohide(true)
        .position(gtk::PositionType::Bottom)
        .build();
    popover.add_css_class("help-overlay");
    // Point at a zero-height strip `MARGIN` below the top edge: the popover is centred
    // horizontally on it and hangs below it.
    popover.set_pointing_to(Some(&gdk::Rectangle::new(0, MARGIN, parent.width(), 0)));

    let content = build_content(&canvas.keymap());
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .child(&content)
        .build();
    scroller.set_size_request(
        (w - 2 * MARGIN - 2 * PADDING).max(200),
        (h - 2 * MARGIN - 2 * PADDING).max(150),
    );
    popover.set_child(Some(&scroller));

    // A click anywhere (except on the scrollbar) closes it.
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = popover.downgrade();
    click.connect_released(move |_, _, x, y| {
        let Some(popover) = weak.upgrade() else {
            return;
        };
        let on_scrollbar = popover
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .and_then(|w| w.ancestor(gtk::Scrollbar::static_type()))
            .is_some();
        if !on_scrollbar {
            popover.popdown();
        }
    });
    popover.add_controller(click);

    // Escape is handled by GtkPopover itself; also close on the ShowHelp keys.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = popover.downgrade();
    let keymap = canvas.keymap();
    keys.connect_key_pressed(move |ctrl, key, _, state| {
        let combo = key_combo(ctrl, key, state);
        let is_help = keymap
            .lookup(&combo)
            .map(|a| a == Action::ShowHelp)
            .unwrap_or(false)
            || matches!(key, gdk::Key::F1 | gdk::Key::question | gdk::Key::Escape);
        if is_help {
            if let Some(p) = weak.upgrade() {
                p.popdown();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    popover.add_controller(keys);

    let weak_canvas = canvas.downgrade();
    popover.connect_closed(move |p| {
        OPEN.with(|o| o.replace(glib::WeakRef::new()));
        if let Some(canvas) = weak_canvas.upgrade() {
            canvas.grab_focus();
        }
        // Unparent after GTK has finished handling the close.
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });

    popover.set_parent(&parent);
    OPEN.with(|o| o.replace(popover.downgrade()));
    popover.popup();
}

fn build_content(keymap: &Keymap) -> gtk::Widget {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 10);

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let title = gtk::Label::new(Some("Hotkeys"));
    title.add_css_class("title");
    header.append(&title);
    let hint = gtk::Label::new(Some("Escape, ? or a click closes this"));
    hint.add_css_class("hint");
    hint.set_hexpand(true);
    hint.set_xalign(1.0);
    header.append(&hint);
    outer.append(&header);

    let flow = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(false)
        .min_children_per_line(1)
        .max_children_per_line(4)
        .column_spacing(28)
        .row_spacing(18)
        .valign(gtk::Align::Start)
        .build();

    for category in Action::CATEGORIES {
        let rows: Vec<(Vec<String>, Action)> = Action::ALL
            .iter()
            .filter(|a| a.category() == *category)
            .map(|&a| (keys_for(keymap, a), a))
            .filter(|(keys, _)| !keys.is_empty())
            .collect();
        if rows.is_empty() {
            continue;
        }
        let rows: Vec<(Vec<String>, String)> = rows
            .into_iter()
            .map(|(keys, a)| {
                let desc = if a.is_scalable() {
                    format!("{} ⇕", a.description())
                } else {
                    a.description().to_owned()
                };
                (keys, desc)
            })
            .collect();
        append_section(&flow, category, &rows);
    }

    let mouse: Vec<(Vec<String>, String)> = MOUSE
        .iter()
        .map(|(input, what)| (vec![(*input).to_owned()], (*what).to_owned()))
        .collect();
    append_section(&flow, "Mouse & touchpad", &mouse);
    outer.append(&flow);

    let footer = gtk::Label::new(Some(
        "⇕ Step modifiers: hold Shift for a fine step, Ctrl for a coarse step \
         (pan and zoom). Tap Space to open the space menu; space + key also works as a chord.",
    ));
    footer.add_css_class("hint");
    footer.set_wrap(true);
    footer.set_xalign(0.0);
    outer.append(&footer);

    outer.upcast()
}

fn append_section(flow: &gtk::FlowBox, title: &str, rows: &[(Vec<String>, String)]) {
    let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    section.add_css_class("section");
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("heading");
    heading.set_xalign(0.0);
    section.append(&heading);

    let grid = gtk::Grid::builder()
        .column_spacing(14)
        .row_spacing(4)
        .build();
    for (row, (keys, desc)) in rows.iter().enumerate() {
        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        for key in keys {
            let chip = gtk::Label::new(Some(key));
            chip.add_css_class("key");
            chips.append(&chip);
        }
        let label = gtk::Label::new(Some(desc));
        label.set_xalign(0.0);
        label.set_valign(gtk::Align::Center);
        grid.attach(&chips, 0, row as i32, 1, 1);
        grid.attach(&label, 1, row as i32, 1, 1);
    }
    section.append(&grid);

    let child = gtk::FlowBoxChild::new();
    child.set_child(Some(&section));
    child.set_can_focus(false);
    child.set_valign(gtk::Align::Start);
    flow.insert(&child, -1);
}

/// All keys bound to `action`: direct bindings (still active in `keymap`) and space-menu keys.
fn keys_for(keymap: &Keymap, action: Action) -> Vec<String> {
    // `Keymap` doesn't expose its direct bindings, so walk the defaults and keep the ones
    // the live keymap still maps to this action.
    let mut keys: Vec<String> = DEFAULT_BINDINGS
        .iter()
        .filter(|(_, a)| *a == action)
        .filter(|(spec, _)| {
            KeyCombo::parse(spec)
                .ok()
                .and_then(|c| keymap.lookup(&c))
                .is_some_and(|a| a == action)
        })
        .map(|(spec, _)| pretty(spec))
        .collect();
    keys.extend(
        keymap
            .leader_entries()
            .iter()
            .filter(|(_, a)| *a == action)
            .map(|(combo, _)| format!("space {}", pretty(&combo.to_string()))),
    );
    keys
}

/// Show punctuation keysyms as the character (`question` → `?`).
fn pretty(spec: &str) -> String {
    let (mods, key) = match spec.rfind('+') {
        Some(i) if i + 1 < spec.len() => spec.split_at(i + 1),
        _ => ("", spec),
    };
    let key = match key.to_ascii_lowercase().as_str() {
        "question" => "?",
        "percent" => "%",
        "plus" => "+",
        "equal" => "=",
        "minus" => "-",
        "backspace" => "Backspace",
        "return" => "Enter",
        _ => key,
    };
    format!("{mods}{key}")
}

/// Turn a key event into a keymap combo (same rule as the canvas: modifiers consumed by
/// the layout are dropped, uppercase letters become `shift+<lowercase>`).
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_keys() {
        assert_eq!(pretty("question"), "?");
        assert_eq!(pretty("ctrl+plus"), "ctrl++");
        assert_eq!(pretty("ctrl+shift+z"), "ctrl+shift+z");
        assert_eq!(pretty("Return"), "Enter");
    }

    #[test]
    fn every_action_with_a_default_binding_is_listed() {
        let km = Keymap::default();
        for (_, action) in DEFAULT_BINDINGS {
            assert!(!keys_for(&km, *action).is_empty(), "{action:?}");
        }
        assert!(keys_for(&km, Action::ImportImages).contains(&"space i".to_owned()));
        assert!(keys_for(&km, Action::ShowHelp).contains(&"?".to_owned()));
        assert!(keys_for(&km, Action::Redo).contains(&"ctrl+shift+z".to_owned()));
    }
}
