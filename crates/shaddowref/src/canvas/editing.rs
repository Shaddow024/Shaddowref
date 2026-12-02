//! Board editing from the canvas: commands through history, selection, image insertion.

use super::{CanvasWidget, FRAME_MARGIN, PLACEMENT_GAP};
use crate::import::LoadedImage;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk4 as gtk;
use shaddowref_core::board::{Command, Item, ItemId, row_layout};
use shaddowref_core::geometry::{Rect, Vec2};

impl CanvasWidget {
    /// Apply a board change as one undo step.
    pub fn apply_command(&self, cmd: Command) {
        let imp = self.imp();
        let res = imp
            .history
            .borrow_mut()
            .apply(&mut imp.board.borrow_mut(), cmd);
        if let Err(e) = res {
            tracing::error!("board command failed: {e}");
        }
        self.prune_selection();
        self.update_title();
        self.queue_draw();
    }

    pub fn undo(&self) {
        let imp = self.imp();
        let res = imp.history.borrow_mut().undo(&mut imp.board.borrow_mut());
        match res {
            Ok(true) => {}
            Ok(false) => tracing::debug!("nothing to undo"),
            Err(e) => tracing::error!("undo failed: {e}"),
        }
        self.prune_selection();
        self.update_title();
        self.queue_draw();
    }

    pub fn redo(&self) {
        let imp = self.imp();
        let res = imp.history.borrow_mut().redo(&mut imp.board.borrow_mut());
        match res {
            Ok(true) => {}
            Ok(false) => tracing::debug!("nothing to redo"),
            Err(e) => tracing::error!("redo failed: {e}"),
        }
        self.prune_selection();
        self.update_title();
        self.queue_draw();
    }

    // ---- read access for features (crate::features::*) ----

    /// All items, bottom to top (a copy).
    pub fn items(&self) -> Vec<Item> {
        self.imp().board.borrow().items().to_vec()
    }

    pub fn item(&self, id: ItemId) -> Option<Item> {
        self.imp().board.borrow().item(id).cloned()
    }

    /// Decoded textures by asset (cheap: textures are reference-counted).
    pub fn textures(
        &self,
    ) -> std::collections::HashMap<shaddowref_core::board::AssetId, gtk::gdk::Texture> {
        self.imp().textures.borrow().clone()
    }

    /// The original file bytes of an image asset (cheap: reference-counted).
    pub fn asset_bytes(
        &self,
        asset: &shaddowref_core::board::AssetId,
    ) -> Option<shaddowref_core::format::AssetBytes> {
        self.imp().assets.borrow().get(asset).cloned()
    }

    pub fn camera(&self) -> shaddowref_core::camera::Camera {
        *self.imp().camera.borrow()
    }

    /// A copy of the board (for pure planning functions in core).
    pub fn imp_board_snapshot(&self) -> shaddowref_core::board::Board {
        self.imp().board.borrow().clone()
    }

    // ---- selection ----

    pub fn selection(&self) -> Vec<ItemId> {
        self.imp().selection.borrow().clone()
    }

    pub fn set_selection(&self, ids: Vec<ItemId>) {
        self.imp().selection.replace(ids);
        self.queue_draw();
        self.notify_state_changed();
    }

    pub fn is_selected(&self, id: ItemId) -> bool {
        self.imp().selection.borrow().contains(&id)
    }

    pub fn toggle_selected(&self, id: ItemId) {
        let mut sel = self.imp().selection.borrow_mut();
        match sel.iter().position(|&s| s == id) {
            Some(i) => {
                sel.remove(i);
            }
            None => sel.push(id),
        }
        drop(sel);
        self.queue_draw();
        self.notify_state_changed();
    }

    /// Drop selected ids that no longer exist (after delete/undo).
    fn prune_selection(&self) {
        let board = self.imp().board.borrow();
        self.imp()
            .selection
            .borrow_mut()
            .retain(|&id| board.item(id).is_some());
    }

    /// World bounds of the selection as committed (ignores any drag preview).
    pub fn selection_world_rect(&self) -> Option<Rect> {
        let sel = self.imp().selection.borrow();
        self.imp().board.borrow().bounds_of(&sel)
    }

    pub fn select_all(&self) {
        let ids = self
            .imp()
            .board
            .borrow()
            .items()
            .iter()
            .map(|i| i.id)
            .collect();
        self.set_selection(ids);
    }

    /// Replace every selected item with `f(item)` as one undo step.
    pub fn update_selected(&self, f: impl Fn(&Item) -> Item) {
        let items: Vec<Item> = {
            let board = self.imp().board.borrow();
            self.imp()
                .selection
                .borrow()
                .iter()
                .filter_map(|&id| board.item(id))
                .filter_map(|old| Some(f(old)).filter(|new| new != old))
                .collect()
        };
        if !items.is_empty() {
            self.apply_command(Command::Replace(items));
        }
    }

