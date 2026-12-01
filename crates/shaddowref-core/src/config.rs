//! User configuration, read from `$XDG_CONFIG_HOME/shaddowref/config.toml`.
//!
//! The app never writes this file. Missing file or keys mean defaults.

use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Commented template with every option at its default value.
pub const DEFAULT_CONFIG_TOML: &str = include_str!("default_config.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Parse `#rrggbb` or `#rrggbbaa`.
    pub fn parse_hex(s: &str) -> Option<Color> {
        let hex = s.strip_prefix('#')?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Color {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a: if hex.len() == 8 { byte(6)? } else { 255 },
        })
    }
}

impl TryFrom<String> for Color {
    type Error = String;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Color::parse_hex(&s)
            .ok_or_else(|| format!("invalid color {s:?}, expected \"#rrggbb\" or \"#rrggbbaa\""))
    }
}

impl From<Color> for String {
    fn from(c: Color) -> String {
        if c.a == 255 {
            format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
        }
    }
}

/// How the background grid is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GridStyle {
    #[default]
    Dots,
    Lines,
    None,
}

/// Allowed `canvas.grid_size` range (world units).
pub const GRID_SIZE_RANGE: std::ops::RangeInclusive<f64> = 4.0..=1000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CanvasConfig {
    pub background: Color,
    pub zoom_speed: f64,
    pub smooth_scaling: bool,
    /// Background grid: dots, lines or none.
    pub grid_style: GridStyle,
    /// World units between grid points (also the Ctrl-snap step when moving).
    pub grid_size: f64,
    /// Removed setting (click-through mode); accepted and ignored so older configs load.
    #[serde(rename = "click_through_opacity", skip_serializing)]
    pub removed_click_through_opacity: Option<f64>,
}

