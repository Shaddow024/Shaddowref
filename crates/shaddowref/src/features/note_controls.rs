//! Note controls in the info bar: font size (spin button with − / +), bold and underline toggles.
//! Shown in the info bar's `note-controls` slot while the selection is notes.
//!
//! Syncing from the selection sets widget values, which fires their change handlers; the
//! handlers therefore compare with the current selection and do nothing if it already matches.

use crate::canvas::CanvasWidget;
use crate::features::notes;
use gtk::prelude::*;
use gtk4 as gtk;
use shaddowref_core::board::NoteData;
use shaddowref_core::summary::{SelectionSummary, Tri, summarize};

const SPIN: &str = "note-font-size";
const BOLD: &str = "note-bold";
const UNDERLINE: &str = "note-underline";

fn note_summary(canvas: &CanvasWidget) -> Option<(Option<f64>, Tri, Tri)> {
    let items: Vec<_> = canvas
        .selection()
        .into_iter()
        .filter_map(|id| canvas.item(id))
        .collect();
    let refs: Vec<_> = items.iter().collect();
    match summarize(&refs) {
        SelectionSummary::Notes {
            font_size,
            bold,
            underline,
            ..
        } => Some((font_size, bold, underline)),
        _ => None,
    }
}

fn toggle(name: &str, markup: &str, tooltip: &str) -> gtk::ToggleButton {
    let t = gtk::ToggleButton::new();
    let label = gtk::Label::new(None);
    label.set_markup(markup);
    t.set_child(Some(&label));
    t.set_widget_name(name);
    t.add_css_class("flat");
    t.add_css_class("note-control");
    t.set_tooltip_text(Some(tooltip));
    t.set_focusable(false);
    t.set_focus_on_click(false);
    t.set_valign(gtk::Align::Center);
    t
}

/// Fill the info bar's `slot` with the controls.
pub fn populate(canvas: &CanvasWidget, slot: &gtk::Box) {
    let spin = gtk::SpinButton::with_range(NoteData::MIN_FONT_SIZE, NoteData::MAX_FONT_SIZE, 1.0);
    spin.set_widget_name(SPIN);
    spin.set_digits(0);
    spin.set_width_chars(3);
    spin.set_valign(gtk::Align::Center);
    spin.set_tooltip_text(Some("Font size"));
    spin.add_css_class("note-font-size");
    let bold = toggle(BOLD, "<b>B</b>", "Bold (Ctrl+B)");
    let underline = toggle(UNDERLINE, "<u>U</u>", "Underline (Ctrl+U)");

    let w = canvas.downgrade();
    spin.connect_value_changed(move |spin| {
        let Some(c) = w.upgrade() else { return };
        let value = spin.value();
        if note_summary(&c).is_some_and(|(size, ..)| size == Some(value)) {
            return; // sync from the selection, or nothing to do
        }
        notes::set_font_size(&c, value);
    });
    // Enter in the spin button applies and hands the keyboard back to the canvas.
    let w = canvas.downgrade();
    spin.connect_activate(move |_| {
        if let Some(c) = w.upgrade() {
            c.grab_focus();
        }
    });
    let w = canvas.downgrade();
    bold.connect_toggled(move |t| {
        let Some(c) = w.upgrade() else { return };
        let want = t.is_active();
        let already =
            note_summary(&c).is_some_and(|(_, b, _)| b == if want { Tri::Yes } else { Tri::No });
        if !already {
            notes::set_bold(&c, want);
            c.grab_focus();
        }
    });
    let w = canvas.downgrade();
    underline.connect_toggled(move |t| {
        let Some(c) = w.upgrade() else { return };
        let want = t.is_active();
        let already =
            note_summary(&c).is_some_and(|(_, _, u)| u == if want { Tri::Yes } else { Tri::No });
        if !already {
            notes::set_underline(&c, want);
            c.grab_focus();
        }
    });

    // The spin button brings its own − / + buttons.
    slot.append(&spin);
    slot.append(&bold);
    slot.append(&underline);
}

fn find<T: IsA<gtk::Widget>>(slot: &gtk::Box, name: &str) -> Option<T> {
    let mut child = slot.first_child();
    while let Some(w) = child {
        if w.widget_name() == name {
            return w.downcast::<T>().ok();
        }
        child = w.next_sibling();
    }
    None
}

/// Show the selection's note properties in the controls.
pub fn sync(slot: &gtk::Box, summary: &SelectionSummary) {
    let SelectionSummary::Notes {
        font_size,
        bold,
        underline,
        ..
    } = summary
    else {
        return;
    };
    if let Some(spin) = find::<gtk::SpinButton>(slot, SPIN) {
        match font_size {
            Some(size) => {
                spin.remove_css_class("partial");
                if spin.value() != *size {
                    spin.set_value(*size);
                }
            }
            // Different sizes: keep the number, mark it as not shared.
            None => spin.add_css_class("partial"),
        }
    }
    for (name, tri) in [(BOLD, bold), (UNDERLINE, underline)] {
        if let Some(t) = find::<gtk::ToggleButton>(slot, name) {
            if *tri == Tri::Mixed {
                t.add_css_class("partial");
            } else {
                t.remove_css_class("partial");
            }
            let active = *tri == Tri::Yes;
            if t.is_active() != active {
                t.set_active(active);
            }
        }
    }
}
