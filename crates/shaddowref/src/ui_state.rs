//! Access to the persistent UI state file (`shaddowref_core::state::UiState`) off the UI thread.

use gtk::{gio, glib};
use gtk4 as gtk;
use shaddowref_core::state::{UiState, initial_import_folder, state_path};
use std::path::{Path, PathBuf};

fn path() -> Option<PathBuf> {
    state_path(
        std::env::var_os("XDG_STATE_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Blocking: read the UI state (defaults on any problem). Call from a worker thread.
pub fn load_blocking() -> UiState {
    let Some(path) = path() else {
        return UiState::default();
    };
    UiState::load(&path).unwrap_or_else(|e| {
        tracing::warn!("{}: {e}; ignoring", path.display());
        UiState::default()
    })
}

/// Modify and persist the UI state on a worker thread (fire and forget).
pub fn update(f: impl FnOnce(&mut UiState) + Send + 'static) {
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || {
            let path = path().ok_or_else(|| std::io::Error::other("no state directory"))?;
            let mut state = load_blocking();
            let before = state.clone();
            f(&mut state);
            if state == before {
                return Ok(());
            }
            state.save(&path)
        })
        .await;
        if let Ok(Err(e)) = result {
            tracing::warn!("could not save UI state: {e}");
        }
    });
}

/// Folder a file dialog should start in: `remembered(state)` if it still exists, else
/// `configured`, else none. Checked on a worker thread.
pub async fn initial_folder(
    remembered: impl FnOnce(&UiState) -> Option<PathBuf> + Send + 'static,
    configured: Option<PathBuf>,
) -> Option<gio::File> {
    gio::spawn_blocking(move || {
        let state = load_blocking();
        initial_import_folder(
            remembered(&state).as_deref(),
            configured.as_deref(),
            Path::is_dir,
        )
    })
    .await
    .ok()
    .flatten()
    .map(gio::File::for_path)
}
