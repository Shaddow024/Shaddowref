//! Text controls in the info bar: font family, font size, bold / italic / underline.
//! Shown while the selection (or the note being edited) is notes or frames; they act through
//! `features::text_style`.
//!
//! Syncing from the selection sets widget values, which fires their change handlers. A
//! thread-local `SYNCING` flag makes the handlers ignore those programmatic changes, so only
//! real user input ever changes the board.

use crate::canvas::CanvasWidget;
use crate::features::{notes, text_style};
use gtk::prelude::*;
use gtk4 as gtk;
use shaddowref_core::board::NoteData;
use shaddowref_core::summary::{Shared, StyleSummary, Tri};

const FONT: &str = "text-font";
const SPIN: &str = "text-font-size";
const BOLD: &str = "text-bold";
const ITALIC: &str = "text-italic";
const UNDERLINE: &str = "text-underline";
/// First entry of the font list: the default font (`None`).
const DEFAULT_FONT_LABEL: &str = "Default font";

thread_local! {
    /// True while `sync` writes widget values (their handlers must not apply anything).
    static SYNCING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn syncing() -> bool {
    SYNCING.with(|s| s.get())
}

fn toggle(name: &str, markup: &str, tooltip: &str) -> gtk::ToggleButton {
    let t = gtk::ToggleButton::new();
    let label = gtk::Label::new(None);
    label.set_markup(markup);
    t.set_child(Some(&label));
    t.set_widget_name(name);
    t.add_css_class("flat");
    t.add_css_class("text-control");
    t.set_tooltip_text(Some(tooltip));
    t.set_focusable(false);
    t.set_focus_on_click(false);
    t.set_valign(gtk::Align::Center);
    t
}

/// Installed font families, sorted case-insensitively.
fn font_families(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    let mut names: Vec<String> = widget
        .pango_context()
        .list_families()
        .iter()
        .map(|f| f.name().to_string())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

fn font_dropdown(canvas: &CanvasWidget) -> gtk::DropDown {
    let mut entries = vec![DEFAULT_FONT_LABEL.to_owned()];
    entries.extend(font_families(canvas));
    let refs: Vec<&str> = entries.iter().map(String::as_str).collect();
    let model = gtk::StringList::new(&refs);
    let dropdown = gtk::DropDown::new(Some(model), None::<gtk::Expression>);
    dropdown.set_widget_name(FONT);
    dropdown.add_css_class("text-font");
    dropdown.set_tooltip_text(Some("Font"));
    dropdown.set_valign(gtk::Align::Center);
    // Type to search the (long) list of families.
    dropdown.set_enable_search(true);
    dropdown.set_expression(Some(gtk::PropertyExpression::new(
        gtk::StringObject::static_type(),
        None::<gtk::Expression>,
        "string",
    )));
    dropdown.set_focus_on_click(false);
    dropdown
}

/// Fill the info bar's `slot` with the controls.
pub fn populate(canvas: &CanvasWidget, slot: &gtk::Box) {
    let font = font_dropdown(canvas);
    let spin = gtk::SpinButton::with_range(NoteData::MIN_FONT_SIZE, NoteData::MAX_FONT_SIZE, 1.0);
    spin.set_widget_name(SPIN);
    spin.set_digits(0);
    spin.set_width_chars(3);
    spin.set_valign(gtk::Align::Center);
    spin.set_tooltip_text(Some("Font size"));
    spin.add_css_class("text-font-size");
    let bold = toggle(BOLD, "<b>B</b>", "Bold (Ctrl+B)");
    let italic = toggle(ITALIC, "<i>I</i>", "Italic (Ctrl+Shift+I)");
    let underline = toggle(UNDERLINE, "<u>U</u>", "Underline (Ctrl+U)");

    let w = canvas.downgrade();
    font.connect_selected_notify(move |dd| {
        if syncing() {
            return;
        }
        let Some(c) = w.upgrade() else { return };
        let Some(name) = dd
            .selected_item()
            .and_downcast::<gtk::StringObject>()
            .map(|s| s.string().to_string())
        else {
            return;
        };
        let font = (name != DEFAULT_FONT_LABEL).then_some(name);
        text_style::set_font(&c, font);
        notes::return_focus(&c);
    });

    let w = canvas.downgrade();
    spin.connect_value_changed(move |spin| {
        if syncing() {
            return;
        }
        let Some(c) = w.upgrade() else { return };
        let value = spin.value();
        // Nothing to do if everything shown already has this size.
        if text_style::summary(&c).is_some_and(|s| s.font_size == Some(value)) {
            return;
        }
        text_style::set_font_size(&c, value);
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

    for (button, set) in [
        (&bold, text_style::set_bold as fn(&CanvasWidget, bool)),
        (&italic, text_style::set_italic),
        (&underline, text_style::set_underline),
    ] {
        let w = canvas.downgrade();
        button.connect_toggled(move |t| {
            if syncing() {
                return;
            }
            let Some(c) = w.upgrade() else { return };
            set(&c, t.is_active());
            notes::return_focus(&c);
        });
    }

    slot.append(&font);
    // The spin button brings its own − / + buttons.
    slot.append(&spin);
    slot.append(&bold);
    slot.append(&italic);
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

/// Show `style` in the controls.
pub fn sync(slot: &gtk::Box, style: &StyleSummary) {
    SYNCING.with(|f| f.set(true));
    sync_widgets(slot, style);
    SYNCING.with(|f| f.set(false));
}

fn font_position(model: &gtk::StringList, family: Option<&str>) -> u32 {
    let wanted = family.unwrap_or(DEFAULT_FONT_LABEL);
    (0..model.n_items())
        .find(|&i| model.string(i).is_some_and(|s| s == wanted))
        .unwrap_or_else(|| {
            // A board font that isn't installed: list it so it can be shown (and kept).
            model.append(wanted);
            model.n_items() - 1
        })
}

fn sync_widgets(slot: &gtk::Box, style: &StyleSummary) {
    if let Some(dd) = find::<gtk::DropDown>(slot, FONT)
        && let Some(model) = dd.model().and_downcast::<gtk::StringList>()
    {
        match &style.font {
            Shared::All(font) => {
                dd.remove_css_class("partial");
                let pos = font_position(&model, font.as_deref());
                if dd.selected() != pos {
                    dd.set_selected(pos);
                }
            }
            // Different fonts: show nothing selected.
            Shared::Mixed => {
                dd.add_css_class("partial");
                dd.set_selected(gtk::INVALID_LIST_POSITION);
            }
        }
    }
    if let Some(spin) = find::<gtk::SpinButton>(slot, SPIN) {
        match style.font_size {
            Some(size) => {
                spin.remove_css_class("partial");
                if spin.value() != size {
                    spin.set_value(size);
                }
            }
            // Different sizes: keep the number, mark it as not shared.
            None => spin.add_css_class("partial"),
        }
    }
    for (name, tri) in [
        (BOLD, style.bold),
        (ITALIC, style.italic),
        (UNDERLINE, style.underline),
    ] {
        if let Some(t) = find::<gtk::ToggleButton>(slot, name) {
            if tri == Tri::Mixed {
                t.add_css_class("partial");
            } else {
                t.remove_css_class("partial");
            }
            let active = tri == Tri::Yes;
            if t.is_active() != active {
                t.set_active(active);
            }
        }
    }
}
