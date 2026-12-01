//! The infinite canvas widget: renders the board through the camera and handles navigation input.

mod document;
mod editing;
mod imp;
pub(crate) mod input;
mod leader_menu;
pub(crate) mod render;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk4 as gtk;
use shaddowref_core::config::Config;
use shaddowref_core::edit;
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_core::keymap::{Action, Step};
use shaddowref_core::leader::Leader;

/// Gap between images placed side by side on import (world units).
const PLACEMENT_GAP: f64 = 20.0;
/// How close (screen pixels) a click must be to a thin element (frame border, arrow).
const HIT_TOLERANCE_PX: f64 = 6.0;
/// Screen-space margin around content for "frame all" (pixels).
const FRAME_MARGIN: f64 = 40.0;
/// On-screen size of a loading placeholder (pixels).
const PLACEHOLDER_SIZE: Vec2 = Vec2::new(240.0, 160.0);

glib::wrapper! {
    pub struct CanvasWidget(ObjectSubclass<imp::CanvasWidget>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for CanvasWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl CanvasWidget {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn config(&self) -> Config {
        self.imp().config.borrow().clone()
    }

    pub fn set_config(&self, config: Config) {
        crate::theme::apply(&config.theme);
        let old = self.imp().config.replace(config);
        // A newly configured grid style shows as configured, whatever `space g` did before.
        if old.canvas.grid_style != self.imp().config.borrow().canvas.grid_style {
            self.imp().grid_toggled.set(false);
        }
        self.queue_draw();
    }

    /// Tie an object's lifetime (e.g. a file monitor) to this widget.
    pub fn keep_alive(&self, obj: impl IsA<glib::Object>) {
        self.imp().keep_alive.borrow_mut().push(obj.upcast());
    }

    pub fn viewport(&self) -> Vec2 {
        Vec2::new(self.width() as f64, self.height() as f64)
    }

    pub fn screen_to_world(&self, p: Vec2) -> Vec2 {
        self.imp().camera.borrow().screen_to_world(p)
    }

    pub fn world_to_screen(&self, p: Vec2) -> Vec2 {
        self.imp().camera.borrow().world_to_screen(p)
    }

    pub fn world_rect_to_screen(&self, r: &Rect) -> Rect {
        let cam = self.imp().camera.borrow();
        Rect::from_origin_size(cam.world_to_screen(r.min), r.size() * cam.zoom())
    }

    /// The active crop session, if it still matches the board. A session whose image was
    /// changed or removed (undo, document replaced, ...) is dropped here.
    pub fn crop_session(&self) -> Option<crate::features::crop::CropSession> {
        let imp = self.imp();
        let session = imp.crop.borrow().clone()?;
        let still_valid = session.generation == imp.generation.get()
            && imp.board.borrow().item(session.id) == Some(&session.original);
        if still_valid {
            Some(session)
        } else {
            // Whatever changed the item (undo, document replace, …) already queued a redraw;
            // don't queue one here, this is also called from `snapshot`.
            tracing::debug!("crop target changed; leaving crop mode");
            imp.crop.replace(None);
            None
        }
    }

    /// Set (or clear) the crop session; returns the previous one.
    pub fn replace_crop_session(
        &self,
        session: Option<crate::features::crop::CropSession>,
    ) -> Option<crate::features::crop::CropSession> {
        self.queue_draw();
        let starts_or_ends = self.imp().crop.borrow().is_some() != session.is_some();
        let old = self.imp().crop.replace(session);
        if starts_or_ends {
            self.notify_state_changed(); // the info bar hint
        }
        old
    }

    /// Run `f` whenever the selection, the board, the file name or the dirty state may have
    /// changed (e.g. to refresh the info bar). Cheap to call often.
    pub fn connect_state_changed(&self, f: impl Fn() + 'static) {
        self.imp().state_listeners.borrow_mut().push(Box::new(f));
    }

    pub fn notify_state_changed(&self) {
        // Listeners may read canvas state but must not register new listeners.
        for f in self.imp().state_listeners.borrow().iter() {
            f();
        }
    }

    /// Hit-test tolerance in world units: a few screen pixels at the current zoom.
    pub fn hit_tolerance(&self) -> f64 {
        HIT_TOLERANCE_PX / self.imp().camera.borrow().zoom()
    }

    /// The active keymap (for the help overlay).
    pub fn keymap(&self) -> shaddowref_core::keymap::Keymap {
        self.imp().keymap.borrow().clone()
    }

    /// The in-place note editor (`features::notes`), if a note is being edited.
    pub(crate) fn note_editor(
        &self,
    ) -> &std::cell::RefCell<Option<crate::features::notes::Editor>> {
        &self.imp().note_editor
    }

    /// The in-place frame title editor (`features::frames`), if a title is being edited.
    pub(crate) fn frame_title_editor(
        &self,
    ) -> &std::cell::RefCell<Option<crate::features::frames::TitleEditor>> {
        &self.imp().frame_title_editor
    }

    /// Whether the arrow tool (`features::arrows`) is active.
    pub fn arrow_tool(&self) -> bool {
        self.imp().arrow_tool.get()
    }

    /// Turn the arrow tool on or off (crosshair cursor while on).
    pub fn set_arrow_tool(&self, on: bool) {
        let was = self.imp().arrow_tool.replace(on);
        if !self.imp().leader.get().is_held() {
            self.set_cursor_from_name(on.then_some("crosshair"));
        }
        self.queue_draw();
        if was != on {
            self.notify_state_changed(); // the info bar hint
        }
    }

    /// What a move drag does to frame membership right now (see `frames::drag_membership`).
    pub fn drag_membership(&self) -> shaddowref_core::frames::Membership {
        shaddowref_core::frames::drag_membership(
            self.imp().drop_frame.get(),
            self.imp().frame_toggle.get(),
        )
    }

    /// The frame a move drag would put the dragged elements in (for highlighting).
    pub fn drag_target_frame(&self) -> Option<shaddowref_core::board::ItemId> {
        use shaddowref_core::frames::{Membership, live_frame};
        let imp = self.imp();
        if imp.drag_members.borrow().is_empty() {
            return None;
        }
        match self.drag_membership() {
            Membership::Join(f) => Some(f),
            Membership::Leave => None,
            Membership::Keep => {
                let board = imp.board.borrow();
                let members = imp.drag_members.borrow();
                let first = members.first().and_then(|&m| board.item(m))?;
                live_frame(&board, first)
            }
        }
    }

    fn frame_title(&self, id: shaddowref_core::board::ItemId) -> String {
        self.item(id)
            .and_then(|f| f.as_frame().map(|f| f.title.clone()))
            .filter(|t| !t.is_empty())
            .map_or_else(|| "the frame".to_owned(), |t| format!("“{t}”"))
    }

    /// A short hint for the info bar: which keys do what in the current drag or tool.
    pub fn hint(&self) -> Option<String> {
        use shaddowref_core::frames::{Membership, live_frame};
        let imp = self.imp();
        let drag = imp.drag.borrow().clone();
        match drag {
            input::Drag::Move {
                moved: true, raise, ..
            } => {
                let mut parts = Vec::new();
                if raise {
                    parts.push("Shift: keep stacking order".to_owned());
                }
                let current = {
                    let board = imp.board.borrow();
                    let members = imp.drag_members.borrow();
                    members
                        .first()
                        .and_then(|&m| board.item(m))
                        .and_then(|it| live_frame(&board, it))
                };
                if !imp.drag_members.borrow().is_empty() {
                    let hovered = imp.drop_frame.get();
                    let text = match (self.drag_membership(), hovered, current) {
                        (Membership::Join(f), _, _) if Some(f) == current => {
                            format!("F: take out of {}", self.frame_title(f))
                        }
                        (Membership::Join(f), _, _) => {
                            format!("Drop to add to {} · F: don't add", self.frame_title(f))
                        }
                        (Membership::Keep, _, Some(f)) => {
                            format!("Stays in {} · F: take out", self.frame_title(f))
                        }
                        (Membership::Leave, Some(f), _) => {
                            format!("F: add to {}", self.frame_title(f))
                        }
                        (Membership::Leave, None, Some(f)) => {
                            format!("F: keep in {}", self.frame_title(f))
                        }
                        _ => String::new(),
                    };
                    if !text.is_empty() {
                        parts.push(text);
                    }
                }
                parts.push("Ctrl: snap to grid".to_owned());
                Some(parts.join(" · "))
            }
            input::Drag::Rubber { .. } => Some("Shift: add to the selection".to_owned()),
            input::Drag::Scale { .. } => Some("Scaling around the opposite corner".to_owned()),
            _ if imp.arrow_tool.get() => {
                Some("Arrow: drag from start to end · Esc: cancel".to_owned())
            }
            _ if imp.crop.borrow().is_some() => {
                Some("Crop: drag the frame or its handles · Enter: apply · Esc: cancel".to_owned())
            }
            _ => None,
        }
    }

    /// Show `item` as an uncommitted shape: if an item with its id is on the board, it is
    /// drawn in that item's place; otherwise on top (e.g. an arrow being drawn).
    pub fn set_sketch(&self, item: Option<shaddowref_core::board::Item>) {
        self.imp().sketch.replace(item);
        self.queue_draw();
    }

    pub fn take_sketch(&self) -> Option<shaddowref_core::board::Item> {
        self.queue_draw();
        self.imp().sketch.take()
    }

    /// A fresh item id (for items added later through a command).
    pub fn alloc_item_id(&self) -> shaddowref_core::board::ItemId {
        self.imp().board.borrow_mut().alloc_id()
    }

    /// Update the space-menu state: shows/hides the panel and the grab cursor.
    pub fn set_leader(&self, leader: Leader) {
        let old = self.imp().leader.replace(leader);
        if let Some(menu) = self.imp().menu.borrow().as_ref() {
            menu.set_visible(leader.is_open());
        }
        if old.is_held() != leader.is_held() {
            let cursor = if leader.is_held() {
                Some("grab")
            } else if self.arrow_tool() {
                Some("crosshair")
            } else {
                None
            };
            self.set_cursor_from_name(cursor);
        }
    }

    /// Show a grey placeholder centered on `center` (world) until [`Self::remove_placeholder`].
    /// It has a constant on-screen size at the current zoom.
    pub fn add_placeholder(&self, center: Vec2) -> u64 {
        let imp = self.imp();
        let size = PLACEHOLDER_SIZE / imp.camera.borrow().zoom();
        let rect = Rect::from_origin_size(center - size / 2.0, size);
        let id = imp.next_placeholder.get();
        imp.next_placeholder.set(id + 1);
        imp.placeholders.borrow_mut().push((id, rect));
        self.queue_draw();
        id
    }

    pub fn remove_placeholder(&self, id: u64) {
        self.imp()
            .placeholders
            .borrow_mut()
            .retain(|(i, _)| *i != id);
        self.queue_draw();
    }

    /// Highlight the canvas while a drag hovers over it.
    pub fn set_drop_hover(&self, hover: bool) {
        if self.imp().drop_hover.replace(hover) != hover {
            self.queue_draw();
        }
    }

    /// Fit all content into view. Deferred until the widget has a size.
    pub fn frame_all(&self) {
        let imp = self.imp();
        if self.width() <= 0 || self.height() <= 0 {
            imp.pending_frame.set(true);
            return;
        }
        imp.pending_frame.set(false);
        if let Some(bounds) = imp.board.borrow().bounds() {
            imp.camera
                .borrow_mut()
                .frame(bounds, self.viewport(), FRAME_MARGIN);
            self.queue_draw();
        }
    }

    /// Where zoom keyboard shortcuts anchor: the pointer if it's over us, else the center.
    pub fn zoom_anchor(&self) -> Vec2 {
        self.imp()
            .pointer
            .get()
            .unwrap_or_else(|| self.viewport() / 2.0)
    }

    fn zoom_at(&self, anchor: Vec2, factor: f64) {
        self.imp().camera.borrow_mut().zoom_at(anchor, factor);
        self.queue_draw();
    }

    fn pan_by(&self, delta: Vec2) {
        self.imp().camera.borrow_mut().pan_by(delta);
        self.queue_draw();
    }

    /// Zoom to 100% around the anchor.
    fn reset_zoom(&self) {
        let zoom = self.imp().camera.borrow().zoom();
        self.zoom_at(self.zoom_anchor(), 1.0 / zoom);
    }

    /// Pan the *view* by a fraction of the viewport (content moves the other way).
    fn pan_view(&self, fx: f64, fy: f64) {
        let v = self.viewport();
        self.pan_by(Vec2::new(-fx * v.x, -fy * v.y));
    }

    pub fn run_action(&self, action: Action, step: Step) {
        let pan = step.pan_fraction();
        let zoom = self.config().canvas.zoom_speed.powf(step.zoom_exponent());
        match action {
            Action::PanLeft => self.pan_view(-pan, 0.0),
            Action::PanRight => self.pan_view(pan, 0.0),
            Action::PanUp => self.pan_view(0.0, -pan),
            Action::PanDown => self.pan_view(0.0, pan),
            Action::ZoomIn => self.zoom_at(self.zoom_anchor(), zoom),
            Action::ZoomOut => self.zoom_at(self.zoom_anchor(), 1.0 / zoom),
            Action::ZoomReset => self.reset_zoom(),
            Action::ViewAll => self.frame_all(),
            Action::Paste => crate::import::paste(self),
            Action::ImportImages => crate::import::open_dialog(self),
            // Undo/redo while editing a note first commits the edit.
            Action::Undo => {
                crate::features::notes::finish_editing(self);
                self.undo()
            }
            Action::Redo => {
                crate::features::notes::finish_editing(self);
                self.redo()
            }
            Action::DeleteSelection => self.delete_selection(),
            Action::SelectAll => self.select_all(),
            Action::ClearSelection => self.set_selection(Vec::new()),
            Action::BringToFront => self.bring_to_front(),
            Action::SendToBack => self.send_to_back(),
            Action::ViewSelection => self.frame_selection(),
            Action::NewBoard => crate::document::spawn_new(self),
            Action::OpenBoard => crate::document::spawn_open(self),
            Action::OpenRecent => crate::document::spawn_open_recent(self),
            Action::RotateClockwise => self.update_selected(|it| edit::rotated(it, true)),
            Action::RotateCounterClockwise => self.update_selected(|it| edit::rotated(it, false)),
            Action::FlipHorizontal => self.update_selected(|it| edit::flipped(it, true)),
            Action::FlipVertical => self.update_selected(|it| edit::flipped(it, false)),
            Action::ToggleGrayscale => self.toggle_grayscale(),
            Action::CropImage => crate::features::crop::start(self),
            Action::ResetCrop => crate::features::crop::reset(self),
            Action::Arrange => crate::features::arrange::run(self),
            Action::ExportPng => crate::features::export::run(self),
            Action::AddNote => crate::features::notes::add(self),
            // Return: a lone selected frame gets its title edited, otherwise notes.
            Action::EditNote => {
                if !crate::features::frames::edit_selected(self) {
                    crate::features::notes::edit(self)
                }
            }
            Action::ToggleBold => crate::features::text_style::toggle_bold(self),
            Action::ToggleUnderline => crate::features::text_style::toggle_underline(self),
            Action::ToggleItalic => crate::features::text_style::toggle_italic(self),
            Action::ShowHelp => crate::features::help::show(self),
            Action::AddFrame => crate::features::frames::add(self),
            Action::ArrowTool => crate::features::arrows::start_tool(self),
            Action::SaveBoard => crate::document::spawn_save(self, false),
            Action::SaveBoardAs => crate::document::spawn_save(self, true),
            Action::Copy => crate::features::copy::run(self),
            Action::ToggleGrid => crate::features::grid::toggle(self),
            Action::Duplicate => crate::features::duplicate::run(self),
        }
    }
}
