//! Frames: titled rectangles that group an area of the board.
//!
//! - Drawing ([`draw`]): a faint fill and a constant-width border in the frame color, and the
//!   title as a bold label in a fixed screen size just above the top-left corner (inside the
//!   title strip that `Item::hit` treats as part of the frame).
//! - `b` ([`add`]): a frame around the selection (plus a margin), or a new frame at the
//!   pointer. It is inserted at the bottom of the z-order, selected, and its title edited.
//! - Dragging a frame carries everything fully inside it (`canvas/input.rs`, via
//!   `shaddowref_core::shapes::drag_targets`).
//! - Title editing (`Return` on one selected frame, double-click, or right after `b`) puts a
//!   `gtk::Entry` over the title strip as a canvas child. `Enter` or a click elsewhere commits
//!   one `Replace`; `Escape` cancels. A tick callback keeps it in place while the view moves.

use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use gtk4 as gtk;
use shaddowref_core::board::{Command, Item, ItemId};
use shaddowref_core::camera::Camera;
use shaddowref_core::config::Color;
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_core::keymap::Action;
use shaddowref_core::shapes;
use std::cell::Cell;

/// Border width (pixels, at every zoom).
const BORDER_PX: f32 = 2.0;
/// Opacity of the fill, relative to the frame color.
const FILL_ALPHA: f32 = 0.06;
/// Title font size (pixels, at every zoom).
const TITLE_PX: f64 = 13.0;
/// Gap between the title and the top edge (pixels).
const TITLE_GAP_PX: f64 = 1.0;
/// Narrower frames (on screen) show no title.
const MIN_TITLE_WIDTH_PX: f64 = 16.0;
/// Margin around the selection for a new frame (pixels).
const MARGIN_PX: f64 = 32.0;
/// Size of a new empty frame (pixels).
const NEW_FRAME_PX: Vec2 = Vec2::new(400.0, 300.0);
/// Horizontal padding inside the title editor (pixels); the text lines up with the label.
const EDITOR_PAD_PX: f64 = 4.0;
const MIN_EDITOR_WIDTH_PX: f64 = 160.0;
const EDITOR_CLASS: &str = "shaddowref-frame-title";

thread_local! {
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

/// The title laid out at the fixed screen size, ellipsized to `width` pixels.
fn title_layout(title: &str, width: f64) -> pango::Layout {
    PANGO.with(|ctx| {
        let layout = pango::Layout::new(ctx);
        let mut desc = ctx.font_description().unwrap_or_default();
        desc.set_absolute_size(TITLE_PX * f64::from(pango::SCALE));
        desc.set_weight(pango::Weight::Bold);
        layout.set_font_description(Some(&desc));
        layout.set_width((width * f64::from(pango::SCALE)).min(f64::from(i32::MAX)) as i32);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_single_paragraph_mode(true);
        layout.set_text(title);
        layout
    })
}

/// Draw a frame item through `camera`: fill, border, and the title above the top-left edge.
pub fn draw(snapshot: &gtk::Snapshot, item: &Item, camera: &Camera) {
    let Some(frame) = item.as_frame() else {
        return;
    };
    let b = item.bounds();
    let tl = camera.world_to_screen(b.min);
    let r = Rect::from_origin_size(tl, b.size() * camera.zoom());
    snapshot.append_color(&rgba(frame.color, FILL_ALPHA), &grect(&r));
    // The border straddles the edge.
    let half = f64::from(BORDER_PX) / 2.0;
    let outer = shapes::frame_around(r, half);
    snapshot.append_border(
        &gsk::RoundedRect::from_rect(grect(&outer), 0.0),
        &[BORDER_PX; 4],
        &[rgba(frame.color, 1.0); 4],
    );
    if frame.title.is_empty() || r.width() < MIN_TITLE_WIDTH_PX {
        return;
    }
    let layout = title_layout(&frame.title, r.width());
    let height = f64::from(layout.pixel_size().1);
    snapshot.save();
    snapshot.translate(&graphene::Point::new(
        tl.x as f32,
        (tl.y - half - TITLE_GAP_PX - height) as f32,
    ));
    snapshot.append_layout(&layout, &rgba(frame.color, 1.0));
    snapshot.restore();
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
    let rect = match canvas.selection_world_rect() {
        Some(sel) => shapes::frame_around(sel, MARGIN_PX / zoom),
        None => shapes::centered_rect(
            canvas.screen_to_world(canvas.zoom_anchor()),
            NEW_FRAME_PX / zoom,
        ),
    };
    let item = Item::frame(canvas.alloc_item_id(), rect, "");
    if !item.is_valid() {
        return;
    }
    let id = item.id;
    canvas.apply_command(Command::Insert(vec![(0, item)]));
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
    let r = canvas.world_rect_to_screen(&item.bounds());
    let (min_w, _, _, _) = entry.measure(gtk::Orientation::Horizontal, -1);
    let w = (r.width() + 2.0 * EDITOR_PAD_PX)
        .max(MIN_EDITOR_WIDTH_PX)
        .round() as i32;
    let w = w.max(min_w);
    let (min_h, nat_h, _, _) = entry.measure(gtk::Orientation::Vertical, w);
    let h = nat_h.max(min_h);
    let x = (r.min.x - EDITOR_PAD_PX).round() as i32;
    let y = (r.min.y - f64::from(BORDER_PX) / 2.0).round() as i32 - h;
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

fn editor_css(color: Color) -> String {
    let (r, g, b) = (color.r, color.g, color.b);
    format!(
        "entry.{EDITOR_CLASS} {{
            min-height: 0; margin: 0; padding: 1px {pad}px;
            font-size: {TITLE_PX}px; font-weight: bold;
            color: rgb({r}, {g}, {b}); caret-color: #eeeeee;
            background: none; background-color: rgba(18, 18, 20, 0.92);
            border: 1px solid rgba(90, 150, 255, 0.9); border-radius: 3px;
            box-shadow: none; outline: none;
        }}
        entry.{EDITOR_CLASS} > text {{ min-height: 0; }}
        entry.{EDITOR_CLASS} > text selection {{
            background-color: rgba(90, 150, 255, 0.45); color: #ffffff;
        }}",
        pad = EDITOR_PAD_PX - 1.0,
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
        if let Some((Action::SaveBoard | Action::SaveBoardAs, _)) = c.keymap().resolve(&combo) {
            finish_editing(&c); // then the canvas runs the save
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

    EDITOR_CSS.with(|css| css.load_from_string(&editor_css(frame.color)));
    let entry = gtk::Entry::new();
    entry.add_css_class(EDITOR_CLASS);
    entry.set_has_frame(false);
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
