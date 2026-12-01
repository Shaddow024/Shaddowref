//! Text notes: rendering, creating, editing in place, styling.
//!
//! - Rendering ([`draw`]) lays the text out with Pango in *world* units (font size and wrap
//!   width at zoom 1) and scales the result by the camera zoom, so wrapping is identical at
//!   every zoom and matches the height measured by [`fitted`].
//! - The box height always follows the text: every change (text, font size, style, width)
//!   goes through [`fitted`], which measures with Pango and stores the height in the same
//!   `Command`. The pure rules (padding, minimums, font steps) are in
//!   `shaddowref_core::notes`.
//! - Editing (`Enter`, double-click, or right after `Space m`) puts a `gtk::TextView` over the
//!   note as a child of the canvas. It is allocated at the note's *world* size with a
//!   scale transform, so its wrapping matches the rendered text; a tick callback keeps it in
//!   place while the camera moves. Edits (text and style toggles) are kept in the editor and
//!   committed as ONE command when editing ends (Escape, Ctrl+Enter, a click outside, undo):
//!   `AddItem` for a new note, `Replace` for an existing one, `Remove` if the text is empty.
//!   A new note that ends empty is never added at all.

use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use gtk4 as gtk;
use shaddowref_core::board::{Command, Item, ItemId, ItemKind, NoteData};
use shaddowref_core::camera::Camera;
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_core::keymap::Action;
use shaddowref_core::notes as rules;
use std::cell::Cell;

/// Below this on-screen font size only the panel is drawn (pixels).
const MIN_TEXT_PX: f64 = 2.0;
/// Corner radius of the panel (pixels, at most).
const PANEL_RADIUS: f32 = 6.0;
const TEXT_COLOR: gdk::RGBA = gdk::RGBA::new(0.933, 0.933, 0.933, 1.0);
const PANEL_FILL: gdk::RGBA = gdk::RGBA::new(0.08, 0.08, 0.09, 0.72);
const PANEL_BORDER: gdk::RGBA = gdk::RGBA::new(1.0, 1.0, 1.0, 0.14);
const EDIT_OUTLINE: gdk::RGBA = gdk::RGBA::new(0.35, 0.6, 1.0, 0.9);
/// CSS class of the editor; the editor's CSS provider only matches this class.
const EDITOR_CLASS: &str = "shaddowref-note-editor";
const UNDERLINE_TAG: &str = "note-underline";

thread_local! {
    /// Pango context with the default font map and the default (theme) font, independent of
    /// any visible widget so that PNG export can use it too.
    static PANGO: pango::Context = gtk::Label::new(None).create_pango_context();
    /// Styles the (single) note editor; reloaded when its style changes.
    static EDITOR_CSS: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        }
        provider
    };
}

// ---- layout & measuring ----

/// The note's text laid out in world units (font size and wrap width at zoom 1).
fn layout(note: &NoteData) -> pango::Layout {
    PANGO.with(|ctx| {
        let layout = pango::Layout::new(ctx);
        let mut desc = ctx.font_description().unwrap_or_default();
        desc.set_absolute_size(note.font_size * f64::from(pango::SCALE));
        desc.set_weight(if note.bold {
            pango::Weight::Bold
        } else {
            pango::Weight::Normal
        });
        layout.set_font_description(Some(&desc));
        let width = rules::content_width(note) * f64::from(pango::SCALE);
        layout.set_width(width.min(f64::from(i32::MAX)) as i32);
        layout.set_wrap(pango::WrapMode::WordChar);
        if note.underline {
            let attrs = pango::AttrList::new();
            attrs.insert(pango::AttrInt::new_underline(pango::Underline::Single));
            layout.set_attributes(Some(&attrs));
        }
        layout.set_text(&note.text);
        layout
    })
}

/// Height of the note's text at its content width (world units).
fn text_height(note: &NoteData) -> f64 {
    f64::from(layout(note).size().1) / f64::from(pango::SCALE)
}

/// `note` with valid font/width and its height fitted to its text.
fn fitted_note(note: &NoteData) -> NoteData {
    rules::fit(note, text_height)
}

/// For notes: the item with its box height fitted to its text. Other items unchanged.
pub fn fitted(item: &Item) -> Item {
    let mut it = item.clone();
    if let Some(d) = it.as_note_mut() {
        *d = fitted_note(d);
    }
    it
}