    /// Grayscale on for the whole selection, or off if all selected images already are.
    pub fn toggle_grayscale(&self) {
        let all_gray = {
            let board = self.imp().board.borrow();
            self.imp()
                .selection
                .borrow()
                .iter()
                .filter_map(|&id| board.item(id))
                .filter_map(|i| i.as_image())
                .all(|i| i.look.grayscale)
        };
        self.update_selected(|it| {
            let mut it = it.clone();
            if let Some(img) = it.as_image_mut() {
                img.look.grayscale = !all_gray;
            }
            it
        });
    }

    /// Delete the selection. Members of a deleted frame move up to its parent frame.
    pub fn delete_selection(&self) {
        let sel = self.selection();
        if !sel.is_empty() {
            let cmd = shaddowref_core::frames::remove(&self.imp().board.borrow(), &sel);
            self.apply_command(cmd);
        }
    }

    pub fn bring_to_front(&self) {
        self.reorder_with(|board, sel| board.order_bring_to_front(sel));
    }

    pub fn send_to_back(&self) {
        self.reorder_with(|board, sel| board.order_send_to_back(sel));
    }

    fn reorder_with(&self, f: impl Fn(&shaddowref_core::board::Board, &[ItemId]) -> Vec<ItemId>) {
        let sel = self.selection();
        if sel.is_empty() {
            return;
        }
        let (order, current): (Vec<ItemId>, Vec<ItemId>) = {
            let board = self.imp().board.borrow();
            (
                f(&board, &sel),
                board.items().iter().map(|i| i.id).collect(),
            )
        };
        if order != current {
            self.apply_command(Command::Reorder(order));
        }
    }

    /// Frame the selection, or everything if nothing is selected.
    pub fn frame_selection(&self) {
        match self.selection_world_rect() {
            Some(r) if self.width() > 0 => {
                let max_zoom = {
                    let board = self.imp().board.borrow();
                    shaddowref_core::camera::fit_zoom_cap(&board, &self.imp().selection.borrow())
                };
                self.imp().camera.borrow_mut().frame_capped(
                    r,
                    self.viewport(),
                    FRAME_MARGIN,
                    max_zoom,
                );
                self.queue_draw();
            }
            _ => self.frame_all(),
        }
    }

    // ---- adding images ----

    fn add_commands(&self, imgs: &[LoadedImage], positions: Vec<Vec2>) -> (Command, Vec<ItemId>) {
        let imp = self.imp();
        let mut textures = imp.textures.borrow_mut();
        let mut assets = imp.assets.borrow_mut();
        let mut board = imp.board.borrow_mut();
        let mut cmds = Vec::with_capacity(imgs.len());
        let mut ids = Vec::with_capacity(imgs.len());
        let added = unix_now();
        for (img, position) in imgs.iter().zip(positions) {
            textures
                .entry(img.asset.clone())
                .or_insert_with(|| img.texture());
            assets
                .entry(img.asset.clone())
                .or_insert_with(|| img.bytes.clone());
            let id = board.alloc_id();
            ids.push(id);
            let mut item = Item::image(id, img.asset.clone(), position, img.size());
            if let Some(data) = item.as_image_mut() {
                data.name = img.name.clone();
                data.added = added;
            }
            cmds.push(Command::AddItem(item));
        }
        (Command::Batch(cmds), ids)
    }

    fn add_images_with(&self, imgs: &[LoadedImage], positions: Vec<Vec2>) {
        if imgs.is_empty() {
            return;
        }
        let (cmd, _ids) = self.add_commands(imgs, positions);
        self.apply_command(cmd);
    }

    /// Whether async work started at `generation` may still touch this document.
    fn still_current(&self, generation: u64, what: &str) -> bool {
        let current = self.imp().generation.get() == generation;
        if !current {
            tracing::info!("{what} finished after the board was replaced; dropping it");
        }
        current
    }

    /// Add images in a row centered on `center` (world coordinates), as one undo step.
    /// `generation`: [`CanvasWidget::generation`] when the import started.
    pub fn add_images_at(&self, imgs: &[LoadedImage], center: Vec2, generation: u64) {
        if !self.still_current(generation, "import") {
            return;
        }
        let sizes: Vec<Vec2> = imgs.iter().map(LoadedImage::size).collect();
        self.add_images_with(imgs, row_layout(&sizes, center, PLACEMENT_GAP));
    }

    /// Add images in a row to the right of the existing content, as one undo step.
    pub fn append_images(&self, imgs: &[LoadedImage], generation: u64) {
        if !self.still_current(generation, "import") {
            return;
        }
        let start = self.imp().board.borrow().next_placement(PLACEMENT_GAP);
        let mut x = start.x;
        let positions = imgs
            .iter()
            .map(|img| {
                let p = Vec2::new(x, start.y);
                x += img.size().x + PLACEMENT_GAP;
                p
            })
            .collect();
        self.add_images_with(imgs, positions);
    }
}

/// The current time in Unix seconds, for `ImageData::added` (`None` if the clock is
/// before 1970).
pub(crate) fn unix_now() -> Option<i64> {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    i64::try_from(since.as_secs()).ok()
}
