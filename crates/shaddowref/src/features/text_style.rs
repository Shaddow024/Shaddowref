//! Text styles of notes and frame titles: Pango fonts for drawing, and the commands behind
//! the info-bar controls and Ctrl+B / Ctrl+Shift+I / Ctrl+U.
//!
//! Styling acts on the note being edited (live, committed with the edit), otherwise on every
//! selected note and frame as one undo step. Note heights are re-fitted to their text.

use crate::canvas::CanvasWidget;
use crate::features::{frames, notes};
use gtk::pango;
use gtk4 as gtk;
use shaddowref_core::board::{Item, NoteData, TextStyle};
use shaddowref_core::notes as rules;
use shaddowref_core::summary::{SelectionSummary, StyleSummary, summarize};

/// Font for `style`, sized `size_px` (absolute pixels).
pub fn font_description(style: &TextStyle, size_px: f64) -> pango::FontDescription {
    let mut desc = pango::FontDescription::new();
    if let Some(family) = &style.font {
        desc.set_family(family);
    }
    desc.set_absolute_size(size_px * f64::from(pango::SCALE));
    desc.set_weight(if style.bold {
        pango::Weight::Bold
    } else {
        pango::Weight::Normal
    });
    desc.set_style(if style.italic {
        pango::Style::Italic
    } else {
        pango::Style::Normal
    });
    desc
}

/// Text attributes for `style` (underline).
pub fn attributes(style: &TextStyle) -> Option<pango::AttrList> {
    style.underline.then(|| {
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrInt::new_underline(pango::Underline::Single));
        attrs
    })
}

/// CSS declarations matching `style` at `size_px` (for in-place editors).
pub fn css_declarations(style: &TextStyle, size_px: f64) -> String {
    let weight = if style.bold { 700 } else { 400 };
    let italic = if style.italic { "italic" } else { "normal" };
    let family = style
        .font
        .as_deref()
        // CSS string: escape quotes and backslashes.
        .map(|f| {
            format!(
                "font-family: \"{}\";",
                f.replace('\\', "\\\\").replace('"', "\\\"")
            )
        })
        .unwrap_or_default();
    format!("font-size: {size_px}px; font-weight: {weight}; font-style: {italic}; {family}")
}

pub fn note_style(d: &NoteData) -> TextStyle {
    TextStyle {
        font_size: d.font_size,
        bold: d.bold,
        italic: d.italic,
        underline: d.underline,
        font: d.font.clone(),
    }
}

pub fn set_note_style(d: &mut NoteData, s: &TextStyle) {
    d.font_size = s.font_size;
    d.bold = s.bold;
    d.italic = s.italic;
    d.underline = s.underline;
    d.font = s.font.clone();
}

/// The elements the style controls describe: the note being edited, else the selection.
fn shown_items(canvas: &CanvasWidget) -> Vec<Item> {
    if let Some(it) = notes::editing_item(canvas) {
        return vec![it];
    }
    canvas
        .selection()
        .into_iter()
        .filter_map(|id| canvas.item(id))
        .collect()
}

/// The style the controls should show, if what they describe has text (notes or frames).
pub fn summary(canvas: &CanvasWidget) -> Option<StyleSummary> {
    let items = shown_items(canvas);
    let refs: Vec<&Item> = items.iter().collect();
    match summarize(&refs) {
        SelectionSummary::Notes { style, .. } | SelectionSummary::Frames { style, .. } => {
            Some(style)
        }
        _ => None,
    }
}

/// Apply `f` to the text style of the edited note, or of every selected note and frame.
pub fn update(canvas: &CanvasWidget, f: impl Fn(&mut TextStyle)) {
    let in_editor = notes::update_editor(canvas, |d| {
        let mut s = note_style(d);
        f(&mut s);
        set_note_style(d, &s);
    });
    if in_editor {
        return;
    }
    // A frame title being typed is committed first, so the change applies to the frame.
    frames::finish_editing(canvas);
    canvas.update_selected(|it| match it.text_style() {
        Some(mut s) => {
            f(&mut s);
            s.font_size = rules::clamp_font_size(s.font_size);
            let styled = it.with_text_style(&s);
            if styled.as_note().is_some() {
                notes::fitted(&styled)
            } else {
                styled
            }
        }
        None => it.clone(),
    });
    canvas.notify_state_changed();
}

fn current_styles(canvas: &CanvasWidget) -> Vec<TextStyle> {
    shown_items(canvas)
        .iter()
        .filter_map(Item::text_style)
        .collect()
}

/// On for all if any is off, else off.
fn toggle(canvas: &CanvasWidget, get: fn(&TextStyle) -> bool, set: fn(&mut TextStyle, bool)) {
    if let Some(on) = rules::toggle_target(current_styles(canvas).iter().map(get)) {
        update(canvas, |s| set(s, on));
    }
}

pub fn toggle_bold(canvas: &CanvasWidget) {
    toggle(canvas, |s| s.bold, |s, v| s.bold = v);
}

pub fn toggle_italic(canvas: &CanvasWidget) {
    toggle(canvas, |s| s.italic, |s, v| s.italic = v);
}

pub fn toggle_underline(canvas: &CanvasWidget) {
    toggle(canvas, |s| s.underline, |s, v| s.underline = v);
}

pub fn set_bold(canvas: &CanvasWidget, on: bool) {
    update(canvas, |s| s.bold = on);
}

pub fn set_italic(canvas: &CanvasWidget, on: bool) {
    update(canvas, |s| s.italic = on);
}

pub fn set_underline(canvas: &CanvasWidget, on: bool) {
    update(canvas, |s| s.underline = on);
}

pub fn set_font_size(canvas: &CanvasWidget, size: f64) {
    let size = rules::clamp_font_size(size);
    update(canvas, |s| s.font_size = size);
}

/// Font family; `None` = the default font.
pub fn set_font(canvas: &CanvasWidget, font: Option<String>) {
    update(canvas, |s| s.font = font.clone());
}