/// Re-fit the height of every note that `cmd` replaces (e.g. after a handle drag scaled
/// the box). Keeps the command's shape, so it stays one undo step.
pub fn refit_command(cmd: Command) -> Command {
    match cmd {
        Command::Replace(items) => Command::Replace(items.iter().map(fitted).collect()),
        Command::Batch(cmds) => Command::Batch(cmds.into_iter().map(refit_command).collect()),
        other => other,
    }
}

// ---- rendering ----

fn screen_rect(item: &Item, camera: &Camera) -> graphene::Rect {
    let tl = camera.world_to_screen(item.position);
    let size = item.display_size() * camera.zoom();
    graphene::Rect::new(tl.x as f32, tl.y as f32, size.x as f32, size.y as f32)
}

/// The note's background panel (no text).
pub fn draw_panel(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let rect = screen_rect(item, camera);
    let radius = PANEL_RADIUS.min(rect.width().min(rect.height()) / 4.0);
    let rounded = gsk::RoundedRect::from_rect(rect, radius);
    snapshot.push_rounded_clip(&rounded);
    snapshot.append_color(&PANEL_FILL, &rect);
    snapshot.pop();
    snapshot.append_border(&rounded, &[1.0; 4], &[PANEL_BORDER; 4]);
}

/// Draw a note item through `camera`: panel, then the text clipped to the box.
pub fn draw(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let Some(note) = item.as_note() else {
        return;
    };
    draw_panel(snapshot, item, camera);
    let zoom = camera.zoom();
    if note.text.is_empty() || note.font_size * zoom < MIN_TEXT_PX {
        return;
    }
    let layout = layout(note);
    let tl = camera.world_to_screen(item.position);
    let pad = rules::padding(note.font_size) as f32;
    snapshot.save();
    snapshot.translate(&graphene::Point::new(tl.x as f32, tl.y as f32));
    snapshot.scale(zoom as f32, zoom as f32);
    snapshot.push_clip(&graphene::Rect::new(
        0.0,
        0.0,
        note.size.x as f32,
        note.size.y as f32,
    ));
    snapshot.save();
    snapshot.translate(&graphene::Point::new(pad, pad));
    snapshot.append_layout(&layout, &TEXT_COLOR);
    snapshot.restore();
    snapshot.pop();
    snapshot.restore();
}

/// The note being edited: its panel and an accent outline (the editor draws the text).
pub fn draw_editing(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    draw_panel(snapshot, item, camera);
    let rect = screen_rect(item, camera);
    snapshot.append_border(
        &gsk::RoundedRect::from_rect(rect, 0.0),
        &[1.5; 4],
        &[EDIT_OUTLINE; 4],
    );
}

// ---- the in-place editor ----

/// State of an in-place edit. Lives in the canvas (`CanvasWidget::note_editor`).
pub struct Editor {
    id: ItemId,
    /// Not on the board yet: added when editing ends with text.
    is_new: bool,
    /// Where a new note goes (existing notes follow the board).
    position: Vec2,
    /// The note as edited so far (text, style, fitted size).
    data: NoteData,
    /// `CanvasWidget::generation` when editing started.
    generation: u64,
    view: gtk::TextView,
    tick: Option<gtk::TickCallbackId>,
    /// Screen rect the view was last allocated at.
    allocated: Cell<Option<Rect>>,
}

impl Editor {
    /// Remove the editor widget from the canvas.
    pub fn close(mut self) {
        if let Some(tick) = self.tick.take() {
            tick.remove();
        }
        self.view.unparent();
    }
}

pub fn is_editing(canvas: &CanvasWidget) -> bool {
    canvas.note_editor().borrow().is_some()
}

/// The note being edited as it currently looks (uncommitted text and style).
pub fn editing_item(canvas: &CanvasWidget) -> Option<Item> {
    let ed = canvas.note_editor().borrow();
    let ed = ed.as_ref()?;
    let position = if ed.is_new {
        ed.position
    } else {
        canvas.item(ed.id)?.position
    };
    Some(Item {
        id: ed.id,
        position,
        kind: ItemKind::Note(ed.data.clone()),
    })
}

/// Give the keyboard back to where the user was typing: the note editor if one is open,
/// otherwise the canvas. Use this after clicking info-bar controls.
pub fn return_focus(canvas: &CanvasWidget) {
    match editor_view(canvas) {
        Some(view) => {
            view.grab_focus();
        }
        None => {
            canvas.grab_focus();
        }
    }
}

