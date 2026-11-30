//! Small persistent UI state (not configuration): remembered folders etc.
//!
//! Lives in `$XDG_STATE_HOME/shaddowref/state.toml`. Written by the app; a missing or
//! unreadable file just means defaults.

use crate::config::{ConfigError, xdg_base};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    /// Folder of the last images added through the file picker.
    pub last_import_dir: Option<PathBuf>,
    /// Folder of the last board opened or saved through a file dialog.
    pub last_board_dir: Option<PathBuf>,
    /// Recently opened/saved boards, most recent first (at most [`MAX_RECENT`]).
    pub recent_boards: Vec<PathBuf>,
}

pub const MAX_RECENT: usize = 10;

/// `$XDG_STATE_HOME/shaddowref/state.toml` (default `~/.local/state/...`).
pub fn state_path(xdg_state_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    xdg_base(xdg_state_home, home, ".local/state").map(|b| b.join("shaddowref").join("state.toml"))
}

impl UiState {
    /// Move `path` to the front of the recent list (deduplicated, capped at [`MAX_RECENT`]).
    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent_boards.retain(|p| *p != path);
        self.recent_boards.insert(0, path);
        self.recent_boards.truncate(MAX_RECENT);
    }

    /// Load; missing or invalid files give the default state (invalid ones are reported in `Err`
    /// only for logging — callers should fall back to `UiState::default()`).
    pub fn load(path: &Path) -> Result<UiState, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(s) => Ok(toml::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(UiState::default()),
            Err(source) => Err(ConfigError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Write atomically (temp file + rename), creating the directory if needed.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let dir = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        let tmp = dir.join(format!(".state-{}.tmp", std::process::id()));
        let result = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path));
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }
}

/// Folder the image picker should open in: the remembered one if it still exists, else the
/// configured default if it exists, else `None` (toolkit default).
pub fn initial_import_folder(
    remembered: Option<&Path>,
    configured: Option<&Path>,
    is_dir: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    [remembered, configured]
        .into_iter()
        .flatten()
        .find(|p| is_dir(p))
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("shaddowref-state-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn state_path_follows_xdg() {
        assert_eq!(
            state_path(Some(OsStr::new("/s")), Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/s/shaddowref/state.toml"))
        );
        assert_eq!(
            state_path(None, Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/home/u/.local/state/shaddowref/state.toml"))
        );
    }

    #[test]
    fn save_and_load_roundtrip_creating_dirs() {
        let dir = tmp_dir("rt");
        let path = dir.join("nested/state.toml");
        let s = UiState {
            last_import_dir: Some(PathBuf::from("/home/u/Pictures/refs")),
            last_board_dir: Some(PathBuf::from("/home/u/Boards")),
            recent_boards: vec![PathBuf::from("/home/u/Boards/a.shref")],
        };
        s.save(&path).unwrap();
        assert_eq!(UiState::load(&path).unwrap(), s);
        // No temp files left behind.
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(names.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_missing_is_default_and_garbage_is_error() {
        let dir = tmp_dir("bad");
        assert_eq!(
            UiState::load(&dir.join("nope.toml")).unwrap(),
            UiState::default()
        );
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("state.toml");
        std::fs::write(&p, "last_import_dir = [[[").unwrap();
        assert!(UiState::load(&p).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unknown_keys_are_ignored_for_forward_compat() {
        let dir = tmp_dir("fwd");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("state.toml");
        std::fs::write(&p, "future_thing = 1\nlast_import_dir = \"/x\"\n").unwrap();
        assert_eq!(
            UiState::load(&p).unwrap().last_import_dir,
            Some(PathBuf::from("/x"))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn push_recent_moves_to_front_dedupes_and_caps() {
        let mut s = UiState::default();
        s.push_recent("/a.shref".into());
        s.push_recent("/b.shref".into());
        s.push_recent("/a.shref".into());
        assert_eq!(
            s.recent_boards,
            vec![PathBuf::from("/a.shref"), PathBuf::from("/b.shref")]
        );
        for i in 0..20 {
            s.push_recent(format!("/{i}.shref").into());
        }
        assert_eq!(s.recent_boards.len(), MAX_RECENT);
        assert_eq!(s.recent_boards[0], PathBuf::from("/19.shref"));
    }

    #[test]
    fn old_state_files_without_new_keys_still_load() {
        let dir = tmp_dir("old");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("state.toml");
        std::fs::write(&p, "last_import_dir = \"/x\"\n").unwrap();
        let s = UiState::load(&p).unwrap();
        assert!(s.recent_boards.is_empty() && s.last_board_dir.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn initial_folder_prefers_existing_remembered_then_configured() {
        let exists = |p: &Path| p != Path::new("/gone");
        let r = Some(Path::new("/remembered"));
        let c = Some(Path::new("/configured"));
        assert_eq!(
            initial_import_folder(r, c, exists),
            Some(PathBuf::from("/remembered"))
        );
        assert_eq!(
            initial_import_folder(Some(Path::new("/gone")), c, exists),
            Some(PathBuf::from("/configured"))
        );
        assert_eq!(
            initial_import_folder(None, c, exists),
            Some(PathBuf::from("/configured"))
        );
        assert_eq!(
            initial_import_folder(None, Some(Path::new("/gone")), exists),
            None
        );
        assert_eq!(initial_import_folder(None, None, exists), None);
    }
}
