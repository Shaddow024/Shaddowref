//! Frames: titled rectangles that group an area of the board.
//!
//! - Drawing ([`draw`]): Blender-style, a dark rounded box (the frame colour only tints it
//!   slightly) with the title centred in the strip along its top edge (the header that
//!   `Item::hit` and frame fitting reserve for it). Nested frames alternate: top-level ones
//!   are really dark, the next level a bit lighter, then dark again
//!   (`shaddowref_core::frames::box_shade`).
//! - `b` ([`add`]): a frame around the selection (which becomes its members, selected frames
//!   included), or a new frame at the pointer. It is inserted at the bottom of the z-order
//!   (or nested right above the frame the selection shares), selected, and its title edited.
//! - Dragging a frame carries its members and nested frames (`canvas/input.rs`, via
//!   `shaddowref_core::shapes::drag_targets`); dropping it on another frame nests it there.
//! - Title editing (`Return` on one selected frame, double-click, or right after `b`) puts a
//!   `gtk::Entry` over the title strip as a canvas child. `Enter` or a click elsewhere commits
//!   one `Replace`; `Escape` cancels. A tick callback keeps it in place while the view moves.

use crate::canvas::CanvasWidget;
use crate::features::text_style;
use gtk::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use gtk4 as gtk;
use shaddowref_core::board::{Command, FrameData, Item, ItemId, TextStyle};
use shaddowref_core::camera::Camera;
use shaddowref_core::config::Color;
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_core::keymap::Action;
use shaddowref_core::shapes;
use std::cell::Cell;

/// Corner radius in world units (scales with the zoom, like Blender's frames), clamped to
/// a range in pixels so it stays visible far out and subtle close up.
const RADIUS_WORLD: f64 = 12.0;
const RADIUS_PX_RANGE: (f64, f64) = (3.0, 24.0);
const TITLE_RGBA: (f32, f32, f32, f32) = (0.84, 0.84, 0.86, 1.0);
/// Titles smaller than this on screen are skipped (zoomed far out).
const MIN_TITLE_PX: f64 = 2.0;
/// Horizontal padding of the title inside the header, relative to the title size.
const TITLE_PAD_FACTOR: f64 = 0.5;
/// Size of a new empty frame (pixels).
const NEW_FRAME_PX: Vec2 = Vec2::new(400.0, 300.0);
const MIN_EDITOR_WIDTH_PX: f64 = 160.0;
const EDITOR_CLASS: &str = "shaddowref-frame-title";

thread_local! {
    /// The CSS last loaded into `EDITOR_CSS`.
    static LAST_EDITOR_CSS: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// Pango context independent of any visible widget, so PNG export can use it too.
    static PANGO: pango::Context = gtk::Label::new(None).create_pango_context();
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

fn rgba(c: Color, alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
        f32::from(c.a) / 255.0 * alpha,
    )
}

fn grect(r: &Rect) -> graphene::Rect {
    graphene::Rect::new(
        r.min.x as f32,
        r.min.y as f32,
        r.width() as f32,
        r.height() as f32,
    )
}

fn rgba4(c: (f32, f32, f32, f32)) -> gdk::RGBA {
    gdk::RGBA::new(c.0, c.1, c.2, c.3)
}

/// The title laid out in `style` at `size_px`, ellipsized to `width` pixels.
fn title_layout(title: &str, style: &TextStyle, size_px: f64, width: f64) -> pango::Layout {
    PANGO.with(|ctx| {
        let layout = pango::Layout::new(ctx);
        layout.set_font_description(Some(&text_style::font_description(style, size_px)));
        if let Some(attrs) = text_style::attributes(style) {
            layout.set_attributes(Some(&attrs));
        }
        layout
            .set_width((width.max(1.0) * f64::from(pango::SCALE)).min(f64::from(i32::MAX)) as i32);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_single_paragraph_mode(true);
        layout.set_text(title);
        layout
    })
}

/// Screen rect of the header band of a frame drawn at screen rect `r`.
fn header_screen_rect(frame: &FrameData, r: &Rect, zoom: f64) -> Rect {
    shapes::header_rect(*r, frame.header_height() * zoom)
}

/// Corner radius (pixels) of a frame drawn at screen rect `r`: also used for its selection
/// outline and drop highlight, so they hug the box.
pub fn screen_radius(r: &Rect, zoom: f64) -> f32 {
    (RADIUS_WORLD * zoom)
        .clamp(RADIUS_PX_RANGE.0, RADIUS_PX_RANGE.1)
        .min(r.width().min(r.height()) / 2.0)
        .max(0.0) as f32
}