impl Default for CanvasConfig {
    fn default() -> Self {
        Self {
            background: Color::rgb(0x17, 0x17, 0x17),
            zoom_speed: 1.15,
            smooth_scaling: true,
            grid_style: GridStyle::Dots,
            grid_size: 50.0,
            removed_click_through_opacity: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ImportConfig {
    pub download_timeout_secs: u64,
    pub max_image_dimension: u32,
    /// Folder the "add images" picker starts in when there is no remembered folder.
    /// `~` is expanded. See [`ImportConfig::default_folder_path`].
    pub default_folder: Option<String>,
}

impl ImportConfig {
    /// `default_folder` with `~` expanded against `home`.
    pub fn default_folder_path(&self, home: Option<&OsStr>) -> Option<PathBuf> {
        self.default_folder.as_deref().map(|f| expand_home(f, home))
    }
}

/// Expand a leading `~` or `~/` to `home` (left unchanged if `home` is unknown).
pub fn expand_home(path: &str, home: Option<&OsStr>) -> PathBuf {
    let home = home.filter(|h| !h.is_empty());
    match (path, home) {
        ("~", Some(h)) => PathBuf::from(h),
        (p, Some(h)) if p.starts_with("~/") => Path::new(h).join(&p[2..]),
        (p, _) => PathBuf::from(p),
    }
}

impl Default for ImportConfig {
    fn default() -> Self {
        Self {
            download_timeout_secs: 15,
            max_image_dimension: 16384,
            default_folder: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoardsConfig {
    /// Folder the open/save board dialogs start in when there is no remembered folder.
    pub default_folder: Option<String>,
}

impl BoardsConfig {
    pub fn default_folder_path(&self, home: Option<&OsStr>) -> Option<PathBuf> {
        self.default_folder.as_deref().map(|f| expand_home(f, home))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutosaveConfig {
    pub enabled: bool,
    pub interval_secs: u64,
}

impl Default for AutosaveConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_secs: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IpcConfig {
    pub enabled: bool,
}

impl Default for IpcConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// UI colours. Neutral greys are fixed; everything highlighted uses the accent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeConfig {
    /// Selection, handles, key labels, active toggles. Alpha is ignored.
    pub accent: Color,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            accent: crate::theme::DEFAULT_ACCENT,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub canvas: CanvasConfig,
    pub theme: ThemeConfig,
    pub import: ImportConfig,
    pub boards: BoardsConfig,
    pub autosave: AutosaveConfig,
    pub ipc: IpcConfig,
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid config: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("invalid config: {0}")]
    Invalid(String),
}

impl Config {
    pub fn from_toml_str(s: &str) -> Result<Config, ConfigError> {
        let config: Config = toml::from_str(s)?;
        config.validate()?;
        Ok(config)
    }

    /// Load from `path`. `Ok(None)` if the file does not exist.
    pub fn load(path: &Path) -> Result<Option<Config>, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(s) => Self::from_toml_str(&s).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(ConfigError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    fn validate(&self) -> Result<(), ConfigError> {
        let z = self.canvas.zoom_speed;
        // Written so that NaN fails too.
        if !(z > 1.0 && z <= 4.0) {
            return Err(ConfigError::Invalid(format!(
                "canvas.zoom_speed must be > 1.0 and <= 4.0, got {z}"
            )));
        }
        let g = self.canvas.grid_size;
        if !GRID_SIZE_RANGE.contains(&g) {
            return Err(ConfigError::Invalid(format!(
                "canvas.grid_size must be between {} and {}, got {g}",
                GRID_SIZE_RANGE.start(),
                GRID_SIZE_RANGE.end()
            )));
        }
        Ok(())
    }
}

/// Resolve the config file path per the XDG base directory spec.
/// A relative `XDG_CONFIG_HOME` is invalid and ignored.
pub fn config_path(xdg_config_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    xdg_base(xdg_config_home, home, ".config")
        .map(|base| base.join("shaddowref").join("config.toml"))
}

/// Where the recovery autosave lives, per the XDG base directory spec
/// (`$XDG_STATE_HOME/shaddowref/recovery.shref`, default `~/.local/state/...`).
pub fn recovery_path(xdg_state_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    xdg_base(xdg_state_home, home, ".local/state")
        .map(|base| base.join("shaddowref").join("recovery.shref"))
}

/// `$XDG_*` if set and absolute, else `$HOME/<fallback>`.
pub(crate) fn xdg_base(
    xdg: Option<&OsStr>,
    home: Option<&OsStr>,
    fallback: &str,
) -> Option<PathBuf> {
    xdg.map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            home.filter(|h| !h.is_empty())
                .map(|h| Path::new(h).join(fallback))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_template_matches_default_struct() {
        assert_eq!(
            Config::from_toml_str(DEFAULT_CONFIG_TOML).unwrap(),
            Config::default()
        );
    }

    #[test]
    fn empty_file_is_default() {
        assert_eq!(Config::from_toml_str("").unwrap(), Config::default());
    }

    #[test]
    fn partial_override_keeps_other_defaults() {
        let c = Config::from_toml_str("[canvas]\nbackground = \"#ff8000\"\n").unwrap();
        assert_eq!(c.canvas.background, Color::rgb(255, 128, 0));
        assert_eq!(c.canvas.zoom_speed, CanvasConfig::default().zoom_speed);
        assert_eq!(c.autosave, AutosaveConfig::default());
    }

    #[test]
    fn unknown_key_is_an_error() {
        let err = Config::from_toml_str("[canvas]\nbackgrund = \"#000000\"\n").unwrap_err();
        assert!(err.to_string().contains("backgrund"), "{err}");
    }

    #[test]
    fn bad_color_is_an_error() {
        assert!(Config::from_toml_str("[canvas]\nbackground = \"red\"\n").is_err());
    }

    #[test]
    fn theme_accent_parses_and_defaults() {
        let c = Config::from_toml_str("[theme]\naccent = \"#e5b567\"\n").unwrap();
        assert_eq!(c.theme.accent, Color::rgb(0xe5, 0xb5, 0x67));
        assert_eq!(c.canvas, CanvasConfig::default());
        assert_eq!(Config::default().theme.accent, crate::theme::DEFAULT_ACCENT);
    }

    #[test]
    fn bad_theme_is_an_error() {
        assert!(Config::from_toml_str("[theme]\naccent = \"blue\"\n").is_err());
        assert!(Config::from_toml_str("[theme]\naccnet = \"#000000\"\n").is_err());
    }

    #[test]
    fn zoom_speed_out_of_range_is_an_error() {
        for v in ["1.0", "0.5", "4.5", "nan"] {
            let s = format!("[canvas]\nzoom_speed = {v}\n");
            assert!(
                matches!(Config::from_toml_str(&s), Err(ConfigError::Invalid(_))),
                "zoom_speed = {v} should be rejected"
            );
        }
    }

    #[test]
    fn grid_settings_parse() {
        let c = Config::from_toml_str("[canvas]\ngrid_style = \"lines\"\ngrid_size = 32\n");
        let c = c.unwrap();
        assert_eq!(c.canvas.grid_style, GridStyle::Lines);
        assert_eq!(c.canvas.grid_size, 32.0);
        let c = Config::from_toml_str("[canvas]\ngrid_style = \"none\"\n").unwrap();
        assert_eq!(c.canvas.grid_style, GridStyle::None);
        assert_eq!(Config::default().canvas.grid_style, GridStyle::Dots);
        assert_eq!(Config::default().canvas.grid_size, 50.0);
    }

    #[test]
    fn bad_grid_settings_are_errors() {
        assert!(Config::from_toml_str("[canvas]\ngrid_style = \"hex\"\n").is_err());
        for v in ["0", "3.9", "1000.5", "-50", "nan", "inf"] {
            let s = format!("[canvas]\ngrid_size = {v}\n");
            assert!(
                matches!(Config::from_toml_str(&s), Err(ConfigError::Invalid(_))),
                "grid_size = {v} should be rejected"
            );
        }
        assert!(Config::from_toml_str("[canvas]\ngrid_size = 4\n").is_ok());
        assert!(Config::from_toml_str("[canvas]\ngrid_size = 1000\n").is_ok());
    }

    #[test]
    fn color_parsing() {
        assert_eq!(
            Color::parse_hex("#1e1e1e"),
            Some(Color::rgb(0x1e, 0x1e, 0x1e))
        );
        assert_eq!(
            Color::parse_hex("#FFFFFF80"),
            Some(Color {
                r: 255,
                g: 255,
                b: 255,
                a: 0x80
            })
        );
        for bad in ["", "#", "1e1e1e", "#1e1e1", "#1e1e1e1", "#gggggg", "#ééé"] {
            assert_eq!(Color::parse_hex(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn color_roundtrips_to_string() {
        let c = Color {
            r: 1,
            g: 2,
            b: 3,
            a: 4,
        };
        assert_eq!(Color::try_from(String::from(c)).unwrap(), c);
        assert_eq!(String::from(Color::rgb(0xab, 0xcd, 0xef)), "#abcdef");
    }

    #[test]
    fn config_path_prefers_absolute_xdg() {
        let p = config_path(Some(OsStr::new("/x/cfg")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/x/cfg/shaddowref/config.toml")));
    }

    #[test]
    fn config_path_falls_back_to_home() {
        let expected = Some(PathBuf::from("/home/u/.config/shaddowref/config.toml"));
        assert_eq!(config_path(None, Some(OsStr::new("/home/u"))), expected);
        assert_eq!(
            config_path(Some(OsStr::new("")), Some(OsStr::new("/home/u"))),
            expected
        );
        assert_eq!(
            config_path(Some(OsStr::new("rel/cfg")), Some(OsStr::new("/home/u"))),
            expected
        );
    }

    #[test]
    fn recovery_path_follows_xdg_state_home() {
        assert_eq!(
            recovery_path(Some(OsStr::new("/x/state")), Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/x/state/shaddowref/recovery.shref"))
        );
        let fallback = Some(PathBuf::from(
            "/home/u/.local/state/shaddowref/recovery.shref",
        ));
        assert_eq!(recovery_path(None, Some(OsStr::new("/home/u"))), fallback);
        assert_eq!(
            recovery_path(Some(OsStr::new("rel")), Some(OsStr::new("/home/u"))),
            fallback
        );
        assert_eq!(recovery_path(None, None), None);
    }

    #[test]
    fn boards_default_folder() {
        let c = Config::from_toml_str("[boards]\ndefault_folder = \"~/Boards\"\n").unwrap();
        assert_eq!(
            c.boards.default_folder_path(Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/home/u/Boards"))
        );
        assert_eq!(Config::default().boards.default_folder, None);
    }

    #[test]
    fn configs_with_removed_keys_still_load() {
        // Written by --print-default-config before click-through mode was removed.
        let c = Config::from_toml_str("[canvas]\nclick_through_opacity = 0.5\nzoom_speed = 1.2\n")
            .unwrap();
        assert_eq!(
            c.canvas.zoom_speed, 1.2,
            "the rest of the config still applies"
        );
    }

    #[test]
    fn expand_home_variants() {
        let home = Some(OsStr::new("/home/u"));
        assert_eq!(expand_home("~", home), PathBuf::from("/home/u"));
        assert_eq!(
            expand_home("~/Pictures", home),
            PathBuf::from("/home/u/Pictures")
        );
        assert_eq!(expand_home("/abs/dir", home), PathBuf::from("/abs/dir"));
        assert_eq!(expand_home("~other/x", home), PathBuf::from("~other/x"));
        assert_eq!(expand_home("~/x", None), PathBuf::from("~/x"));
    }

    #[test]
    fn default_folder_is_optional_and_expanded() {
        assert_eq!(Config::default().import.default_folder, None);
        let c = Config::from_toml_str("[import]\ndefault_folder = \"~/Refs\"\n").unwrap();
        assert_eq!(
            c.import.default_folder_path(Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/home/u/Refs"))
        );
    }

    #[test]
    fn config_path_none_without_any_base() {
        assert_eq!(config_path(None, None), None);
    }

    #[test]
    fn load_missing_file_is_none() {
        let p = std::env::temp_dir().join("shaddowref-test-does-not-exist/config.toml");
        assert!(Config::load(&p).unwrap().is_none());
    }

    #[test]
    fn load_reads_file() {
        let dir = std::env::temp_dir().join(format!("shaddowref-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.toml");
        std::fs::write(&p, "[autosave]\nenabled = false\n").unwrap();
        let c = Config::load(&p).unwrap().unwrap();
        assert!(!c.autosave.enabled);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