/// The editor widget, for the canvas to snapshot.
pub fn editor_view(canvas: &CanvasWidget) -> Option<gtk::TextView> {
    canvas
        .note_editor()
        .borrow()
        .as_ref()
        .map(|e| e.view.clone())
}

/// Whether screen point `p` is over the note being edited.
pub fn editor_contains(canvas: &CanvasWidget, p: Vec2) -> bool {
    editing_item(canvas).is_some_and(|it| canvas.world_rect_to_screen(&it.bounds()).contains(p))
}

/// Place the editor over its note: allocated at world size, scaled by the zoom.
/// Called from the canvas's `size_allocate`.
pub fn allocate_editor(canvas: &CanvasWidget) {
    let Some(item) = editing_item(canvas) else {
        return;
    };
    let Some(view) = editor_view(canvas) else {
        return;
    };
    if !view.should_layout() {
        return;
    }
    let camera = canvas.camera();
    let zoom = camera.zoom();
    let tl = camera.world_to_screen(item.position);
    let size = item.display_size();
    let (min_w, _, _, _) = view.measure(gtk::Orientation::Horizontal, -1);
    let w = (size.x.round() as i32).max(min_w).max(1);
    let (min_h, _, _, _) = view.measure(gtk::Orientation::Vertical, w);
    let h = (size.y.ceil() as i32).max(min_h).max(1);
    let transform = gsk::Transform::new()
        .translate(&graphene::Point::new(tl.x as f32, tl.y as f32))
        .scale(zoom as f32, zoom as f32);
    view.allocate(w, h, -1, Some(transform));
    if let Some(ed) = canvas.note_editor().borrow().as_ref() {
        ed.allocated
            .set(Some(canvas.world_rect_to_screen(&item.bounds())));
    }
}

/// Per-frame while editing: follow pan/zoom/moves, and give up if the document changed.
fn sync(canvas: &CanvasWidget) {
    let stale = {
        let ed = canvas.note_editor().borrow();
        let Some(ed) = ed.as_ref() else {
            return;
        };
        ed.generation != canvas.generation() || (!ed.is_new && canvas.item(ed.id).is_none())
    };
    if stale {
        tracing::debug!("edited note is gone; leaving note editing");
        cancel_editing(canvas);
        return;
    }
    let Some(item) = editing_item(canvas) else {
        return;
    };
    let rect = canvas.world_rect_to_screen(&item.bounds());
    let moved = canvas
        .note_editor()
        .borrow()
        .as_ref()
        .is_some_and(|ed| ed.allocated.get() != Some(rect));
    if moved {
        canvas.queue_allocate();
    }
}

fn editor_css(note: &NoteData) -> String {
    let weight = if note.bold { 700 } else { 400 };
    let size = note.font_size;
    format!(
        "textview.{EDITOR_CLASS}, textview.{EDITOR_CLASS} > text {{
            background: none; background-color: transparent;
            color: #eeeeee; caret-color: #eeeeee;
        }}
        textview.{EDITOR_CLASS} {{
            border: none; outline: none; box-shadow: none; padding: 0;
            font-size: {size}px; font-weight: {weight};
        }}
        textview.{EDITOR_CLASS} > text selection {{
            background-color: rgba(90, 150, 255, 0.45); color: #ffffff;
        }}"
    )
}

/// Underline the whole buffer, or not.
fn apply_underline(view: &gtk::TextView, on: bool) {
    let buffer = view.buffer();
    let Some(tag) = buffer.tag_table().lookup(UNDERLINE_TAG) else {
        return;
    };
    let (start, end) = buffer.bounds();
    if on {
        buffer.apply_tag(&tag, &start, &end);
    } else {
        buffer.remove_tag(&tag, &start, &end);
    }
}

/// Make the editor widget match `note`'s style (font size, weight, underline, padding).
fn style_view(view: &gtk::TextView, note: &NoteData) {
    EDITOR_CSS.with(|css| css.load_from_string(&editor_css(note)));
    let pad = rules::padding(note.font_size) as i32;
    view.set_left_margin(pad);
    view.set_right_margin(pad);
    view.set_top_margin(pad);
    view.set_bottom_margin(pad);
    apply_underline(view, note.underline);
}

