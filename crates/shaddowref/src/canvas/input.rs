//! Navigation input: pan, zoom, keyboard shortcuts.
//!
//! - Mouse wheel: zoom at cursor
//! - Touchpad two-finger scroll: pan; Ctrl+scroll or pinch: zoom
//! - Left: select / move / scale (corner handles) / rubber band; see `Drag`
//! - A lone selected frame resizes freely instead of scaling: its corners and edges are
//!   handles (`Drag::ResizeFrame`); it can't shrink below its contents, Ctrl snaps
//! - Middle-drag, or Space + left-drag: pan
//! - Alt + left-drag on an image: drag it out to another program (`features::drag_out`)
//! - Double-click a note: edit it in place (`features::notes`); while editing, the canvas
//!   ignores keys and a primary click outside the note finishes the edit
//! - Double-click a frame's border/title: edit its title (`features::frames`), same rules
//! - Dragging a frame also moves everything in it (nested frames too), and never raises;
//!   dropping elements or frames on a frame makes them members (F toggles join/leave)
//! - Arrow tool (`features::arrows`): left-drag draws an arrow; Escape leaves the tool.
//!   A lone selected arrow has endpoint handles instead of corner handles
//! - Crop mode (`features::crop`): left drags the crop frame; Enter/Escape apply/cancel
//! - Space tap: Helix-style space menu (`shaddowref_core::leader`)
//! - Escape or a right-click cancels a move/scale/rubber-band/arrow drag (nothing is applied;
//!   the rest of that drag is ignored)
//! - Dragging near the edge of the view (or outside it) scrolls the view that way
//!   (`shaddowref_core::edge_scroll`), driven by a frame-clock tick while the drag lasts
//! - Keyboard: see `hotkeys.md` (bindings live in `shaddowref_core::keymap`)

use super::CanvasWidget;
use crate::features::{arrows, crop, drag_out, frames, notes};
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::ItemId;
use shaddowref_core::crop::CropHandle;
use shaddowref_core::edge_scroll;
use shaddowref_core::edit::{
    Corner, Preview, ResizeHandle, commit_drag, corner_at, resize_handle_at, scale_factor_for_drag,
};
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_core::keymap::{Action, KeyCombo, Modifiers, Step};
use shaddowref_core::leader::Outcome;
use shaddowref_core::shapes::{self, Endpoint};

/// Zoom sensitivity for smooth (touchpad) Ctrl+scroll, per scrolled pixel.
const SMOOTH_ZOOM_PER_PX: f64 = 0.01;

pub fn install(canvas: &CanvasWidget) {
    install_motion(canvas);
    install_scroll(canvas);
    install_drag(canvas);
    install_cancel_click(canvas);
    install_pinch(canvas);
    install_keys(canvas);
}

