//! The info bar at the top of the window: board file name (with a `*` when there are
//! unsaved edits), a summary of the selection, and a `?` button for the help overlay.
//!
//! It never takes keyboard focus away from the canvas. It refreshes on
//! [`CanvasWidget::connect_state_changed`].

use super::overflow_layout::{OverflowLayout, RightFirstLayout};
use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk4 as gtk;
use shaddowref_core::summary::{SelectionSummary, Tri, summarize};

/// The widgets the refresh closure updates.
struct Parts {
    /// What keys do in the current drag/tool (right side, before the `?` button): key caps
    /// with short verbs, like Blender's status bar during modal operators.
    hint: gtk::Box,
    /// What `hint` shows (rebuilt only when it changes).
    shown_hint: std::cell::RefCell<Vec<crate::canvas::HintItem>>,
    file: gtk::Label,
    selection: gtk::Label,
    chips: gtk::Box,
    text_controls: gtk::Box,
    /// The `?` button: hidden while a hint shows (it's no use mid-drag).
    help: gtk::Button,
}

/// Height of the info bar in pixels (without its bottom border).
const BAR_HEIGHT: i32 = 32;

pub fn build(canvas: &CanvasWidget) -> gtk::Widget {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.add_css_class("info-bar");
    // Fixed height (see style.css: all controls are 22px). Children are centred, so the bar
    // looks the same whatever is selected.
    bar.set_size_request(-1, BAR_HEIGHT);
    // The bar itself never takes focus; its buttons are non-focusable too. (Not
    // `set_can_focus(false)`: that would also lock out the font-size field.)
    bar.set_focusable(false);
    // Minimum width 0, and the hint on the right gets its space before the left part.
    bar.set_layout_manager(Some(RightFirstLayout::new(8)));
    bar.set_overflow(gtk::Overflow::Hidden);

    // Everything left of the hint. Its minimum width is 0: entries that don't fit are dropped
    // from the end (and clipped), so what is selected never makes the window grow.
    let left = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    left.set_layout_manager(Some(OverflowLayout::new(8)));
    left.set_overflow(gtk::Overflow::Hidden);
    bar.append(&left);

    let file = gtk::Label::new(None);
    file.add_css_class("file-name");
    file.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    file.set_max_width_chars(40);
    left.append(&file);

    let sep = gtk::Separator::new(gtk::Orientation::Vertical);
    left.append(&sep);

    let selection = gtk::Label::new(None);
    selection.add_css_class("selection");
    left.append(&selection);

    // Reserved slot for the notes feature (font size / bold / underline controls).
    let text_controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    text_controls.add_css_class("text-controls");
    text_controls.set_widget_name("text-controls");
    text_controls.set_visible(false);
    text_controls.set_valign(gtk::Align::Center);
    crate::features::text_controls::populate(canvas, &text_controls);
    left.append(&text_controls);

    let chips = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    chips.add_css_class("chips");
    chips.set_valign(gtk::Align::Center);
    left.append(&chips);

    let hint = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    hint.add_css_class("modal-hint");
    hint.set_valign(gtk::Align::Center);
    hint.set_visible(false);
    // Entries that don't fit are dropped from the end (and clipped) for a `…`, so a long hint
    // can't make the window grow.
    hint.set_layout_manager(Some(OverflowLayout::new(12)));
    hint.set_overflow(gtk::Overflow::Hidden);
    bar.append(&hint);

    let help = gtk::Button::with_label("?");
    help.add_css_class("flat");
    help.add_css_class("help-button");
    help.set_tooltip_text(Some("All hotkeys (? or F1)"));
    help.set_focusable(false);
    help.set_can_focus(false);
    help.set_focus_on_click(false);
    help.set_valign(gtk::Align::Center);
    let weak = canvas.downgrade();
    help.connect_clicked(move |_| {
        if let Some(canvas) = weak.upgrade() {
            // Commit a note being edited first, so the keyboard isn't left stranded.
            crate::features::finish_all_editing(&canvas);
            canvas.grab_focus();
            crate::features::help::show(&canvas);
        }
    });
    bar.append(&help);

    let parts = std::rc::Rc::new(Parts {
        hint,
        shown_hint: Default::default(),
        file,
        selection,
        chips,
        text_controls,
        help,
    });
    refresh(canvas, &parts);

    // The canvas owns this listener; the bar's widgets don't reference the canvas, so
    // holding them here makes no cycle.
    let weak_canvas = canvas.downgrade();
    canvas.connect_state_changed(move || {
        if let Some(canvas) = weak_canvas.upgrade() {
            refresh(&canvas, &parts);
        }
    });

    bar.upcast()
}