/// The buffer changed: keep the text, re-fit the box, keep the underline on new text.
fn on_text_changed(canvas: &CanvasWidget) {
    let view = {
        let mut ed = canvas.note_editor().borrow_mut();
        let Some(ed) = ed.as_mut() else {
            return;
        };
        let buffer = ed.view.buffer();
        let (start, end) = buffer.bounds();
        let text = buffer.text(&start, &end, false).to_string();
        if text == ed.data.text {
            return; // tag changes, not text
        }
        ed.data.text = text;
        ed.data = fitted_note(&ed.data);
        (ed.data.underline, ed.view.clone())
    };
    // Outside the borrow: applying a tag may emit `changed` again.
    if view.0 {
        apply_underline(&view.1, true);
    }
    canvas.queue_allocate();
    canvas.queue_draw();
}

fn install_editor_keys(canvas: &CanvasWidget, view: &gtk::TextView) {
    let keys = gtk::EventControllerKey::new();
    // Before the text view itself, so Escape/Ctrl+Enter don't reach it.
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let w = canvas.downgrade();
    keys.connect_key_pressed(move |ctrl, key, _, state| {
        let Some(c) = w.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let combo = crate::canvas::input::key_combo(ctrl, key, state);
        let finish = match key {
            gdk::Key::Escape => true,
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => combo.mods.ctrl,
            _ => false,
        };
        if finish {
            finish_editing(&c);
            return glib::Propagation::Stop;
        }
        let resolved = c.keymap().resolve(&combo).map(|(a, _)| a);
        match resolved {
            Some(Action::ToggleBold) => toggle_bold(&c),
            Some(Action::ToggleUnderline) => toggle_underline(&c),
            Some(Action::SaveBoard | Action::SaveBoardAs) => {
                finish_editing(&c);
                return glib::Propagation::Proceed; // the canvas runs the save
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    view.add_controller(keys);
}

fn start_editing(canvas: &CanvasWidget, id: ItemId, is_new: bool, position: Vec2, data: NoteData) {
    finish_editing(canvas);
    // Started from a Space chord (Space+m): the Space release goes to the editor, so leave
    // the leader idle now instead of stuck in "held".
    canvas.set_leader(shaddowref_core::leader::Leader::Idle);
    let data = fitted_note(&data);
    let view = gtk::TextView::new();
    view.add_css_class(EDITOR_CLASS);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_accepts_tab(true);
    let buffer = view.buffer();
    buffer.tag_table().add(
        &gtk::TextTag::builder()
            .name(UNDERLINE_TAG)
            .underline(pango::Underline::Single)
            .build(),
    );
    buffer.set_text(&data.text);
    style_view(&view, &data);
    buffer.place_cursor(&buffer.end_iter());
    let w = canvas.downgrade();
    buffer.connect_changed(move |_| {
        if let Some(c) = w.upgrade() {
            on_text_changed(&c);
        }
    });
    install_editor_keys(canvas, &view);

    view.set_parent(canvas);
    let tick = canvas.add_tick_callback(|c, _| {
        sync(c);
        glib::ControlFlow::Continue
    });
    canvas.note_editor().replace(Some(Editor {
        id,
        is_new,
        position,
        data,
        generation: canvas.generation(),
        view: view.clone(),
        tick: Some(tick),
        allocated: Cell::new(None),
    }));
    view.grab_focus();
    canvas.queue_allocate();
    canvas.queue_draw();
}

/// Leave editing without committing anything.
fn cancel_editing(canvas: &CanvasWidget) {
    let ed = canvas.note_editor().take();
    if let Some(ed) = ed {
        ed.close();
        canvas.grab_focus();
        canvas.queue_draw();
    }
}

/// End editing and commit the result as one undo step. Returns whether an edit was open.
pub fn finish_editing(canvas: &CanvasWidget) -> bool {
    let Some(ed) = canvas.note_editor().take() else {
        return false;
    };
    let (id, is_new, position, generation) = (ed.id, ed.is_new, ed.position, ed.generation);
    let mut data = ed.data.clone();
    ed.close();
    canvas.grab_focus();
    canvas.queue_draw();
    if generation != canvas.generation() {
        return true;
    }
    data.text = data.text.trim_end().to_string();
    let data = fitted_note(&data);
    let empty = data.text.trim().is_empty();
    if is_new {
        if !empty {
            canvas.apply_command(Command::AddItem(Item {
                id,
                position,
                kind: ItemKind::Note(data),
            }));
            canvas.set_selection(vec![id]);
        }
    } else if let Some(old) = canvas.item(id) {
        if empty {
            canvas.apply_command(Command::Remove(vec![id]));
        } else {
            let new = Item {
                kind: ItemKind::Note(data),
                ..old.clone()
            };
            if new != old {
                canvas.apply_command(Command::Replace(vec![new]));
            }
        }
    }
    canvas.notify_state_changed();
    true
}

/// Start editing note `id` in place (double-click).
pub fn edit_item(canvas: &CanvasWidget, id: ItemId) {
    if crate::features::crop::active(canvas) {
        return;
    }
    let Some(item) = canvas.item(id) else {
        return;
    };
    let Some(data) = item.as_note().cloned() else {
        return;
    };
    start_editing(canvas, id, false, item.position, data);
}

/// Space m: a new note at the pointer (or the view center), edited right away. It is only
/// added to the board when editing ends with some text.
pub fn add(canvas: &CanvasWidget) {
    finish_editing(canvas);
    let (width, font_size) = rules::new_note_geometry(canvas.camera().zoom());
    let position = canvas.screen_to_world(canvas.zoom_anchor());
    let id = canvas.alloc_item_id();
    let data = NoteData {
        text: String::new(),
        size: Vec2::new(width, font_size),
        font_size,
        bold: false,
        underline: false,
    };
    canvas.set_selection(Vec::new());
    start_editing(canvas, id, true, position, data);
}

/// Enter: edit the selected note in place (exactly one note selected).
pub fn edit(canvas: &CanvasWidget) {
    match canvas.selection()[..] {
        [id] if canvas.item(id).is_some_and(|it| it.as_note().is_some()) => edit_item(canvas, id),
        _ => tracing::info!("edit note: select exactly one note"),
    }
}

// ---- styling (selected notes, or the note being edited) ----

/// Change the edited note if editing, else every selected note (one undo step). Heights are
/// re-fitted.
fn update_notes(canvas: &CanvasWidget, f: impl Fn(&mut NoteData)) {
    let edited = {
        let mut ed = canvas.note_editor().borrow_mut();
        ed.as_mut().map(|ed| {
            f(&mut ed.data);
            ed.data = fitted_note(&ed.data);
            (ed.view.clone(), ed.data.clone())
        })
    };
    if let Some((view, data)) = edited {
        style_view(&view, &data);
        canvas.queue_allocate();
        canvas.queue_draw();
        canvas.notify_state_changed(); // the info bar shows the edited note's style
        return;
    }
    canvas.update_selected(|it| {
        let mut it = it.clone();
        if let Some(d) = it.as_note_mut() {
            f(d);
            *d = fitted_note(d);
        }
        it
    });
    canvas.notify_state_changed();
}

/// The notes a style toggle looks at: the edited one, or the selected ones.
fn targets(canvas: &CanvasWidget) -> Vec<NoteData> {
    if let Some(ed) = canvas.note_editor().borrow().as_ref() {
        return vec![ed.data.clone()];
    }
    canvas
        .selection()
        .into_iter()
        .filter_map(|id| canvas.item(id))
        .filter_map(|it| it.as_note().cloned())
        .collect()
}

/// Ctrl+B: bold on for all target notes if any is not bold, else off.
pub fn toggle_bold(canvas: &CanvasWidget) {
    if let Some(on) = rules::toggle_target(targets(canvas).iter().map(|n| n.bold)) {
        set_bold(canvas, on);
    }
}

/// Ctrl+U: underline on for all target notes if any is not underlined, else off.
pub fn toggle_underline(canvas: &CanvasWidget) {
    if let Some(on) = rules::toggle_target(targets(canvas).iter().map(|n| n.underline)) {
        set_underline(canvas, on);
    }
}

/// Set bold on the selected notes (or the note being edited).
pub fn set_bold(canvas: &CanvasWidget, on: bool) {
    update_notes(canvas, |d| d.bold = on);
}

/// Set underline on the selected notes (or the note being edited).
pub fn set_underline(canvas: &CanvasWidget, on: bool) {
    update_notes(canvas, |d| d.underline = on);
}

/// Set the font size (world units, clamped) of the selected notes (or the note being edited).
pub fn set_font_size(canvas: &CanvasWidget, size: f64) {
    let size = rules::clamp_font_size(size);
    update_notes(canvas, |d| d.font_size = size);
}

/// Move the font size of each selected note (or the note being edited) `delta_steps` steps
/// along `shaddowref_core::notes::FONT_SIZE_STEPS`.
#[allow(dead_code)] // kept for font-size hotkeys
pub fn step_font_size(canvas: &CanvasWidget, delta_steps: i32) {
    update_notes(canvas, |d| {
        d.font_size = rules::step_font_size(d.font_size, delta_steps);
    });
}
