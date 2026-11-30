//! The infinite canvas widget: renders the board through the camera and handles navigation input.

mod imp;
mod input;
mod leader_menu;

use crate::import::LoadedImage;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk4 as gtk;
use shaddowref_core::board::{Command, ImageItem, row_layout};
use shaddowref_core::config::Config;
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_core::keymap::{Action, Step};
use shaddowref_core::leader::Leader;

/// Gap between images placed side by side on import (world units).
const PLACEMENT_GAP: f64 = 20.0;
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
        self.imp().config.replace(config);
        self.queue_draw();
    }

    /// Tie an object's lifetime (e.g. a file monitor) to this widget.
    pub fn keep_alive(&self, obj: impl IsA<glib::Object>) {
        self.imp().keep_alive.borrow_mut().push(obj.upcast());
    }

    pub fn viewport(&self) -> Vec2 {
        Vec2::new(self.width() as f64, self.height() as f64)
    }

    /// Add a decoded image to the right of the existing content.
    pub fn add_image(&self, img: &LoadedImage) {
        let pos = self.imp().board.borrow().next_placement(PLACEMENT_GAP);
        self.insert_image(img, pos);
        self.queue_draw();
    }

    /// Add images in a row centered on `center` (world coordinates).
    pub fn add_images_at(&self, imgs: &[LoadedImage], center: Vec2) {
        if imgs.is_empty() {
            return;
        }
        let sizes: Vec<Vec2> = imgs
            .iter()
            .map(|i| Vec2::new(i.decoded.width as f64, i.decoded.height as f64))
            .collect();
        let positions = row_layout(&sizes, center, PLACEMENT_GAP);
        for (img, pos) in imgs.iter().zip(positions) {
            self.insert_image(img, pos);
        }
        self.queue_draw();
    }

    fn insert_image(&self, img: &LoadedImage, position: Vec2) {
        let imp = self.imp();
        imp.textures
            .borrow_mut()
            .entry(img.asset.clone())
            .or_insert_with(|| img.texture());
        let mut board = imp.board.borrow_mut();
        let item = ImageItem {
            id: board.alloc_id(),
            asset: img.asset.clone(),
            position,
            size: Vec2::new(img.decoded.width as f64, img.decoded.height as f64),
            scale: 1.0,
        };
        if let Err(e) = board.apply(Command::AddImage(item)) {
            tracing::error!("add image: {e}");
        }
    }

    pub fn screen_to_world(&self, p: Vec2) -> Vec2 {
        self.imp().camera.borrow().screen_to_world(p)
    }

    /// Update the space-menu state: shows/hides the panel and the grab cursor.
    pub fn set_leader(&self, leader: Leader) {
        let old = self.imp().leader.replace(leader);
        if let Some(menu) = self.imp().menu.borrow().as_ref() {
            menu.set_visible(leader.is_open());
        }
        if old.is_held() != leader.is_held() {
            self.set_cursor_from_name(leader.is_held().then_some("grab"));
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
            Action::FrameAll => self.frame_all(),
            Action::Paste => crate::import::paste(self),
            Action::ImportImages => crate::import::open_dialog(self),
        }
    }
}