fn install_motion(canvas: &CanvasWidget) {
    let motion = gtk::EventControllerMotion::new();
    let w = canvas.downgrade();
    motion.connect_motion(move |_, x, y| {
        if let Some(c) = w.upgrade() {
            c.imp().pointer.set(Some(Vec2::new(x, y)));
            c.update_hover_cursor(Vec2::new(x, y));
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

/// What the current pointer drag is doing.
#[derive(Debug, Clone, Default)]
pub enum Drag {
    #[default]
    None,
    Pan,
    /// Moving the selection. `on_click`: what to do if released without moving.
    /// `raise`: bring the moved items to the front when committing (off with Shift).
    Move {
        moved: bool,
        on_click: Option<Click>,
        raise: bool,
    },
    /// Scaling the selection around `anchor` by dragging the handle that started at `corner`.
    Scale {
        anchor: Vec2,
        corner: Vec2,
    },
    /// Freely resizing frame `id` by `handle`; `start` is its rectangle (world) at the press.
    ResizeFrame {
        id: ItemId,
        handle: ResizeHandle,
        start: Rect,
    },
    /// Rubber-band selection from world point `start`; `base` is kept (Shift). `before` is
    /// the selection before the press (restored on cancel).
    Rubber {
        start: Vec2,
        base: Vec<ItemId>,
        before: Vec<ItemId>,
    },
    /// Crop mode: dragging `handle` of the crop frame, which was `start` (world) at the press.
    Crop {
        handle: CropHandle,
        start: Rect,
    },
    /// Dragging endpoint `end` of arrow `id` (its handle).
    ArrowEnd {
        id: ItemId,
        end: Endpoint,
    },
    /// Arrow tool: drawing a new arrow from world point `start`.
    DrawArrow {
        start: Vec2,
    },
    /// Cancelled (Escape / right-click): the rest of this drag is ignored.
    Cancelled,
}

impl Drag {
    /// Whether Escape / right-click can cancel this drag.
    pub fn cancellable(&self) -> bool {
        matches!(
            self,
            Drag::Move { .. }
                | Drag::Scale { .. }
                | Drag::ResizeFrame { .. }
                | Drag::Rubber { .. }
                | Drag::ArrowEnd { .. }
                | Drag::DrawArrow { .. }
        )
    }

    /// Whether the view scrolls when the pointer nears its edge during this drag.
    fn edge_scrolls(&self) -> bool {
        matches!(
            self,
            Drag::Move { moved: true, .. }
                | Drag::Scale { .. }
                | Drag::ResizeFrame { .. }
                | Drag::Rubber { .. }
                | Drag::ArrowEnd { .. }
                | Drag::DrawArrow { .. }
        )
    }
}

/// What a press on an image does if it is released without moving.
#[derive(Debug, Clone, Copy)]
pub enum Click {
    /// Narrow a multi-selection to this item.
    SelectOnly(ItemId),
    /// Remove this item from the selection (Shift-click).
    Deselect(ItemId),
}

/// Pointer distance (pixels) before a press on an image counts as a move instead of a click.
const CLICK_SLOP: f64 = 3.0;
/// Hit radius around selection corner handles (pixels).
const HANDLE_HIT_RADIUS: f64 = 10.0;
/// How close (pixels, either side) to a lone selected frame's edge grabs that edge.
const EDGE_HIT_PX: f64 = 5.0;
/// Smallest scale factor a single handle drag may apply.
const MIN_DRAG_SCALE: f64 = 0.02;

/// The world move delta of the current move drag with the pointer at screen point `pointer`:
/// the world point under it now minus the one under it at the press (so it stays right when
/// the view scrolls mid-drag). With `snap` (Ctrl held), adjusted so the dragged items'
/// top-left lands on the grid.
fn move_delta(c: &CanvasWidget, pointer: Vec2, snap: bool) -> Vec2 {
    let imp = c.imp();
    let Some(press) = imp.move_press.get() else {
        return Vec2::ZERO;
    };
    let delta = c.screen_to_world(pointer) - press;
    match imp.move_origin.get() {
        Some(origin) if snap => {
            let size = imp.config.borrow().canvas.grid_size;
            shaddowref_core::grid::snap_delta(origin, delta, size)
        }
        _ => delta,
    }
}

/// The rectangle of frame `id` while resizing it by `handle` (it was `start` at the press)
/// with the pointer at screen point `pointer`. The grabbed side keeps its distance to the
/// pointer (the world point under the pointer now minus the one at the press, so it stays
/// right when the view scrolls mid-drag); with `snap` (Ctrl held) it lands on the grid.
fn resize_rect(
    c: &CanvasWidget,
    id: ItemId,
    handle: ResizeHandle,
    start: Rect,
    pointer: Vec2,
    snap: bool,
) -> Rect {
    use shaddowref_core::frames;
    let imp = c.imp();
    let Some(press) = imp.move_press.get() else {
        return start;
    };
    let mut target = handle.of(&start) + (c.screen_to_world(pointer) - press);
    if snap {
        let size = imp.config.borrow().canvas.grid_size;
        target = shaddowref_core::grid::snap_point(target, size);
    }
    let board = imp.board.borrow();
    let Some(f) = board.item(id).and_then(|it| it.as_frame()) else {
        return start;
    };
    let min_rect = frames::content_rect(&board, id);
    frames::resized_rect(start, handle, target, min_rect, frames::min_size(f))
}

/// Re-show the move/resize preview for the last pointer position (e.g. after Ctrl changed).
fn refresh_snap_preview(c: &CanvasWidget, snap: bool) {
    let imp = c.imp();
    imp.drag_snap.set(snap);
    if matches!(imp.preview.get(), Some(Preview::Move(_))) {
        let delta = move_delta(c, imp.drag_pointer.get(), snap);
        imp.preview.set(Some(Preview::Move(delta)));
        c.queue_draw();
    }
    let drag = imp.drag.borrow().clone();
    if let Drag::ResizeFrame { id, handle, start } = drag {
        let rect = resize_rect(c, id, handle, start, imp.drag_pointer.get(), snap);
        imp.preview.set(Some(Preview::ResizeFrame { id, rect }));
        c.queue_draw();
    }
}

/// Whether Ctrl changes the preview of `drag` (it snaps to the grid).
fn snaps(drag: &Drag) -> bool {
    matches!(
        drag,
        Drag::Move { moved: true, .. } | Drag::ResizeFrame { .. }
    )
}

fn ctrl_held(state: gdk::ModifierType) -> bool {
    state.contains(gdk::ModifierType::CONTROL_MASK)
}

impl CanvasWidget {
    /// The selection corner handle under screen point `p`, if any.
    /// A lone selected arrow has endpoint handles instead.
    fn handle_at(&self, p: Vec2) -> Option<Corner> {
        if arrows::lone_selected_arrow(self).is_some() {
            return None;
        }
        let r = self.world_rect_to_screen(&self.selection_world_rect()?);
        corner_at(&r, p, HANDLE_HIT_RADIUS)
    }

    /// The free-resize handle of the lone selected frame under screen point `p`: its id,
    /// the handle, and its rectangle (world).
    fn frame_handle_at(&self, p: Vec2) -> Option<(ItemId, ResizeHandle, Rect)> {
        let id = match self.imp().selection.borrow().as_slice() {
            [id] => *id,
            _ => return None,
        };
        let rect = self
            .imp()
            .board
            .borrow()
            .item(id)
            .filter(|it| it.as_frame().is_some())?
            .bounds();
        let screen = self.world_rect_to_screen(&rect);
        let handle = resize_handle_at(&screen, p, HANDLE_HIT_RADIUS, EDGE_HIT_PX)?;
        Some((id, handle, rect))
    }

    /// Resize cursor over handles, default elsewhere. Only while idle.
    fn update_hover_cursor(&self, p: Vec2) {
        if !matches!(*self.imp().drag.borrow(), Drag::None) || self.imp().leader.get().is_held() {
            return;
        }
        if crop::active(self) {
            self.set_cursor_from_name(crop::hover_cursor(self, p));
            return;
        }
        if arrows::tool_active(self) {
            self.set_cursor_from_name(Some("crosshair"));
            return;
        }
        if arrows::handle_at(self, p).is_some() {
            self.set_cursor_from_name(Some("move"));
            return;
        }
        if let Some((_, handle, _)) = self.frame_handle_at(p) {
            self.set_cursor_from_name(Some(handle.cursor()));
            return;
        }
        let cursor = self.handle_at(p).map(|c| match c {
            Corner::TopLeft | Corner::BottomRight => "nwse-resize",
            Corner::TopRight | Corner::BottomLeft => "nesw-resize",
        });
        self.set_cursor_from_name(cursor);
    }

    /// Decide what a primary-button press at screen point `p` starts.
    fn begin_primary(&self, p: Vec2, shift: bool) -> Drag {
        if let Some((id, end)) = arrows::handle_at(self, p) {
            return Drag::ArrowEnd { id, end };
        }
        if let Some((id, handle, start)) = self.frame_handle_at(p) {
            return Drag::ResizeFrame { id, handle, start };
        }
        if let Some(corner) = self.handle_at(p)
            && let Some(sel) = self.selection_world_rect()
        {
            return Drag::Scale {
                anchor: corner.opposite().of(&sel),
                corner: corner.of(&sel),
            };
        }
        let world = self.screen_to_world(p);
        let tolerance = self.hit_tolerance();
        let hit = self.imp().board.borrow().hit_test(world, tolerance);
        match hit {
            // Shift on a selected image: a click deselects it, a drag moves without raising.
            Some(id) if shift && self.is_selected(id) => Drag::Move {
                moved: false,
                on_click: Some(Click::Deselect(id)),
                raise: false,
            },
            // Shift on an unselected image: add it, and a drag moves without raising.
            Some(id) if shift => {
                self.toggle_selected(id);
                Drag::Move {
                    moved: false,
                    on_click: None,
                    raise: false,
                }
            }
            Some(id) if self.is_selected(id) => Drag::Move {
                moved: false,
                on_click: Some(Click::SelectOnly(id)),
                raise: true,
            },
            Some(id) => {
                self.set_selection(vec![id]);
                Drag::Move {
                    moved: false,
                    on_click: None,
                    raise: true,
                }
            }
            None => {
                let before = self.selection();
                let base = if shift { before.clone() } else { Vec::new() };
                self.set_selection(base.clone());
                Drag::Rubber {
                    start: world,
                    base,
                    before,
                }
            }
        }
    }
}

/// Update the current drag for the pointer at `imp.drag_pointer` (screen; the press was at
/// screen point `start`). Called on pointer motion and on every edge auto-scroll tick, so
/// everything here is recomputed from the pointer's *world* position through the camera.
fn update_drag(c: &CanvasWidget, start: Vec2) {
    let imp = c.imp();
    let pointer = imp.drag_pointer.get();
    let offset = pointer - start;
    let tool = imp.drag.borrow().clone();
    match tool {
        Drag::None | Drag::Cancelled => {}
        Drag::Pan => {
            let delta = offset - imp.drag_applied.replace(offset);
            c.pan_by(delta);
        }
        Drag::Move {
            moved,
            on_click,
            raise,
        } => {
            if !moved && offset.length() < CLICK_SLOP {
                return;
            }
            imp.drag.replace(Drag::Move {
                moved: true,
                on_click,
                raise,
            });
            // Show the dragged images on top while moving if they'll be raised.
            imp.preview_on_top.set(raise);
            let delta = move_delta(c, pointer, imp.drag_snap.get());
            imp.preview.set(Some(Preview::Move(delta)));
            // The frame under the pointer is the drop target. Dragged frames and everything
            // inside them are excluded (a frame can't join itself or its descendants).
            let hovered = if imp.drag_members.borrow().is_empty() {
                None
            } else {
                let world = c.screen_to_world(pointer);
                let board = imp.board.borrow();
                let dragged_frames: Vec<_> = imp
                    .drag_ids
                    .borrow()
                    .iter()
                    .copied()
                    .filter(|&id| board.item(id).is_some_and(|it| it.as_frame().is_some()))
                    .collect();
                shaddowref_core::frames::frame_at(&board, world, &dragged_frames)
            };
            if imp.drop_frame.replace(hovered) != hovered || !moved {
                c.notify_state_changed(); // the info bar hint
            }
            c.queue_draw();
        }
        Drag::Scale { anchor, corner } => {
            let world = c.screen_to_world(pointer);
            let factor = scale_factor_for_drag(anchor, corner, world, MIN_DRAG_SCALE);
            imp.preview.set(Some(Preview::Scale { anchor, factor }));
            c.queue_draw();
        }
        Drag::ResizeFrame { id, handle, start } => {
            let rect = resize_rect(c, id, handle, start, pointer, imp.drag_snap.get());
            imp.preview.set(Some(Preview::ResizeFrame { id, rect }));
            c.queue_draw();
        }
        Drag::Crop {
            handle,
            start: frame,
        } => crop::drag_to(c, handle, frame, offset),
        Drag::ArrowEnd { id, end } => {
            arrows::drag_endpoint(c, id, end, c.screen_to_world(pointer));
        }
        Drag::DrawArrow { start: world_start } => {
            arrows::drag_new(c, world_start, c.screen_to_world(pointer));
        }
        Drag::Rubber {
            start: world_start,
            base,
            ..
        } => {
            let world_now = c.screen_to_world(pointer);
            let rect = Rect::from_origin_size(world_start, world_now - world_start);
            imp.rubber.set(Some(rect));
            let mut sel = base;
            for id in imp.board.borrow().ids_in_rect(&rect) {
                if !sel.contains(&id) {
                    sel.push(id);
                }
            }
            c.set_selection(sel);
        }
    }
}

/// The edge auto-scroll velocity (view pixels per second) for the current drag and pointer.
fn edge_velocity(c: &CanvasWidget) -> Vec2 {
    let imp = c.imp();
    if !imp.drag.borrow().edge_scrolls() {
        return Vec2::ZERO;
    }
    edge_scroll::velocity(
        imp.drag_pointer.get(),
        c.viewport(),
        edge_scroll::ZONE_PX,
        edge_scroll::MAX_SPEED_PX_PER_S,
    )
}

/// Start the edge auto-scroll tick if the pointer is in an edge zone and it isn't running.
fn start_edge_scroll(c: &CanvasWidget) {
    let imp = c.imp();
    if imp.edge_tick.borrow().is_some() || edge_velocity(c) == Vec2::ZERO {
        return;
    }
    imp.edge_last.set(None);
    let id = c.add_tick_callback(|c, clock| edge_scroll_tick(c, clock.frame_time()));
    imp.edge_tick.replace(Some(id));
}

/// One frame of edge auto-scroll: pan the view, then re-run the drag for the (unchanged)
/// screen pointer, which is now over a different world point. Stops by itself once the
/// pointer leaves the edge zones or the drag ends.
fn edge_scroll_tick(c: &CanvasWidget, now_us: i64) -> glib::ControlFlow {
    let imp = c.imp();
    let velocity = edge_velocity(c);
    if velocity == Vec2::ZERO {
        // Returning `Break` removes the callback; drop the id without removing it again.
        imp.edge_tick.replace(None);
        imp.edge_last.set(None);
        return glib::ControlFlow::Break;
    }
    // The first tick only records the time.
    let dt = imp
        .edge_last
        .replace(Some(now_us))
        .map_or(0.0, |last| (now_us - last) as f64 / 1e6);
    let step = edge_scroll::step(velocity, dt);
    if step != Vec2::ZERO {
        // The view moves towards the edge: content moves the other way.
        c.pan_by(-step);
        let start = imp.drag_pointer.get(); // only used for the click slop / crop offset
        update_drag(c, start);
    }
    glib::ControlFlow::Continue
}

fn stop_edge_scroll(c: &CanvasWidget) {
    if let Some(id) = c.imp().edge_tick.take() {
        id.remove();
    }
    c.imp().edge_last.set(None);
}

/// Forget everything about the current drag except `imp.drag` itself: preview, rubber band,
/// sketch, drag targets, frame-drop state, auto-scroll. Nothing is applied.
fn reset_drag_state(c: &CanvasWidget) {
    let imp = c.imp();
    stop_edge_scroll(c);
    imp.preview.set(None);
    imp.preview_on_top.set(false);
    imp.rubber.set(None);
    c.take_sketch();
    imp.drag_ids.replace(Vec::new());
    imp.drag_members.replace(Vec::new());
    imp.drop_frame.set(None);
    imp.frame_toggle.set(false);
    imp.move_origin.set(None);
    imp.move_press.set(None);
    imp.drag_snap.set(false);
    c.notify_state_changed(); // clear the info bar hint
    c.queue_draw();
}

impl CanvasWidget {
    /// Escape / right-click during a move, scale, rubber-band or arrow drag: drop the preview
    /// without applying anything (a rubber band restores the previous selection) and ignore
    /// the rest of the drag. Returns whether there was such a drag.
    pub fn cancel_drag(&self) -> bool {
        let imp = self.imp();
        let tool = imp.drag.borrow().clone();
        if !tool.cancellable() {
            return false;
        }
        imp.drag.replace(Drag::Cancelled);
        reset_drag_state(self);
        if let Drag::Rubber { before, .. } = tool {
            self.set_selection(before);
        }
        let cursor = if imp.leader.get().is_held() {
            Some("grab")
        } else if arrows::tool_active(self) {
            Some("crosshair")
        } else {
            None
        };
        self.set_cursor_from_name(cursor);
        tracing::debug!("drag cancelled");
        true
    }
}

/// A right-click during a drag cancels it. A raw-event controller in the capture phase,
/// because the drag gesture owns the pointer sequence and ignores other buttons.
fn install_cancel_click(canvas: &CanvasWidget) {
    let legacy = gtk::EventControllerLegacy::new();
    legacy.set_propagation_phase(gtk::PropagationPhase::Capture);
    let w = canvas.downgrade();
    legacy.connect_event(move |_, event| {
        let Some(c) = w.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let secondary = event.event_type() == gdk::EventType::ButtonPress
            && event
                .downcast_ref::<gdk::ButtonEvent>()
                .is_some_and(|b| b.button() == gdk::BUTTON_SECONDARY);
        if secondary && c.cancel_drag() {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    canvas.add_controller(legacy);
}

fn install_drag(canvas: &CanvasWidget) {
    let drag = gtk::GestureDrag::new();
    drag.set_button(0); // any button; dispatched in drag-begin

    let w = canvas.downgrade();
    drag.connect_drag_begin(move |g, x, y| {
        let Some(c) = w.upgrade() else { return };
        let mut leader = c.imp().leader.get();
        let space_held = leader.is_held();
        // Any click closes the space menu; Space+drag must not open it on release.
        leader.pointer_used();
        c.set_leader(leader);

        // Note editing: clicks on the editor are its own; a primary click elsewhere commits
        // the edit and then does what it normally does.
        if g.current_button() == gdk::BUTTON_PRIMARY && !space_held && notes::is_editing(&c) {
            if notes::editor_contains(&c, Vec2::new(x, y)) {
                g.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            notes::finish_editing(&c);
        }
        // Frame title editing: same rules.
        if g.current_button() == gdk::BUTTON_PRIMARY && !space_held && frames::is_editing(&c) {
            if frames::editor_contains(&c, Vec2::new(x, y)) {
                g.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            frames::finish_editing(&c);
        }

        let shift = g
            .current_event_state()
            .contains(gdk::ModifierType::SHIFT_MASK);
        let tool = match g.current_button() {
            gdk::BUTTON_MIDDLE => Drag::Pan,
            gdk::BUTTON_PRIMARY if space_held => Drag::Pan,
            gdk::BUTTON_PRIMARY if crop::active(&c) => match crop::press(&c, Vec2::new(x, y)) {
                Some((handle, start)) => Drag::Crop { handle, start },
                None => Drag::None,
            },
            gdk::BUTTON_PRIMARY if arrows::tool_active(&c) => Drag::DrawArrow {
                start: c.screen_to_world(Vec2::new(x, y)),
            },
            // Alt on an image: leave the press to the drag-out source (`features::drag_out`).
            gdk::BUTTON_PRIMARY
                if g.current_event_state()
                    .contains(gdk::ModifierType::ALT_MASK)
                    && drag_out::image_at(&c, Vec2::new(x, y)).is_some() =>
            {
                Drag::None
            }
            gdk::BUTTON_PRIMARY => c.begin_primary(Vec2::new(x, y), shift),
            _ => Drag::None,
        };
        if matches!(tool, Drag::None) {
            g.set_state(gtk::EventSequenceState::Denied);
            return;
        }
        g.set_state(gtk::EventSequenceState::Claimed);
        let imp = c.imp();
        let press = Vec2::new(x, y);
        imp.drag_pointer.set(press);
        imp.drag_snap.set(ctrl_held(g.current_event_state()));
        let mut tool = tool;
        match &mut tool {
            Drag::Pan => {
                imp.drag_applied.set(Vec2::ZERO);
                c.set_cursor_from_name(Some("grabbing"));
            }
            // Frames carry their contents along and stay behind them (no raising).
            Drag::Move { raise, .. } => {
                let (ids, has_frame) = shapes::drag_targets(&imp.board.borrow(), &c.selection());
                *raise &= !has_frame;
                let origin = imp.board.borrow().bounds_of(&ids).map(|r| r.min);
                imp.move_origin.set(origin);
                imp.move_press.set(Some(c.screen_to_world(press)));
                imp.drag_ids.replace(ids);
                // The dragged elements (frames too, but not what's inside a dragged frame) may
                // join or leave frames on release.
                let members =
                    shaddowref_core::frames::drag_roots(&imp.board.borrow(), &c.selection());
                imp.drag_members.replace(members);
                imp.drop_frame.set(None);
                imp.frame_toggle.set(false);
            }
            Drag::Scale { .. } => {
                imp.drag_ids.replace(c.selection());
            }
            Drag::ResizeFrame { id, .. } => {
                imp.drag_ids.replace(vec![*id]);
                imp.move_press.set(Some(c.screen_to_world(press)));
            }
            _ => {}
        }
        imp.drag.replace(tool);
        c.notify_state_changed(); // the info bar hint
    });

    let w = canvas.downgrade();
    drag.connect_drag_update(move |g, ox, oy| {
        let Some(c) = w.upgrade() else { return };
        let imp = c.imp();
        let start = g
            .start_point()
            .map(|(x, y)| Vec2::new(x, y))
            .unwrap_or_default();
        imp.drag_pointer.set(start + Vec2::new(ox, oy));
        imp.drag_snap.set(ctrl_held(g.current_event_state()));
        update_drag(&c, start);
        start_edge_scroll(&c);
    });

    let w = canvas.downgrade();
    drag.connect_drag_end(move |g, ox, oy| {
        let Some(c) = w.upgrade() else { return };
        let imp = c.imp();
        let tool = imp.drag.replace(Drag::None);
        let start = g.start_point().map(|(x, y)| Vec2::new(x, y));
        let end = start.map(|s| s + Vec2::new(ox, oy));
        match tool {
            Drag::Move {
                moved: false,
                on_click: Some(click),
                ..
            } => match click {
                Click::SelectOnly(id) => c.set_selection(vec![id]),
                Click::Deselect(id) => c.toggle_selected(id),
            },
            Drag::Move {
                moved: true, raise, ..
            } => {
                // Shift held when releasing also keeps the stacking order.
                let state = g.current_event_state();
                let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
                if let Some(Preview::Move(_)) = imp.preview.take() {
                    // Same rule as the preview, with the final pointer and Ctrl state.
                    let pointer = end.unwrap_or_else(|| imp.drag_pointer.get());
                    let delta = move_delta(&c, pointer, ctrl_held(state));
                    let ids = imp.drag_ids.take();
                    let members = imp.drag_members.take();
                    let membership = c.drag_membership();
                    let cmd = shaddowref_core::frames::commit_move(
                        &imp.board.borrow(),
                        &ids,
                        &members,
                        delta,
                        membership,
                        raise && !shift,
                    );
                    if let Some(cmd) = cmd {
                        c.apply_command(cmd);
                    }
                }
            }
            Drag::Scale { .. } => {
                if let Some(preview) = imp.preview.take() {
                    let ids = imp.drag_ids.take();
                    let cmd = commit_drag(&imp.board.borrow(), &preview, &ids, false);
                    if let Some(cmd) = cmd {
                        // Resized notes get their height re-fitted to the text, same step.
                        c.apply_command(notes::refit_command(cmd));
                    }
                }
            }
            Drag::ResizeFrame { id, handle, start } => {
                if imp.preview.take().is_some() {
                    // Same rule as the preview, with the final pointer and Ctrl state.
                    let pointer = end.unwrap_or_else(|| imp.drag_pointer.get());
                    let snap = ctrl_held(g.current_event_state());
                    let rect = resize_rect(&c, id, handle, start, pointer, snap);
                    let cmd =
                        Preview::ResizeFrame { id, rect }.to_command(&imp.board.borrow(), &[]);
                    if let Some(cmd) = cmd {
                        c.apply_command(cmd);
                    }
                }
            }
            Drag::Rubber { .. } => imp.rubber.set(None),
            Drag::ArrowEnd { id, .. } => arrows::finish_endpoint(&c, id),
            Drag::DrawArrow { start: world_start } => match end {
                Some(end) => arrows::finish_new(&c, world_start, c.screen_to_world(end)),
                None => {
                    c.take_sketch();
                }
            },
            Drag::Pan | Drag::None | Drag::Move { .. } | Drag::Crop { .. } | Drag::Cancelled => {}
        }
        reset_drag_state(&c);
        let cursor = if imp.leader.get().is_held() {
            Some("grab")
        } else if arrows::tool_active(&c) {
            Some("crosshair")
        } else {
            None
        };
        c.set_cursor_from_name(cursor);
        if let Some(p) = end {
            c.update_hover_cursor(p);
        }
    });
    // A cancelled gesture (grab broken, sequence claimed by another gesture) discards the
    // preview instead of committing it. `drag-end` still follows and then finds nothing to do.
    let w = canvas.downgrade();
    drag.connect_cancel(move |_, _| {
        let Some(c) = w.upgrade() else { return };
        if let Drag::Crop { start, .. } = c.imp().drag.replace(Drag::None) {
            crop::set_frame(&c, start);
        }
        reset_drag_state(&c);
    });

    // Double-click on a note edits it; on a frame (border or title), its title. Grouped with the drag so both see the same presses.
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let w = canvas.downgrade();
    click.connect_pressed(move |_, n_press, x, y| {
        let Some(c) = w.upgrade() else { return };
        if n_press != 2
            || crop::active(&c)
            || arrows::tool_active(&c)
            || c.imp().leader.get().is_held()
        {
            return;
        }
        let world = c.screen_to_world(Vec2::new(x, y));
        let tolerance = c.hit_tolerance();
        let hit = c.imp().board.borrow().hit_test(world, tolerance);
        let Some((id, item)) = hit.and_then(|id| Some((id, c.item(id)?))) else {
            return;
        };
        if item.as_note().is_some() {
            c.set_selection(vec![id]);
            notes::edit_item(&c, id);
        } else if item.as_frame().is_some() {
            c.set_selection(vec![id]);
            frames::edit_title(&c, id);
        }
    });
    // Both gestures must be attached to the canvas before they can be grouped.
    canvas.add_controller(drag.clone());
    canvas.add_controller(click.clone());
    click.group_with(&drag);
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
pub(crate) fn key_combo(
    ctrl: &gtk::EventControllerKey,
    key: gdk::Key,
    state: gdk::ModifierType,
) -> KeyCombo {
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

/// Run a keyboard action, unless crop mode is active and it isn't a navigation action.
fn run_key_action(c: &CanvasWidget, action: Action, step: Step) {
    if crop::active(c) && !crop::allows_action(action) {
        tracing::debug!(
            ?action,
            "ignored in crop mode (Enter applies, Escape cancels)"
        );
        return;
    }
    c.run_action(action, step);
}

fn install_keys(canvas: &CanvasWidget) {
    let keys = gtk::EventControllerKey::new();
    let w = canvas.downgrade();
    keys.connect_key_pressed(move |ctrl, key, _, state| {
        let Some(c) = w.upgrade() else {
            return glib::Propagation::Proceed;
        };
        // Typing in a note: keys the editor didn't handle must not trigger canvas shortcuts.
        // (It handles Escape, Ctrl+Enter, Ctrl+B/U itself and lets saving through.)
        if notes::is_editing(&c) || frames::is_editing(&c) {
            return glib::Propagation::Proceed;
        }
        // Escape during a move/scale/rubber-band/arrow drag cancels it (before anything else,
        // e.g. leaving the arrow tool).
        if key == gdk::Key::Escape && c.cancel_drag() {
            return glib::Propagation::Stop;
        }
        // F while moving elements: toggle joining / leaving a frame.
        let moving = matches!(*c.imp().drag.borrow(), Drag::Move { moved: true, .. });
        let dragging = c.imp().drag.borrow().cancellable();
        let modifiers = gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK;
        if moving
            && (key == gdk::Key::f || key == gdk::Key::F)
            && !state.intersects(modifiers)
            && !c.imp().drag_members.borrow().is_empty()
        {
            let t = c.imp().frame_toggle.get();
            c.imp().frame_toggle.set(!t);
            c.notify_state_changed();
            c.queue_draw();
            return glib::Propagation::Stop;
        }
        // Ctrl pressed while moving/resizing: snap the preview right away (not only on the
        // next motion).
        let snapping = snaps(&c.imp().drag.borrow());
        if snapping && matches!(key, gdk::Key::Control_L | gdk::Key::Control_R) {
            refresh_snap_preview(&c, true);
            return glib::Propagation::Stop;
        }
        // No other shortcuts mid-drag (Ctrl is held for snapping, so ctrl+z/v/… would otherwise
        // change the board under the drag preview).
        if dragging {
            return glib::Propagation::Stop;
        }
        let combo = key_combo(ctrl, key, state);
        let mut leader = c.imp().leader.get();
        if !leader.is_open() && key == gdk::Key::Escape && arrows::tool_active(&c) {
            arrows::cancel_tool(&c);
            return glib::Propagation::Stop;
        }
        if !leader.is_open() && crop::active(&c) {
            match key {
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => {
                    crop::apply(&c);
                    return glib::Propagation::Stop;
                }
                gdk::Key::Escape => {
                    crop::cancel(&c);
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        let outcome = if key == gdk::Key::space && combo.mods == Modifiers::default() {
            leader.space_pressed()
        } else {
            leader.key_pressed(&combo, &c.imp().keymap.borrow())
        };
        c.set_leader(leader);

        match outcome {
            Outcome::Run(action) => {
                tracing::trace!(?combo, ?action, "space menu action");
                run_key_action(&c, action, Step::Normal);
                glib::Propagation::Stop
            }
            Outcome::Consumed => glib::Propagation::Stop,
            Outcome::Ignored => {
                let resolved = c.imp().keymap.borrow().resolve(&combo);
                match resolved {
                    Some((action, step)) => {
                        tracing::trace!(?combo, ?action, ?step, "key action");
                        run_key_action(&c, action, step);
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
        if matches!(key, gdk::Key::Control_L | gdk::Key::Control_R)
            && let Some(c) = w.upgrade()
            && snaps(&c.imp().drag.borrow())
        {
            refresh_snap_preview(&c, false);
            return;
        }
        if key == gdk::Key::space
            && let Some(c) = w.upgrade()
        {
            if notes::is_editing(&c) || frames::is_editing(&c) {
                // Typing a space in a note/title must never open the space menu.
                c.set_leader(shaddowref_core::leader::Leader::Idle);
            } else {
                let mut leader = c.imp().leader.get();
                leader.space_released();
                c.set_leader(leader);
            }
        }
    });
    canvas.add_controller(keys);
}
