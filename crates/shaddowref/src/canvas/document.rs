//! The canvas's document state: snapshot for saving, replacing the board on open, dirty/title,
//! and the lifecycle flags used by `crate::document`.

use super::CanvasWidget;
use super::input::Drag;
use crate::import;
use crate::import::decode::DecodedImage;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk4 as gtk;
use shaddowref_core::board::{AssetId, Board};
use shaddowref_core::camera::Camera;
use shaddowref_core::format::{AssetBytes, Document, View};
use shaddowref_core::history::{History, Revision};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Everything a save needs, captured on the UI thread. Cheap: asset bytes are shared.
pub struct Snapshot {
    pub doc: Document,
    pub assets: HashMap<AssetId, AssetBytes>,
    pub revision: Revision,
    pub generation: u64,
}

/// Clears the canvas's busy flag when dropped.
pub struct BusyGuard(CanvasWidget);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.imp().busy.set(false);
    }
}

impl CanvasWidget {
    pub fn is_dirty(&self) -> bool {
        self.imp().force_dirty.get() || self.imp().history.borrow().is_dirty()
    }

    pub fn is_empty(&self) -> bool {
        self.imp().board.borrow().items().is_empty()
    }

    pub fn file_path(&self) -> Option<PathBuf> {
        self.imp().file_path.borrow().clone()
    }

    pub fn revision(&self) -> Revision {
        self.imp().history.borrow().revision()
    }

    /// Identifies the current document; changes on open/new/restore.
    pub fn generation(&self) -> u64 {
        self.imp().generation.get()
    }

    /// Start a file operation; `None` if one is already running.
    pub fn try_busy(&self) -> Option<BusyGuard> {
        if self.imp().busy.replace(true) {
            tracing::debug!("file operation already in progress; ignoring");
            return None;
        }
        Some(BusyGuard(self.clone()))
    }

    pub fn is_busy(&self) -> bool {
        self.imp().busy.get()
    }

    pub fn set_saving(&self, saving: bool) {
        self.imp().saving.set(saving);
    }

    pub fn is_saving(&self) -> bool {
        self.imp().saving.get()
    }

    pub fn owns_recovery(&self) -> bool {
        self.imp().owns_recovery.get()
    }

    pub fn set_owns_recovery(&self, owns: bool) {
        self.imp().owns_recovery.set(owns);
    }

    /// Revision last written to the recovery file (for the current document).
    pub fn autosaved(&self) -> Option<Revision> {
        self.imp().autosaved.get()
    }

    /// Record a finished autosave, unless the document was replaced meanwhile.
    pub fn set_autosaved(&self, generation: u64, rev: Revision) {
        if generation == self.generation() {
            self.imp().autosaved.set(Some(rev));
        }
    }

    pub fn close_confirmed(&self) -> bool {
        self.imp().close_confirmed.get()
    }

    pub fn set_close_confirmed(&self) {
        self.imp().close_confirmed.set(true);
    }

    pub fn snapshot(&self) -> Snapshot {
        let imp = self.imp();
        let board = imp.board.borrow();
        let all_assets = imp.assets.borrow();
        let assets = board
            .items()
            .iter()
            .filter_map(|i| i.asset())
            .filter_map(|a| all_assets.get(a).map(|b| (a.clone(), b.clone())))
            .collect();
        let camera = imp.camera.borrow();
        Snapshot {
            doc: Document {
                items: board.items().to_vec(),
                view: Some(View {
                    pan: camera.pan(),
                    zoom: camera.zoom(),
                }),
            },
            assets,
            revision: imp.history.borrow().revision(),
            generation: imp.generation.get(),
        }
    }

    /// Replace the whole board (open / new / restore). Resets history, selection and any
    /// in-progress drag, and starts a new document generation.
    /// `dirty`: treat the new state as unsaved (recovery restore).
    pub fn replace_document(
        &self,
        doc: Document,
        assets: HashMap<AssetId, AssetBytes>,
        decoded: Vec<(AssetId, DecodedImage)>,
        path: Option<PathBuf>,
        dirty: bool,
    ) {
        let imp = self.imp();
        let board = match Board::from_items(doc.items) {
            Ok(b) => b,
            Err(e) => {
                tracing::error!("invalid board: {e}");
                Board::new()
            }
        };
        let has_items = !board.items().is_empty();
        imp.generation.set(imp.generation.get() + 1);
        imp.board.replace(board);
        imp.history.replace(History::default());
        imp.selection.replace(Vec::new());
        imp.drag.replace(Drag::None);
        imp.preview.set(None);
        imp.preview_on_top.set(false);
        imp.drag_ids.replace(Vec::new());
        imp.rubber.set(None);
        imp.drag_members.replace(Vec::new());
        imp.drop_frame.set(None);
        imp.frame_toggle.set(false);
        // Tool state belongs to the old board.
        imp.sketch.replace(None);
        self.set_arrow_tool(false);
        imp.textures.replace(
            decoded
                .into_iter()
                .map(|(id, d)| (id, import::texture_owned(d)))
                .collect(),
        );
        imp.assets.replace(assets);
        imp.file_path.replace(path);
        imp.force_dirty.set(dirty);
        imp.autosaved.set(None);
        match doc.view {
            Some(v) => {
                imp.camera.replace(Camera::new(v.pan, v.zoom));
            }
            None => {
                imp.camera.replace(Camera::default());
                if has_items {
                    self.frame_all();
                }
            }
        }
        self.update_title();
        self.queue_draw();
    }

    /// Record a finished save of `snapshot`'s state to `path`. Ignored (returns false) if the
    /// document was replaced while the save ran.
    pub fn mark_saved(&self, generation: u64, rev: Revision, path: PathBuf) -> bool {
        if generation != self.generation() {
            tracing::info!("save finished after the board was replaced; not marking it saved");
            return false;
        }
        let imp = self.imp();
        imp.history.borrow_mut().mark_saved_at(rev);
        // The file now contains the restored content; later edits are tracked by history.
        imp.force_dirty.set(false);
        imp.file_path.replace(Some(path));
        self.update_title();
        true
    }

    /// Window title: "● name.shref — Shaddowref" (dot while there are unsaved changes).
    pub fn update_title(&self) {
        let Some(window) = self.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let name = self
            .imp()
            .file_path
            .borrow()
            .as_deref()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned());
        let dot = if self.is_dirty() { "● " } else { "" };
        window.set_title(Some(&format!("{dot}{name} — Shaddowref")));
        self.notify_state_changed();
    }
}