/// The box colour of a frame at nesting `depth`: translucent black (or a faint white veil at
/// odd depths), slightly tinted by its colour.
fn box_color(frame: &FrameData, depth: usize) -> gdk::RGBA {
    let shade = shaddowref_core::frames::box_shade(depth);
    let base = if shade.light {
        Color::rgb(255, 255, 255)
    } else {
        Color::rgb(0, 0, 0)
    };
    rgba(
        shaddowref_core::theme::mix(
            base,
            Color {
                a: 255,
                ..frame.color
            },
            shaddowref_core::frames::BOX_TINT,
        ),
        shade.alpha as f32,
    )
}

/// Draw a frame item at nesting `depth` through `camera`: a dark rounded box with its title
/// centred at the top.
pub fn draw(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera, depth: usize) {
    let Some(frame) = item.as_frame() else {
        return;
    };
    let zoom = camera.zoom();
    let b = item.bounds();
    let r = Rect::from_origin_size(camera.world_to_screen(b.min), b.size() * zoom);
    let radius = screen_radius(&r, zoom);
    let rounded = gsk::RoundedRect::from_rect(grect(&r), radius);
    snapshot.push_rounded_clip(&rounded);
    snapshot.append_color(&box_color(frame, depth), &grect(&r));
    snapshot.pop();

    let style = item.text_style().unwrap_or_default();
    let size_px = style.font_size * zoom;
    if frame.title.is_empty() || size_px < MIN_TITLE_PX {
        return;
    }
    let header = header_screen_rect(frame, &r, zoom);
    let pad = style.font_size * TITLE_PAD_FACTOR * zoom;
    let layout = title_layout(&frame.title, &style, size_px, header.width() - 2.0 * pad);
    layout.set_alignment(pango::Alignment::Center);
    let height = f64::from(layout.pixel_size().1);
    snapshot.push_clip(&grect(&header));
    snapshot.save();
    snapshot.translate(&graphene::Point::new(
        (header.min.x + pad) as f32,
        (header.min.y + (header.height() - height) / 2.0) as f32,
    ));
    snapshot.append_layout(&layout, &rgba4(TITLE_RGBA));
    snapshot.restore();
    snapshot.pop();
}

// ---- creating ----

/// `b`: a frame around the selection, or a new frame at the pointer (or view center). It goes
/// to the bottom of the z-order, is selected, and its title is edited right away.
pub fn add(canvas: &CanvasWidget) {
    if crate::features::crop::active(canvas) {
        return;
    }
    crate::features::notes::finish_editing(canvas);
    finish_editing(canvas);
    let zoom = canvas.camera().zoom();
    let id = canvas.alloc_item_id();
    // Around the selection: fitted (with the header), and the selection becomes its members.
    let around = shaddowref_core::frames::create_around(
        &canvas.imp_board_snapshot(),
        id,
        &canvas.selection(),
        "",
    );
    let cmd = match around {
        Some(cmd) => cmd,
        None => {
            let rect = shapes::centered_rect(
                canvas.screen_to_world(canvas.zoom_anchor()),
                NEW_FRAME_PX / zoom,
            );
            let item = Item::frame(id, rect, "");
            if !item.is_valid() {
                return;
            }
            Command::Insert(vec![(0, item)])
        }
    };
    canvas.apply_command(cmd);
    canvas.set_selection(vec![id]);
    edit_title(canvas, id);
}

// ---- title editing ----

/// State of a title edit. Lives in the canvas (`CanvasWidget::frame_title_editor`).
pub struct TitleEditor {
    id: ItemId,
    /// `CanvasWidget::generation` when editing started.
    generation: u64,
    entry: gtk::Entry,
    tick: Option<gtk::TickCallbackId>,
    /// Screen rect of the frame when the entry was last allocated.
    allocated: Cell<Option<Rect>>,
}

impl TitleEditor {
    /// Remove the editor widget from the canvas.
    pub fn close(mut self) {
        if let Some(tick) = self.tick.take() {
            tick.remove();
        }
        self.entry.unparent();
    }
}

pub fn is_editing(canvas: &CanvasWidget) -> bool {
    canvas.frame_title_editor().borrow().is_some()
}

/// The frame whose title is being edited (the canvas hides its drawn title).
pub fn editing_id(canvas: &CanvasWidget) -> Option<ItemId> {
    canvas.frame_title_editor().borrow().as_ref().map(|e| e.id)
}

