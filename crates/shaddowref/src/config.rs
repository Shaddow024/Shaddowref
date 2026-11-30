//! Loading and live-reloading the user config file.

use crate::canvas::CanvasWidget;
use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;
use shaddowref_core::config::{Config, config_path};
use std::path::Path;

fn load(path: &Path) -> Config {
    match Config::load(path) {
        Ok(Some(c)) => {
            tracing::info!("loaded config from {}", path.display());
            c
        }
        Ok(None) => {
            tracing::debug!("no config at {}, using defaults", path.display());
            Config::default()
        }
        Err(e) => {
            tracing::warn!("{}: {e}; using defaults", path.display());
            Config::default()
        }
    }
}

/// Load the config into `canvas` and keep it updated when the file changes.
pub fn install(canvas: &CanvasWidget) {
    let Some(path) = config_path(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    ) else {
        tracing::warn!("neither XDG_CONFIG_HOME nor HOME is set; using default config");
        canvas.set_config(Config::default());
        return;
    };

    canvas.set_config(load(&path));

    let monitor = match gio::File::for_path(&path)
        .monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
    {
        Ok(m) => m,
        Err(e) => {
            tracing::debug!("cannot watch {}: {e}", path.display());
            return;
        }
    };

    let weak = canvas.downgrade();
    monitor.connect_changed(move |_, _, _, event| {
        use gio::FileMonitorEvent as E;
        // Skip `Changed`: it fires mid-write; `ChangesDoneHint` follows once the write is complete.
        if matches!(
            event,
            E::ChangesDoneHint | E::Created | E::Deleted | E::MovedIn | E::MovedOut | E::Renamed
        ) && let Some(canvas) = weak.upgrade()
        {
            canvas.set_config(load(&path));
        }
    });
    canvas.keep_alive(monitor);
}
