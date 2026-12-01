//! Board files: open / save / new, unsaved-changes prompts, recovery autosave.
//!
//! Rules that keep user work safe:
//! - Saving and loading run on worker threads. A save captures the history revision and the
//!   document generation when it starts; edits made meanwhile keep the board dirty, and a save
//!   that lands after the board was replaced is ignored.
//! - Only one file operation (save/open/new/close prompt/recovery prompt) runs at a time.
//! - The recovery file is only overwritten or deleted by the process that wrote or restored it
//!   ("owns" it). A recovery file left by a crash is offered on the first window of any start.
//! - Recovery is deleted only once its content is really obsolete: after a successful save, or
//!   after the board it protects was actually replaced or closed by the user's choice.

use crate::canvas::CanvasWidget;
use crate::import::decode;
use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use shaddowref_core::board::AssetId;
use shaddowref_core::config::recovery_path;
use shaddowref_core::format::{self, AssetBytes, Document};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const EXTENSION: &str = "shref";
/// How often the autosave timer checks whether a recovery save is due.
const AUTOSAVE_TICK: Duration = Duration::from_secs(5);

fn window_of(canvas: &CanvasWidget) -> Option<gtk::Window> {
    canvas.root().and_downcast::<gtk::Window>()
}

fn recovery_file() -> Option<PathBuf> {
    recovery_path(
        std::env::var_os("XDG_STATE_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Delete the recovery file regardless of who wrote it (explicit user choice).
fn delete_recovery_file() {
    if let Some(p) = recovery_file() {
        match std::fs::remove_file(&p) {
            Ok(()) => tracing::debug!("removed recovery file {}", p.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("could not remove {}: {e}", p.display()),
        }
    }
}

/// Delete the recovery file if this process owns it (its content is now obsolete).
fn release_recovery(canvas: &CanvasWidget) {
    if canvas.owns_recovery() {
        delete_recovery_file();
        canvas.set_owns_recovery(false);
    }
}

/// Remember a board that was successfully opened or saved: its folder and the recent list.
fn remember_board(path: &Path) {
    let path = path.to_path_buf();
    crate::ui_state::update(move |s| {
        s.last_board_dir = path.parent().map(Path::to_path_buf);
        s.push_recent(path);
    });
}

/// Folder the open/save board dialogs start in: remembered, else `[boards] default_folder`.
async fn board_folder(canvas: &CanvasWidget) -> Option<gio::File> {
    let home = std::env::var_os("HOME");
    let configured = canvas.config().boards.default_folder_path(home.as_deref());
    crate::ui_state::initial_folder(|s| s.last_board_dir.clone(), configured).await
}

fn shref_filter() -> (gtk::FileFilter, gio::ListStore) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Shaddowref boards"));
    filter.add_suffix(EXTENSION);
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    (filter, filters)
}

pub fn is_board_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

fn show_error(canvas: &CanvasWidget, message: &str, detail: impl std::fmt::Display) {
    tracing::error!("{message}: {detail}");
    gtk::AlertDialog::builder()
        .modal(true)
        .message(message)
        .detail(detail.to_string())
        .build()
        .show(window_of(canvas).as_ref());
}

// ---- save ----

async fn pick_save_path(canvas: &CanvasWidget) -> Option<PathBuf> {
    let (filter, filters) = shref_filter();
    let initial = canvas
        .file_path()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| format!("Untitled.{EXTENSION}"));
    // Start next to the current file, else the remembered/configured board folder.
    let folder = match canvas
        .file_path()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        Some(dir) => Some(gio::File::for_path(dir)),
        None => board_folder(canvas).await,
    };
    let dialog = gtk::FileDialog::builder()
        .title("Save board")
        .modal(true)
        .initial_name(initial)
        .filters(&filters)
        .default_filter(&filter)
        .build();
    dialog.set_initial_folder(folder.as_ref());
    let file = dialog.save_future(window_of(canvas).as_ref()).await.ok()?;
    Some(with_board_extension(file.path()?))
}

/// `path` with the board extension, if it has another one (or none).
pub fn with_board_extension(mut path: PathBuf) -> PathBuf {
    if !is_board_file(&path) {
        path.set_extension(EXTENSION);
    }
    path
}

/// Save the board (asking for a path if it has none, or if `save_as`). Returns true on success.
/// Callers must hold the busy guard.
pub async fn save(canvas: &CanvasWidget, save_as: bool) -> bool {
    let path = match canvas.file_path() {
        Some(p) if !save_as => p,
        _ => match pick_save_path(canvas).await {
            Some(p) => p,
            None => return false,
        },
    };
    match save_to(canvas, path).await {
        Ok(()) => true,
        Err(e) => {
            show_error(canvas, "Could not save the board", format!("{e:#}"));
            false
        }
    }
}

/// Save the board to `path` without any dialogs (also used by the IPC server). Updates the
/// dirty state, title, recovery and recent list like any save. Callers must hold the busy guard.
pub async fn save_to(canvas: &CanvasWidget, path: PathBuf) -> anyhow::Result<()> {
    let snap = canvas.snapshot();
    let (generation, revision) = (snap.generation, snap.revision);
    // Save through symlinks to the real file (the atomic rename would replace the link itself).
    let target = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    canvas.set_saving(true);
    let result =
        gio::spawn_blocking(move || format::save_atomic(&target, &snap.doc, &snap.assets)).await;
    canvas.set_saving(false);
    match result {
        Ok(Ok(())) => {
            tracing::info!("saved {}", path.display());
            remember_board(&path);
            if canvas.mark_saved(generation, revision, path) && !canvas.is_dirty() {
                release_recovery(canvas);
            }
            Ok(())
        }
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(anyhow::anyhow!("the save thread panicked")),
    }
}

pub fn spawn_save(canvas: &CanvasWidget, save_as: bool) {
    let Some(busy) = canvas.try_busy() else {
        return;
    };
    let canvas = canvas.clone();
    glib::spawn_future_local(async move {
        let _busy = busy;
        save(&canvas, save_as).await;
    });
}

// ---- unsaved changes ----

/// If there are unsaved changes, ask whether to save them. Returns true if it's OK to
/// continue (saved, discarded, or nothing to save) and false if the user cancelled.
/// Does not delete recovery: callers do that once the board is actually replaced or closed.
/// Callers must hold the busy guard.
pub async fn confirm_discard(canvas: &CanvasWidget) -> bool {
    // A note being edited holds uncommitted text: commit it so it counts as a change.
    crate::features::notes::finish_editing(canvas);
    if !canvas.is_dirty() {
        return true;
    }
    let dialog = gtk::AlertDialog::builder()
        .modal(true)
        .message("Save changes to this board?")
        .detail("Your changes will be lost if you don't save them.")
        .buttons(["Cancel", "Discard", "Save"])
        .cancel_button(0)
        .default_button(2)
        .build();
    match dialog.choose_future(window_of(canvas).as_ref()).await {
        Ok(2) => save(canvas, false).await,
        Ok(1) => true,
        _ => false,
    }
}

/// Ask before closing the window with unsaved changes.
pub fn install_close_guard(window: &gtk::ApplicationWindow, canvas: &CanvasWidget) {
    let canvas = canvas.clone();
    window.connect_close_request(move |window| {
        if canvas.close_confirmed() {
            return glib::Propagation::Proceed;
        }
        // Commit a note that is being edited, so its text is saved/prompted like any change.
        crate::features::notes::finish_editing(&canvas);
        // Don't close underneath a running save/open/prompt.
        let Some(busy) = canvas.try_busy() else {
            return glib::Propagation::Stop;
        };
        if !canvas.is_dirty() {
            release_recovery(&canvas);
            return glib::Propagation::Proceed;
        }
        let canvas = canvas.clone();
        let window = window.clone();
        glib::spawn_future_local(async move {
            let ok = confirm_discard(&canvas).await;
            drop(busy);
            if ok {
                release_recovery(&canvas);
                canvas.set_close_confirmed();
                window.close();
            }
        });
        glib::Propagation::Stop
    });
}

// ---- open / new ----

type Loaded = (
    Document,
    HashMap<AssetId, AssetBytes>,
    Vec<(AssetId, decode::DecodedImage)>,
);

fn load_and_decode(path: &Path, max_dim: u32) -> Result<Loaded, format::FormatError> {
    let (doc, assets) = format::load(path)?;
    let inputs: Vec<(AssetId, &[u8])> = assets.iter().map(|(k, v)| (k.clone(), &v[..])).collect();
    let decoded = decode::decode_all(&inputs, max_dim);
    Ok((doc, assets, decoded))
}

/// Load a board file into the canvas (no unsaved-changes check). `recovered`: it's the
/// recovery autosave, so the result is untitled and unsaved. Input is disabled while loading
/// so no edits can be made that the load would then silently replace.
/// Callers must hold the busy guard.
async fn open_path(canvas: &CanvasWidget, path: PathBuf, recovered: bool) -> bool {
    match load_into(canvas, path.clone(), recovered).await {
        Ok(()) => true,
        Err(e) => {
            show_error(
                canvas,
                &format!("Could not open {}", path.display()),
                format!("{e:#}"),
            );
            false
        }
    }
}

/// Load a board file into the canvas without dialogs or an unsaved-changes check (also used
/// by the IPC server). Input is disabled while loading so no edits can be made that the load
/// would then silently replace. Callers must hold the busy guard.
pub async fn load_into(
    canvas: &CanvasWidget,
    path: PathBuf,
    recovered: bool,
) -> anyhow::Result<()> {
    let max_dim = canvas.config().import.max_image_dimension;
    let source = path.clone();
    canvas.set_sensitive(false);
    let result = gio::spawn_blocking(move || load_and_decode(&source, max_dim)).await;
    canvas.set_sensitive(true);
    canvas.grab_focus();
    match result {
        Ok(Ok((doc, assets, decoded))) => {
            tracing::info!("opened {} ({} images)", path.display(), doc.items.len());
            // The previous board is gone now, so its recovery data is obsolete.
            release_recovery(canvas);
            if !recovered {
                remember_board(&path);
            }
            let file = (!recovered).then_some(path);
            canvas.replace_document(doc, assets, decoded, file, recovered);
            if recovered {
                // We now protect this content; our autosaves may overwrite the file.
                canvas.set_owns_recovery(true);
            }
            Ok(())
        }
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(anyhow::anyhow!("the loader thread panicked")),
    }
}

pub fn spawn_open(canvas: &CanvasWidget) {
    let Some(busy) = canvas.try_busy() else {
        return;
    };
    let canvas = canvas.clone();
    glib::spawn_future_local(async move {
        let _busy = busy;
        // Pick first, then ask about unsaved changes: cancelling the chooser costs nothing.
        let (filter, filters) = shref_filter();
        let dialog = gtk::FileDialog::builder()
            .title("Open board")
            .modal(true)
            .filters(&filters)
            .default_filter(&filter)
            .build();
        dialog.set_initial_folder(board_folder(&canvas).await.as_ref());
        let Ok(file) = dialog.open_future(window_of(&canvas).as_ref()).await else {
            return;
        };
        let Some(path) = file.path() else { return };
        if confirm_discard(&canvas).await {
            open_path(&canvas, path, false).await;
        }
    });
}

/// Show the recent-boards list; picking one opens it (asking about unsaved changes first).
pub fn spawn_open_recent(canvas: &CanvasWidget) {
    let canvas = canvas.clone();
    glib::spawn_future_local(async move {
        // Only offer boards that still exist (checked off the UI thread).
        let recent = gio::spawn_blocking(|| {
            crate::ui_state::load_blocking()
                .recent_boards
                .into_iter()
                .filter(|p| p.is_file())
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let Some(window) = window_of(&canvas) else {
            return;
        };
        let weak = canvas.downgrade();
        crate::recent::show(&window, recent, move |path| {
            let Some(canvas) = weak.upgrade() else { return };
            let Some(busy) = canvas.try_busy() else {
                return;
            };
            glib::spawn_future_local(async move {
                let _busy = busy;
                if confirm_discard(&canvas).await {
                    open_path(&canvas, path, false).await;
                }
            });
        });
    });
}

pub fn spawn_new(canvas: &CanvasWidget) {
    let Some(busy) = canvas.try_busy() else {
        return;
    };
    let canvas = canvas.clone();
    glib::spawn_future_local(async move {
        let _busy = busy;
        if confirm_discard(&canvas).await {
            release_recovery(&canvas);
            canvas.replace_document(Document::default(), HashMap::new(), Vec::new(), None, false);
        }
    });
}

/// Handle files from the command line (or forwarded to the running instance): on a freshly
/// created window, first offer a crash recovery; then open the first board (asking about
/// unsaved changes) and import the images.
pub fn spawn_handle_cli(
    canvas: &CanvasWidget,
    created: bool,
    board: Option<PathBuf>,
    images: Vec<gio::File>,
) {
    let canvas = canvas.clone();
    glib::spawn_future_local(async move {
        if created {
            offer_recovery(&canvas).await;
        }
        if let Some(board) = board {
            match canvas.try_busy() {
                Some(_busy) => {
                    if confirm_discard(&canvas).await {
                        open_path(&canvas, board, false).await;
                    }
                }
                None => tracing::warn!("busy; not opening {}", board.display()),
            }
        }
        if !images.is_empty() {
            crate::import::load_files(&canvas, images);
        }
    });
}

// ---- recovery autosave ----

/// Periodically write unsaved changes to the recovery file (never to the user's own file).
pub fn install_autosave(canvas: &CanvasWidget) {
    let weak = canvas.downgrade();
    let last = std::cell::Cell::new(Instant::now());
    let in_flight = std::rc::Rc::new(std::cell::Cell::new(false));
    glib::timeout_add_local(AUTOSAVE_TICK, move || {
        let Some(canvas) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let cfg = canvas.config().autosave;
        let due = last.get().elapsed() >= Duration::from_secs(cfg.interval_secs.max(1));
        if !cfg.enabled
            || !due
            || in_flight.get()
            || canvas.is_saving()
            || !canvas.is_dirty()
            || canvas.autosaved() == Some(canvas.revision())
        {
            return glib::ControlFlow::Continue;
        }
        last.set(Instant::now());
        let Some(path) = recovery_file() else {
            return glib::ControlFlow::Continue;
        };
        // Never clobber recovery data from another session that the user chose to keep.
        if !canvas.owns_recovery() && path.exists() {
            tracing::warn!(
                "{} belongs to another session; not autosaving over it",
                path.display()
            );
            return glib::ControlFlow::Continue;
        }
        let snap = canvas.snapshot();
        if snap.doc.items.is_empty() {
            release_recovery(&canvas);
            canvas.set_autosaved(snap.generation, snap.revision);
            return glib::ControlFlow::Continue;
        }
        let (generation, revision) = (snap.generation, snap.revision);
        in_flight.set(true);
        canvas.set_owns_recovery(true);
        let weak = canvas.downgrade();
        let in_flight = in_flight.clone();
        glib::spawn_future_local(async move {
            let target = path.clone();
            let result =
                gio::spawn_blocking(move || format::save_atomic(&target, &snap.doc, &snap.assets))
                    .await;
            in_flight.set(false);
            let Some(c) = weak.upgrade() else { return };
            match result {
                Ok(Ok(())) => {
                    tracing::debug!("autosaved to {}", path.display());
                    if generation == c.generation() && c.is_dirty() {
                        c.set_autosaved(generation, revision);
                    } else {
                        // Saved, discarded or replaced while we were writing: it's stale.
                        release_recovery(&c);
                    }
                }
                Ok(Err(e)) => tracing::warn!("autosave failed: {e}"),
                Err(_) => tracing::warn!("autosave thread panicked"),
            }
        });
        glib::ControlFlow::Continue
    });
}

/// If a recovery file exists (left by a crash or an unanswered prompt), offer to restore it.
/// Escape / closing the dialog keeps the file for later; only "Discard" deletes it.
pub async fn offer_recovery(canvas: &CanvasWidget) {
    let Some(path) = recovery_file().filter(|p| p.exists()) else {
        return;
    };
    let Some(_busy) = canvas.try_busy() else {
        return;
    };
    let when = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| glib::DateTime::from_unix_local(d.as_secs() as i64).ok())
        .and_then(|d| d.format("%Y-%m-%d %H:%M").ok())
        .map(|s| format!(" (autosaved {s})"))
        .unwrap_or_default();
    let dialog = gtk::AlertDialog::builder()
        .modal(true)
        .message("Restore unsaved board?")
        .detail(format!(
            "Shaddowref found changes that were never saved{when}."
        ))
        .buttons(["Keep for later", "Discard", "Restore"])
        .cancel_button(0)
        .default_button(2)
        .build();
    match dialog.choose_future(window_of(canvas).as_ref()).await {
        Ok(2) => {
            open_path(canvas, path, true).await;
        }
        Ok(1) => delete_recovery_file(),
        _ => tracing::info!("keeping {} for later", path.display()),
    }
}