/// The editor widget, for the canvas to snapshot.
pub fn editor_widget(canvas: &CanvasWidget) -> Option<gtk::Entry> {
    canvas
        .frame_title_editor()
        .borrow()
        .as_ref()
        .map(|e| e.entry.clone())
}

/// Whether a press at screen point `p` belongs to the title edit: on the entry, or on the
/// edited frame itself (its border or title strip, e.g. the double-click that started it).
pub fn editor_contains(canvas: &CanvasWidget, p: Vec2) -> bool {
    let Some(id) = editing_id(canvas) else {
        return false;
    };
    let on_entry = editor_widget(canvas)
        .and_then(|e| e.compute_bounds(canvas))
        .is_some_and(|b| b.contains_point(&graphene::Point::new(p.x as f32, p.y as f32)));
    on_entry
        || canvas
            .item(id)
            .is_some_and(|it| it.hit(canvas.screen_to_world(p), canvas.hit_tolerance()))
}

/// Place the entry over the title strip. Called from the canvas's `size_allocate`.
pub fn allocate_editor(canvas: &CanvasWidget) {
    let Some(entry) = editor_widget(canvas) else {
        return;
    };
    let Some(item) = editing_id(canvas).and_then(|id| canvas.item(id)) else {
        return;
    };
    if !entry.should_layout() {
        return;
    }
    let Some(frame) = item.as_frame() else {
        return;
    };
    let zoom = canvas.camera().zoom();
    let r = canvas.world_rect_to_screen(&item.bounds());
    let header = header_screen_rect(frame, &r, zoom);
    // The entry's font follows the frame's title style at the current zoom.
    let style = item.text_style().unwrap_or_default();
    // Reloading a display-wide provider restyles every widget: only when the CSS changes.
    let css = editor_css(&style, style.font_size * zoom);
    let changed = LAST_EDITOR_CSS.with(|last| {
        let same = *last.borrow() == css;
        if !same {
            last.replace(css.clone());
        }
        !same
    });
    if changed {
        EDITOR_CSS.with(|provider| provider.load_from_string(&css));
    }
    let pad = style.font_size * TITLE_PAD_FACTOR * zoom;
    let (min_w, _, _, _) = entry.measure(gtk::Orientation::Horizontal, -1);
    let w = (header.width() - pad).max(MIN_EDITOR_WIDTH_PX).round() as i32;
    let w = w.max(min_w);
    // Centred over the header, like the title it edits.
    let pad = (header.width() - f64::from(w)).max(0.0);
    let (min_h, nat_h, _, _) = entry.measure(gtk::Orientation::Vertical, w);
    let h = nat_h.max(min_h).max(header.height().round() as i32);
    let x = (header.min.x + pad / 2.0).round() as i32;
    let y = (header.min.y + (header.height() - f64::from(h)) / 2.0).round() as i32;
    entry.size_allocate(&gtk::Allocation::new(x, y, w, h), -1);
    if let Some(ed) = canvas.frame_title_editor().borrow().as_ref() {
        ed.allocated.set(Some(r));
    }
}

/// Per-frame while editing: follow pan/zoom/moves, and give up if the frame is gone.
fn sync(canvas: &CanvasWidget) {
    let (stale, moved) = {
        let ed = canvas.frame_title_editor().borrow();
        let Some(ed) = ed.as_ref() else {
            return;
        };
        match canvas.item(ed.id).filter(|it| it.as_frame().is_some()) {
            Some(item) if ed.generation == canvas.generation() => {
                let r = canvas.world_rect_to_screen(&item.bounds());
                (false, ed.allocated.get() != Some(r))
            }
            _ => (true, false),
        }
    };
    if stale {
        tracing::debug!("edited frame is gone; leaving title editing");
        cancel_editing(canvas);
    } else if moved {
        canvas.queue_allocate();
    }
}

fn editor_css(style: &TextStyle, size_px: f64) -> String {
    let font = text_style::css_declarations(style, size_px);
    let palette = crate::theme::palette();
    // Edited in place: no box, just the title text (as drawn) and an accent caret.
    let text = shaddowref_core::theme::css(palette.text_strong);
    let caret = shaddowref_core::theme::css(palette.accent);
    let selection = crate::features::notes::selection_css();
    format!(
        "entry.{EDITOR_CLASS} {{
            min-height: 0; margin: 0; padding: 0 {pad}px;
            {font}
            color: {text}; caret-color: {caret};
            background: none; background-color: transparent;
            border: none; border-radius: 0;
            box-shadow: none; outline: none;
        }}
        entry.{EDITOR_CLASS} > text {{ min-height: 0; }}
        entry.{EDITOR_CLASS} > text selection {{
            background-color: {selection}; color: {text};
        }}",
        pad = (size_px * 0.15).round(),
    )
}

