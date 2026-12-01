//! Note controls in the info bar: font size (spin button with − / +), bold and underline toggles.
//! Shown in the info bar's `note-controls` slot while the selection is notes.
//!
//! Syncing from the selection sets widget values, which fires their change handlers. A
//! thread-local `SYNCING` flag makes the handlers ignore those programmatic changes, so only
//! real user input ever changes the board. While a note is being edited, the controls show
//! and change that note (its uncommitted state).

use crate::canvas::CanvasWidget;
use crate::features::notes;
use gtk::prelude::*;
use gtk4 as gtk;
use shaddowref_core::board::NoteData;
use shaddowref_core::summary::{SelectionSummary, Tri, summarize};

const SPIN: &str = "note-font-size";
const BOLD: &str = "note-bold";
const UNDERLINE: &str = "note-underline";

thread_local! {
    /// True while `sync` writes widget values (their handlers must not apply anything).
    static SYNCING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn syncing() -> bool {
    SYNCING.with(|s| s.get())
}

/// The notes the controls describe: the one being edited, else the selected elements.
fn shown_items(canvas: &CanvasWidget) -> Vec<shaddowref_core::board::Item> {
    if let Some(it) = notes::editing_item(canvas) {
        return vec![it];
    }
    canvas
        .selection()
        .into_iter()
        .filter_map(|id| canvas.item(id))
        .collect()
}

/// Summary of what the controls describe (the edited note, or the selection).
pub fn summary(canvas: &CanvasWidget) -> SelectionSummary {
    let items = shown_items(canvas);
    let refs: Vec<_> = items.iter().collect();
    summarize(&refs)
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
        if syncing() {
            return;
        }
        let Some(c) = w.upgrade() else { return };
        let value = spin.value();
        // Nothing to do if every shown note already has this size.
        if matches!(summary(&c), SelectionSummary::Notes { font_size: Some(s), .. } if s == value) {
            return;
        }
        notes::set_font_size(&c, value);
    });
    // Enter or Escape in the font-size field hands the keyboard back.
    let w = canvas.downgrade();
    spin.connect_activate(move |_| {
        if let Some(c) = w.upgrade() {
            notes::return_focus(&c);
        }
    });
    let keys = gtk::EventControllerKey::new();
    let w = canvas.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape
            && let Some(c) = w.upgrade()
        {
            notes::return_focus(&c);
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });
    spin.add_controller(keys);
    let w = canvas.downgrade();
    bold.connect_toggled(move |t| {
        if syncing() {
            return;
        }
        let Some(c) = w.upgrade() else { return };
        notes::set_bold(&c, t.is_active());
        notes::return_focus(&c);
    });
    let w = canvas.downgrade();
    underline.connect_toggled(move |t| {
        if syncing() {
            return;
        }
        let Some(c) = w.upgrade() else { return };
        notes::set_underline(&c, t.is_active());
        notes::return_focus(&c);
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
    SYNCING.with(|f| f.set(true));
    sync_widgets(slot, summary);
    SYNCING.with(|f| f.set(false));
}

fn sync_widgets(slot: &gtk::Box, summary: &SelectionSummary) {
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