fn refresh(canvas: &CanvasWidget, parts: &Parts) {
    // During drags and tools: a hint at the top right.
    let hint = canvas.hint().unwrap_or_default();
    if *parts.shown_hint.borrow() != hint {
        while let Some(child) = parts.hint.first_child() {
            parts.hint.remove(&child);
        }
        for (key, verb) in &hint {
            parts.hint.append(&hint_item(key, verb));
        }
        if !hint.is_empty() {
            parts.hint.append(&overflow_indicator(&hint));
        }
        parts.hint.set_visible(!hint.is_empty());
        parts.help.set_visible(hint.is_empty());
        parts.shown_hint.replace(hint);
    }

    // File name and dirty star.
    let path = canvas.file_path();
    let name = path
        .as_deref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled".to_owned());
    let star = if canvas.is_dirty() { " *" } else { "" };
    parts.file.set_text(&format!("{name}{star}"));
    parts
        .file
        .set_tooltip_text(path.as_deref().map(|p| p.display().to_string()).as_deref());

    // Selection summary.
    let items: Vec<_> = canvas
        .selection()
        .into_iter()
        .filter_map(|id| canvas.item(id))
        .collect();
    let refs: Vec<_> = items.iter().collect();
    let summary = summarize(&refs);

    while let Some(chip) = parts.chips.first_child() {
        parts.chips.remove(&chip);
    }
    parts.selection.remove_css_class("dim");
    parts.text_controls.set_visible(matches!(
        summary,
        SelectionSummary::Notes { .. } | SelectionSummary::Frames { .. }
    ));
    // Notes and frames: font, size, B / I / U (of the note being edited, if any).
    if let Some(style) = crate::features::text_style::summary(canvas) {
        crate::features::text_controls::sync(&parts.text_controls, &style);
    }

    match summary {
        SelectionSummary::Empty => {
            parts.selection.set_text("No selection");
            parts.selection.add_css_class("dim");
        }
        SelectionSummary::Images {
            count,
            flip_h,
            flip_v,
            grayscale,
            cropped,
            rotation,
            name,
            added,
        } => {
            parts.selection.set_text(&plural(count, "Image", "images"));
            // One image: the file name it came from and when it was added.
            if let Some(name) = name {
                let label = gtk::Label::new(Some(&name));
                label.add_css_class("image-name");
                label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                label.set_max_width_chars(32);
                label.set_tooltip_text(Some(&name));
                parts.chips.append(&label);
            }
            if let Some(date) = added.and_then(format_added) {
                let label = gtk::Label::new(Some(&date));
                label.add_css_class("dim");
                label.set_tooltip_text(Some("Added to the board"));
                parts.chips.append(&label);
            }
            for (tri, label) in [
                (flip_h, "Flipped H"),
                (flip_v, "Flipped V"),
                (grayscale, "Grayscale"),
                (cropped, "Cropped"),
            ] {
                add_tri_chip(&parts.chips, tri, label);
            }
            match rotation {
                Some(0) => {}
                Some(deg) => add_chip(&parts.chips, &format!("Rotated {deg}°"), false),
                None => add_chip(&parts.chips, "Rotated (some)", true),
            }
        }
        SelectionSummary::Notes { count, .. } => {
            parts.selection.set_text(&plural(count, "Note", "notes"));
        }
        SelectionSummary::Frames { count, .. } => {
            parts.selection.set_text(&plural(count, "Frame", "frames"));
        }
        SelectionSummary::Arrows { count } => {
            parts.selection.set_text(&plural(count, "Arrow", "arrows"));
        }
        SelectionSummary::Mixed { count, .. } => {
            parts.selection.set_text(&format!("{count} elements"));
        }
    }
    parts.chips.set_visible(parts.chips.first_child().is_some());
}

/// One hint entry: the key as a key cap, then what it does.
fn hint_item(key: &str, verb: &str) -> gtk::Box {
    let item = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    item.add_css_class("hint-item");
    let cap = gtk::Label::new(Some(key));
    cap.add_css_class("keycap");
    cap.set_valign(gtk::Align::Center);
    item.append(&cap);
    let label = gtk::Label::new(Some(verb));
    label.add_css_class("hint-verb");
    item.append(&label);
    item
}

/// Shown at the end of the hint when not every entry fits; its tooltip lists them all.
fn overflow_indicator(hint: &[crate::canvas::HintItem]) -> gtk::Label {
    let more = gtk::Label::new(Some("…"));
    more.add_css_class("keycap");
    more.set_widget_name(super::overflow_layout::INDICATOR_NAME);
    more.set_valign(gtk::Align::Center);
    let all: Vec<String> = hint.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    more.set_tooltip_text(Some(&all.join("\n")));
    more
}

/// When an image was added, in local time: `2026-12-01 18:05`.
fn format_added(unix: i64) -> Option<String> {
    let t = gtk::glib::DateTime::from_unix_local(unix).ok()?;
    Some(t.format("%Y-%m-%d %H:%M").ok()?.to_string())
}

/// "Image" for one, "3 images" for several.
fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        one.to_owned()
    } else {
        format!("{count} {many}")
    }
}

fn add_tri_chip(chips: &gtk::Box, tri: Tri, label: &str) {
    match tri {
        Tri::No => {}
        Tri::Yes => add_chip(chips, label, false),
        Tri::Mixed => add_chip(chips, &format!("{label} (some)"), true),
    }
}

fn add_chip(chips: &gtk::Box, text: &str, partial: bool) {
    let chip = gtk::Label::new(Some(text));
    chip.add_css_class("chip");
    if partial {
        chip.add_css_class("partial");
    }
    chips.append(&chip);
}

#[cfg(test)]
mod tests {
    use super::plural;

    #[test]
    fn plural_labels() {
        assert_eq!(plural(1, "Image", "images"), "Image");
        assert_eq!(plural(3, "Image", "images"), "3 images");
    }
}