fn install_editor_keys(canvas: &CanvasWidget, entry: &gtk::Entry) {
    let keys = gtk::EventControllerKey::new();
    // Before the entry itself, so Escape doesn't reach it.
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let w = canvas.downgrade();
    keys.connect_key_pressed(move |ctrl, key, _, state| {
        let Some(c) = w.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if key == gdk::Key::Escape {
            cancel_editing(&c);
            return glib::Propagation::Stop;
        }
        let combo = crate::canvas::input::key_combo(ctrl, key, state);
        match c.keymap().resolve(&combo).map(|(a, _)| a) {
            Some(Action::SaveBoard | Action::SaveBoardAs) => {
                finish_editing(&c); // then the canvas runs the save
            }
            // Style the title: commits it first (see `text_style::update`).
            Some(Action::ToggleBold) => {
                text_style::toggle_bold(&c);
                return glib::Propagation::Stop;
            }
            Some(Action::ToggleItalic) => {
                text_style::toggle_italic(&c);
                return glib::Propagation::Stop;
            }
            Some(Action::ToggleUnderline) => {
                text_style::toggle_underline(&c);
                return glib::Propagation::Stop;
            }
            _ => {}
        }
        glib::Propagation::Proceed
    });
    entry.add_controller(keys);
}

/// Edit the title of frame `id` in place.
pub fn edit_title(canvas: &CanvasWidget, id: ItemId) {
    if crate::features::crop::active(canvas) {
        return;
    }
    let Some(frame) = canvas.item(id).and_then(|it| it.as_frame().cloned()) else {
        return;
    };
    crate::features::notes::finish_editing(canvas);
    finish_editing(canvas);
    // Started from a Space chord: the Space release goes to the entry.
    canvas.set_leader(shaddowref_core::leader::Leader::Idle);

    let entry = gtk::Entry::new();
    entry.add_css_class(EDITOR_CLASS);
    entry.set_has_frame(false);
    gtk::prelude::EditableExt::set_alignment(&entry, 0.5);
    entry.set_placeholder_text(Some("Frame title"));
    entry.set_text(&frame.title);
    let w = canvas.downgrade();
    entry.connect_activate(move |_| {
        if let Some(c) = w.upgrade() {
            finish_editing(&c);
        }
    });
    install_editor_keys(canvas, &entry);

    entry.set_parent(canvas);
    let tick = canvas.add_tick_callback(|c, _| {
        sync(c);
        glib::ControlFlow::Continue
    });
    canvas.frame_title_editor().replace(Some(TitleEditor {
        id,
        generation: canvas.generation(),
        entry: entry.clone(),
        tick: Some(tick),
        allocated: Cell::new(None),
    }));
    entry.grab_focus();
    entry.select_region(0, -1);
    canvas.queue_allocate();
    canvas.queue_draw();
}

/// `Return`: edit the title if exactly one frame is selected. Returns whether it did.
pub fn edit_selected(canvas: &CanvasWidget) -> bool {
    match canvas.selection()[..] {
        [id] if canvas.item(id).is_some_and(|it| it.as_frame().is_some()) => {
            edit_title(canvas, id);
            true
        }
        _ => false,
    }
}

/// Leave title editing without changing anything.
pub fn cancel_editing(canvas: &CanvasWidget) {
    let ed = canvas.frame_title_editor().take();
    if let Some(ed) = ed {
        ed.close();
        canvas.grab_focus();
        canvas.queue_draw();
    }
}

/// End title editing and commit the new title as one undo step. Returns whether an edit
/// was open.
pub fn finish_editing(canvas: &CanvasWidget) -> bool {
    let Some(ed) = canvas.frame_title_editor().take() else {
        return false;
    };
    let (id, generation) = (ed.id, ed.generation);
    let title = ed.entry.text().trim().to_string();
    ed.close();
    canvas.grab_focus();
    canvas.queue_draw();
    if generation != canvas.generation() {
        return true;
    }
    if let Some(old) = canvas.item(id) {
        let mut new = old.clone();
        if let Some(f) = new.as_frame_mut() {
            f.title = title;
        }
        if new != old {
            canvas.apply_command(Command::Replace(vec![new]));
        }
    }
    canvas.notify_state_changed();
    true
}
