//! Keyboard shortcuts: key combos → [`Action`]s.
//!
//! Combos are written as strings like `"h"`, `"shift+h"` or `"ctrl+shift+Home"`.
//! The key part is an XKB keysym name (case-insensitive). Shifted letters are written
//! as `shift+<lowercase letter>`. The default table lives here; `hotkeys.md` documents it.
//!
//! Step-modifier rule: for scalable actions (pan, zoom), Shift makes the step finer and
//! Ctrl coarser, without needing separate bindings. See [`Keymap::resolve`].

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub super_: bool,
}

/// A normalized key combo. `key` is the lowercase keysym name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub mods: Modifiers,
    pub key: String,
}

#[derive(Debug, Error, PartialEq)]
pub enum KeymapError {
    #[error("empty key combo")]
    Empty,
    #[error("key combo {0:?} has no key")]
    MissingKey(String),
    #[error("unknown modifier {0:?} (expected ctrl, shift, alt or super)")]
    UnknownModifier(String),
    #[error("modifier {0:?} given twice")]
    DuplicateModifier(String),
}

impl KeyCombo {
    pub fn new(mods: Modifiers, key: &str) -> Self {
        Self {
            mods,
            key: key.to_ascii_lowercase(),
        }
    }

    pub fn parse(s: &str) -> Result<KeyCombo, KeymapError> {
        if s.trim().is_empty() {
            return Err(KeymapError::Empty);
        }
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let key = parts.pop().unwrap_or_default();
        if key.is_empty() {
            return Err(KeymapError::MissingKey(s.to_owned()));
        }
        let mut mods = Modifiers::default();
        for m in parts {
            let flag = match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut mods.ctrl,
                "shift" => &mut mods.shift,
                "alt" | "mod1" => &mut mods.alt,
                "super" | "mod4" | "logo" => &mut mods.super_,
                _ => return Err(KeymapError::UnknownModifier(m.to_owned())),
            };
            if std::mem::replace(flag, true) {
                return Err(KeymapError::DuplicateModifier(m.to_owned()));
            }
        }
        Ok(KeyCombo::new(mods, key))
    }
}

impl std::fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let m = self.mods;
        for (on, name) in [
            (m.ctrl, "ctrl"),
            (m.alt, "alt"),
            (m.super_, "super"),
            (m.shift, "shift"),
        ] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&self.key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    PanLeft,
    PanDown,
    PanUp,
    PanRight,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ViewAll,
    Paste,
    ImportImages,
    Undo,
    Redo,
    DeleteSelection,
    SelectAll,
    ClearSelection,
    BringToFront,
    SendToBack,
    ViewSelection,
    NewBoard,
    OpenBoard,
    OpenRecent,
    SaveBoard,
    SaveBoardAs,
    RotateClockwise,
    RotateCounterClockwise,
    FlipHorizontal,
    FlipVertical,
    ToggleGrayscale,
    CropImage,
    ResetCrop,
    Arrange,
    ExportPng,
    AddNote,
    EditNote,
    ToggleBold,
    ToggleUnderline,
    ShowHelp,
    AddFrame,
    ArrowTool,
    ToggleItalic,
    Copy,
    ToggleGrid,
    Duplicate,
}

impl Action {
    pub const ALL: &[Action] = &[
        Action::PanLeft,
        Action::PanDown,
        Action::PanUp,
        Action::PanRight,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomReset,
        Action::ViewAll,
        Action::Paste,
        Action::ImportImages,
        Action::Undo,
        Action::Redo,
        Action::DeleteSelection,
        Action::SelectAll,
        Action::ClearSelection,
        Action::BringToFront,
        Action::SendToBack,
        Action::ViewSelection,
        Action::NewBoard,
        Action::OpenBoard,
        Action::OpenRecent,
        Action::SaveBoard,
        Action::SaveBoardAs,
        Action::RotateClockwise,
        Action::RotateCounterClockwise,
        Action::FlipHorizontal,
        Action::FlipVertical,
        Action::ToggleGrayscale,
        Action::CropImage,
        Action::ResetCrop,
        Action::Arrange,
        Action::ExportPng,
        Action::AddNote,
        Action::EditNote,
        Action::ToggleBold,
        Action::ToggleUnderline,
        Action::ShowHelp,
        Action::AddFrame,
        Action::ArrowTool,
        Action::ToggleItalic,
        Action::Copy,
        Action::ToggleGrid,
        Action::Duplicate,
    ];

    /// File actions are grouped below a separator in the space menu.
    pub fn is_file_action(self) -> bool {
        self.menu_group() == MenuGroup::File
    }

    /// Which group of the space menu this action belongs to. The menu lists the groups in
    /// [`MenuGroup`] order with a separator between them.
    pub fn menu_group(self) -> MenuGroup {
        use Action::*;
        match self {
            ImportImages | Paste | AddNote | AddFrame | ArrowTool => MenuGroup::Add,
            Copy | Duplicate | DeleteSelection | Arrange | Undo | Redo | SelectAll
            | ClearSelection | BringToFront | SendToBack => MenuGroup::Edit,
            RotateClockwise
            | RotateCounterClockwise
            | FlipHorizontal
            | FlipVertical
            | ToggleGrayscale
            | CropImage
            | ResetCrop => MenuGroup::Image,
            EditNote | ToggleBold | ToggleUnderline | ToggleItalic => MenuGroup::Text,
            PanLeft | PanDown | PanUp | PanRight | ZoomIn | ZoomOut | ZoomReset | ViewAll
            | ViewSelection | ShowHelp | ToggleGrid => MenuGroup::View,
            NewBoard | OpenBoard | OpenRecent | SaveBoard | SaveBoardAs | ExportPng => {
                MenuGroup::File
            }
        }
    }

    /// Help-overlay groups, in display order.
    pub const CATEGORIES: &[&str] = &[
        "Navigation",
        "Selection & editing",
        "Images",
        "Notes",
        "Frames & arrows",
        "Files & import",
        "View",
    ];

    /// Which [`Action::CATEGORIES`] group this action belongs to.
    pub fn category(self) -> &'static str {
        use Action::*;
        match self {
            PanLeft | PanDown | PanUp | PanRight | ZoomIn | ZoomOut | ZoomReset | ViewAll
            | ViewSelection => "Navigation",
            Undo | Redo | DeleteSelection | SelectAll | ClearSelection | BringToFront
            | SendToBack | Arrange | Duplicate => "Selection & editing",
            RotateClockwise
            | RotateCounterClockwise
            | FlipHorizontal
            | FlipVertical
            | ToggleGrayscale
            | CropImage
            | ResetCrop => "Images",
            AddNote | EditNote | ToggleBold | ToggleUnderline | ToggleItalic => "Notes",
            AddFrame | ArrowTool => "Frames & arrows",
            NewBoard | OpenBoard | OpenRecent | SaveBoard | SaveBoardAs | ExportPng | Paste
            | ImportImages | Copy => "Files & import",
            ShowHelp | ToggleGrid => "View",
        }
    }

    /// Short human-readable label, shown in the space menu.
    pub fn description(self) -> &'static str {
        match self {
            Action::PanLeft => "Pan left",
            Action::PanDown => "Pan down",
            Action::PanUp => "Pan up",
            Action::PanRight => "Pan right",
            Action::ZoomIn => "Zoom in",
            Action::ZoomOut => "Zoom out",
            Action::ZoomReset => "Zoom to 100%",
            Action::ViewAll => "View all (fit everything in the window)",
            Action::Paste => "Paste",
            Action::ImportImages => "Add images…",
            Action::Undo => "Undo",
            Action::Redo => "Redo",
            Action::DeleteSelection => "Delete selection",
            Action::SelectAll => "Select all",
            Action::ClearSelection => "Clear selection",
            Action::BringToFront => "Bring to front",
            Action::SendToBack => "Send to back",
            Action::ViewSelection => "View selection (fit it in the window)",
            Action::NewBoard => "New board",
            Action::OpenBoard => "Open board…",
            Action::OpenRecent => "Open recent…",
            Action::SaveBoard => "Save board",
            Action::SaveBoardAs => "Save board as…",
            Action::RotateClockwise => "Rotate clockwise",
            Action::RotateCounterClockwise => "Rotate counter-clockwise",
            Action::FlipHorizontal => "Flip horizontal",
            Action::FlipVertical => "Flip vertical",
            Action::Copy => "Copy to the clipboard",
            Action::ToggleGrid => "Toggle the background grid",
            Action::Duplicate => "Duplicate the selection",
            Action::ToggleGrayscale => "Toggle grayscale",
            Action::CropImage => "Crop image",
            Action::ResetCrop => "Reset crop",
            Action::Arrange => "Arrange images",
            Action::ExportPng => "Export as PNG…",
            Action::AddNote => "Add a text note",
            Action::EditNote => "Edit note text / frame title",
            Action::ToggleBold => "Toggle bold (notes, frame titles)",
            Action::ToggleUnderline => "Toggle underline (notes, frame titles)",
            Action::ToggleItalic => "Toggle italic (notes, frame titles)",
            Action::ShowHelp => "Show all hotkeys",
            Action::AddFrame => "Add a frame (around the selection, if any)",
            Action::ArrowTool => "Draw an arrow (drag)",
        }
    }

    /// Scalable actions take a [`Step`]: Shift makes them finer, Ctrl coarser.
    pub fn is_scalable(self) -> bool {
        use Action::*;
        matches!(
            self,
            PanLeft | PanDown | PanUp | PanRight | ZoomIn | ZoomOut
        )
    }
}

/// Groups of the space menu, in display order (separators go between them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MenuGroup {
    Add,
    Edit,
    Image,
    Text,
    View,
    File,
}

/// How strongly a scalable action applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Fine,
    Normal,
    Coarse,
}

impl Step {
    /// Keyboard pan distance as a fraction of the viewport.
    pub fn pan_fraction(self) -> f64 {
        match self {
            Step::Fine => 0.03,
            Step::Normal => 0.15,
            Step::Coarse => 0.5,
        }
    }

    /// Keyboard zoom factor is `zoom_speed.powf(zoom_exponent)`.
    pub fn zoom_exponent(self) -> f64 {
        match self {
            Step::Fine => 0.25,
            Step::Normal => 1.0,
            Step::Coarse => 4.0,
        }
    }
}

/// Default bindings. Several combos may map to the same action.
pub const DEFAULT_BINDINGS: &[(&str, Action)] = &[
    ("h", Action::PanLeft),
    ("j", Action::PanDown),
    ("k", Action::PanUp),
    ("l", Action::PanRight),
    ("i", Action::ZoomIn),
    ("o", Action::ZoomOut),
    ("plus", Action::ZoomIn),
    ("equal", Action::ZoomIn),
    ("KP_Add", Action::ZoomIn),
    ("minus", Action::ZoomOut),
    ("KP_Subtract", Action::ZoomOut),
    ("1", Action::ZoomReset),
    ("KP_1", Action::ZoomReset),
    ("v", Action::ViewAll),
    ("Home", Action::ViewAll),
    ("ctrl+v", Action::Paste),
    ("ctrl+c", Action::Copy),
    ("ctrl+d", Action::Duplicate),
    ("u", Action::Undo),
    ("ctrl+z", Action::Undo),
    ("shift+u", Action::Redo),
    ("ctrl+shift+z", Action::Redo),
    ("ctrl+y", Action::Redo),
    ("Delete", Action::DeleteSelection),
    ("BackSpace", Action::DeleteSelection),
    ("percent", Action::SelectAll),
    ("ctrl+a", Action::SelectAll),
    ("Escape", Action::ClearSelection),
    ("Page_Up", Action::BringToFront),
    ("Page_Down", Action::SendToBack),
    ("shift+v", Action::ViewSelection),
    ("ctrl+s", Action::SaveBoard),
    ("ctrl+shift+s", Action::SaveBoardAs),
    ("r", Action::RotateClockwise),
    ("shift+r", Action::RotateCounterClockwise),
    ("g", Action::ToggleGrayscale),
    ("c", Action::CropImage),
    ("shift+c", Action::ResetCrop),
    ("Return", Action::EditNote),
    ("KP_Enter", Action::EditNote),
    ("ctrl+b", Action::ToggleBold),
    ("ctrl+u", Action::ToggleUnderline),
    ("ctrl+shift+i", Action::ToggleItalic),
    ("question", Action::ShowHelp),
    ("F1", Action::ShowHelp),
    ("a", Action::ArrowTool),
];

/// Default space-menu bindings, in menu order. Written `space <key>` in `hotkeys.md`.
pub const DEFAULT_LEADER_BINDINGS: &[(&str, Action)] = &[
    // Listed by `MenuGroup` (the menu draws a separator between groups): add, edit, image,
    // view, then the file actions last.
    ("i", Action::ImportImages),
    ("p", Action::Paste),
    ("t", Action::AddNote),
    ("f", Action::AddFrame),
    ("c", Action::Copy),
    ("d", Action::DeleteSelection),
    ("a", Action::Arrange),
    ("h", Action::FlipHorizontal),
    ("v", Action::FlipVertical),
    ("g", Action::ToggleGrid),
    ("n", Action::NewBoard),
    ("o", Action::OpenBoard),
    ("shift+o", Action::OpenRecent),
    ("s", Action::SaveBoard),
    ("shift+s", Action::SaveBoardAs),
    ("e", Action::ExportPng),
];

#[derive(Debug, Clone)]
pub struct Keymap {
    bindings: HashMap<KeyCombo, Action>,
    /// Space-menu bindings, in display order.
    leader: Vec<(KeyCombo, Action)>,
}

impl Keymap {
    /// Bind `combo` to `action`, replacing any previous binding of that combo.
    pub fn bind(&mut self, combo: KeyCombo, action: Action) {
        self.bindings.insert(combo, action);
    }

    /// Bind a space-menu key, replacing an existing binding of that key in place.
    pub fn bind_leader(&mut self, combo: KeyCombo, action: Action) {
        match self.leader.iter_mut().find(|(c, _)| *c == combo) {
            Some(entry) => entry.1 = action,
            None => self.leader.push((combo, action)),
        }
    }

    pub fn resolve_leader(&self, combo: &KeyCombo) -> Option<Action> {
        self.leader
            .iter()
            .find(|(c, _)| c == combo)
            .map(|(_, a)| *a)
    }

    /// Space-menu entries in display order.
    pub fn leader_entries(&self) -> &[(KeyCombo, Action)] {
        &self.leader
    }

    /// Exact binding lookup, without the step-modifier rule.
    pub fn lookup(&self, combo: &KeyCombo) -> Option<Action> {
        self.bindings.get(combo).copied()
    }

    /// Resolve a pressed combo. An exact binding wins (at [`Step::Normal`]).
    /// Otherwise, if exactly one of Shift (fine) or Ctrl (coarse) is held, it is stripped
    /// and the remaining combo is looked up, which only matches scalable actions.
    pub fn resolve(&self, combo: &KeyCombo) -> Option<(Action, Step)> {
        if let Some(action) = self.lookup(combo) {
            return Some((action, Step::Normal));
        }
        let m = combo.mods;
        let (stripped, step) = match (m.shift, m.ctrl, m.alt, m.super_) {
            (true, false, false, false) => (Modifiers { shift: false, ..m }, Step::Fine),
            (false, true, false, false) => (Modifiers { ctrl: false, ..m }, Step::Coarse),
            _ => return None,
        };
        let base = KeyCombo {
            mods: stripped,
            key: combo.key.clone(),
        };
        self.lookup(&base)
            .filter(|a| a.is_scalable())
            .map(|a| (a, step))
    }
}

impl Default for Keymap {
    fn default() -> Self {
        let mut km = Keymap {
            bindings: HashMap::new(),
            leader: Vec::new(),
        };
        for (spec, action) in DEFAULT_BINDINGS {
            // Guarded by the `all_default_bindings_parse_and_are_unique` test.
            let combo = KeyCombo::parse(spec).expect("default binding parses");
            km.bind(combo, *action);
        }
        for (spec, action) in DEFAULT_LEADER_BINDINGS {
            let combo = KeyCombo::parse(spec).expect("default leader binding parses");
            km.bind_leader(combo, *action);
        }
        km
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..Default::default()
        }
    }

    #[test]
    fn parse_plain_key() {
        assert_eq!(
            KeyCombo::parse("h").unwrap(),
            KeyCombo::new(Modifiers::default(), "h")
        );
    }

    #[test]
    fn parse_with_modifiers_case_insensitive_and_trimmed() {
        let c = KeyCombo::parse(" Ctrl + SHIFT+Home ").unwrap();
        assert!(c.mods.ctrl && c.mods.shift && !c.mods.alt && !c.mods.super_);
        assert_eq!(c.key, "home");
    }

    #[test]
    fn parse_modifier_aliases() {
        let c = KeyCombo::parse("control+mod4+alt+k").unwrap();
        assert!(c.mods.ctrl && c.mods.super_ && c.mods.alt);
        let c = KeyCombo::parse("super+k").unwrap();
        assert!(c.mods.super_);
    }

    #[test]
    fn parse_errors() {
        assert_eq!(KeyCombo::parse(""), Err(KeymapError::Empty));
        assert_eq!(KeyCombo::parse("   "), Err(KeymapError::Empty));
        assert!(matches!(
            KeyCombo::parse("ctrl+"),
            Err(KeymapError::MissingKey(_))
        ));
        assert!(
            matches!(KeyCombo::parse("hyper+h"), Err(KeymapError::UnknownModifier(m)) if m == "hyper")
        );
        assert!(matches!(
            KeyCombo::parse("ctrl+control+h"),
            Err(KeymapError::DuplicateModifier(_))
        ));
    }

    #[test]
    fn plus_key_is_written_by_name() {
        // "+" is the separator, so the plus key is spelled "plus" like its keysym.
        assert_eq!(KeyCombo::parse("ctrl+plus").unwrap().key, "plus");
    }

    #[test]
    fn all_default_bindings_parse_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (spec, _) in DEFAULT_BINDINGS {
            let combo = KeyCombo::parse(spec).unwrap_or_else(|e| panic!("{spec}: {e}"));
            assert!(seen.insert(combo), "{spec} bound twice");
        }
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Default::default()
        }
    }

    fn resolve(spec: &str) -> Option<(Action, Step)> {
        Keymap::default().resolve(&KeyCombo::parse(spec).unwrap())
    }

    #[test]
    fn default_keymap_has_hjkl_and_io() {
        assert_eq!(resolve("h"), Some((Action::PanLeft, Step::Normal)));
        assert_eq!(resolve("j"), Some((Action::PanDown, Step::Normal)));
        assert_eq!(resolve("k"), Some((Action::PanUp, Step::Normal)));
        assert_eq!(resolve("l"), Some((Action::PanRight, Step::Normal)));
        assert_eq!(resolve("i"), Some((Action::ZoomIn, Step::Normal)));
        assert_eq!(resolve("o"), Some((Action::ZoomOut, Step::Normal)));
        assert_eq!(resolve("Home"), Some((Action::ViewAll, Step::Normal)));
    }

    #[test]
    fn shift_is_fine_ctrl_is_coarse_for_scalable_actions() {
        assert_eq!(resolve("shift+h"), Some((Action::PanLeft, Step::Fine)));
        assert_eq!(resolve("ctrl+h"), Some((Action::PanLeft, Step::Coarse)));
        assert_eq!(resolve("shift+i"), Some((Action::ZoomIn, Step::Fine)));
        assert_eq!(resolve("ctrl+i"), Some((Action::ZoomIn, Step::Coarse)));
        assert_eq!(resolve("ctrl+minus"), Some((Action::ZoomOut, Step::Coarse)));
    }

    #[test]
    fn step_modifiers_do_not_apply_to_non_scalable_actions() {
        assert_eq!(resolve("shift+Home"), None);
        assert_eq!(resolve("ctrl+1"), None);
    }

    #[test]
    fn other_modifier_mixes_do_not_resolve() {
        assert_eq!(resolve("ctrl+shift+h"), None);
        assert_eq!(resolve("alt+h"), None);
        assert_eq!(resolve("ctrl+alt+h"), None);
        assert_eq!(resolve("super+shift+h"), None);
    }

    #[test]
    fn exact_binding_beats_step_rule() {
        let mut km = Keymap::default();
        km.bind(KeyCombo::new(ctrl(), "h"), Action::ViewAll);
        assert_eq!(
            km.resolve(&KeyCombo::new(ctrl(), "h")),
            Some((Action::ViewAll, Step::Normal))
        );
        // Shift still uses the rule.
        assert_eq!(
            km.resolve(&KeyCombo::new(shift(), "h")),
            Some((Action::PanLeft, Step::Fine))
        );
    }

    #[test]
    fn default_bindings_do_not_shadow_step_variants() {
        // e.g. binding ctrl+o to something would break coarse zoom-out on `o`.
        let km = Keymap::default();
        for (spec, action) in DEFAULT_BINDINGS {
            let combo = KeyCombo::parse(spec).unwrap();
            if !action.is_scalable() || combo.mods != Modifiers::default() {
                continue;
            }
            for (mods, step) in [(shift(), Step::Fine), (ctrl(), Step::Coarse)] {
                let variant = KeyCombo {
                    mods,
                    key: combo.key.clone(),
                };
                assert_eq!(
                    km.resolve(&variant),
                    Some((*action, step)),
                    "{variant:?} is shadowed"
                );
            }
        }
    }

    #[test]
    fn ctrl_v_pastes() {
        assert_eq!(resolve("ctrl+v"), Some((Action::Paste, Step::Normal)));
    }

    #[test]
    fn scalable_actions() {
        use Action::*;
        for a in [PanLeft, PanDown, PanUp, PanRight, ZoomIn, ZoomOut] {
            assert!(a.is_scalable(), "{a:?}");
        }
        for a in [
            ZoomReset,
            ViewAll,
            Paste,
            ImportImages,
            Undo,
            Redo,
            DeleteSelection,
        ] {
            assert!(!a.is_scalable(), "{a:?}");
        }
    }

    #[test]
    fn steps_are_ordered_fine_to_coarse() {
        assert!(Step::Fine.pan_fraction() < Step::Normal.pan_fraction());
        assert!(Step::Normal.pan_fraction() < Step::Coarse.pan_fraction());
        assert!(Step::Fine.zoom_exponent() < Step::Normal.zoom_exponent());
        assert!(Step::Normal.zoom_exponent() < Step::Coarse.zoom_exponent());
        assert_eq!(
            Step::Normal.zoom_exponent(),
            1.0,
            "normal step = one wheel notch"
        );
        assert!(Step::Fine.zoom_exponent() > 0.0);
    }

    #[test]
    fn lookup_distinguishes_modifiers() {
        let km = Keymap::default();
        assert_eq!(km.lookup(&KeyCombo::new(ctrl(), "h")), None);
        assert_eq!(km.lookup(&KeyCombo::new(shift(), "h")), None);
    }

    #[test]
    fn bind_overrides_existing() {
        let mut km = Keymap::default();
        km.bind(KeyCombo::parse("h").unwrap(), Action::ViewAll);
        assert_eq!(
            km.lookup(&KeyCombo::parse("h").unwrap()),
            Some(Action::ViewAll)
        );
    }

    #[test]
    fn action_names_are_kebab_case() {
        let a: Action = serde_json::from_str("\"zoom-reset\"").unwrap();
        assert_eq!(a, Action::ZoomReset);
    }

    #[test]
    fn every_action_has_a_description_and_is_listed() {
        for a in Action::ALL {
            assert!(!a.description().is_empty(), "{a:?}");
        }
        // Guard against forgetting to add new variants to ALL.
        let names = [
            "pan-left",
            "pan-down",
            "pan-up",
            "pan-right",
            "zoom-in",
            "zoom-out",
            "zoom-reset",
            "view-all",
            "paste",
            "import-images",
            "undo",
            "redo",
            "delete-selection",
            "select-all",
            "clear-selection",
            "bring-to-front",
            "send-to-back",
            "view-selection",
            "new-board",
            "open-board",
            "open-recent",
            "save-board",
            "save-board-as",
            "rotate-clockwise",
            "rotate-counter-clockwise",
            "flip-horizontal",
            "flip-vertical",
            "toggle-grayscale",
            "crop-image",
            "reset-crop",
            "arrange",
            "export-png",
            "add-note",
            "edit-note",
            "toggle-bold",
            "toggle-underline",
            "show-help",
            "add-frame",
            "arrow-tool",
            "toggle-italic",
            "copy",
            "toggle-grid",
            "duplicate",
        ];
        for n in names {
            let a: Action = serde_json::from_str(&format!("\"{n}\"")).unwrap();
            assert!(Action::ALL.contains(&a), "{n} missing from ALL");
        }
        assert_eq!(Action::ALL.len(), names.len());
    }

    #[test]
    fn leader_defaults_resolve_in_order() {
        let km = Keymap::default();
        assert_eq!(
            km.resolve_leader(&KeyCombo::parse("i").unwrap()),
            Some(Action::ImportImages)
        );
        assert_eq!(km.resolve_leader(&KeyCombo::parse("z").unwrap()), None);
        let keys: Vec<String> = km
            .leader_entries()
            .iter()
            .map(|(c, _)| c.to_string())
            .collect();
        assert_eq!(
            keys,
            vec![
                "i", "p", "t", "f", "c", "d", "a", "h", "v", "g", "n", "o", "shift+o", "s",
                "shift+s", "e",
            ]
        );
    }

    #[test]
    fn file_bindings() {
        let km = Keymap::default();
        let leader = |k: &str| km.resolve_leader(&KeyCombo::parse(k).unwrap());
        assert_eq!(leader("n"), Some(Action::NewBoard));
        assert_eq!(leader("o"), Some(Action::OpenBoard));
        assert_eq!(leader("shift+o"), Some(Action::OpenRecent));
        assert_eq!(leader("s"), Some(Action::SaveBoard));
        assert_eq!(leader("shift+s"), Some(Action::SaveBoardAs));
        assert_eq!(resolve("ctrl+s"), Some((Action::SaveBoard, Step::Normal)));
        assert_eq!(
            resolve("ctrl+shift+s"),
            Some((Action::SaveBoardAs, Step::Normal))
        );
        // Ctrl+O stays coarse zoom-out (guarded generally by default_bindings_do_not_shadow_step_variants).
        assert_eq!(resolve("ctrl+o"), Some((Action::ZoomOut, Step::Coarse)));
    }

    #[test]
    fn note_and_help_bindings() {
        let km = Keymap::default();
        let leader = |k: &str| km.resolve_leader(&KeyCombo::parse(k).unwrap());
        assert_eq!(leader("t"), Some(Action::AddNote));
        assert_eq!(leader("m"), None);
        assert_eq!(resolve("Return"), Some((Action::EditNote, Step::Normal)));
        assert_eq!(resolve("ctrl+b"), Some((Action::ToggleBold, Step::Normal)));
        assert_eq!(
            resolve("ctrl+u"),
            Some((Action::ToggleUnderline, Step::Normal))
        );
        assert_eq!(resolve("question"), Some((Action::ShowHelp, Step::Normal)));
        assert_eq!(resolve("F1"), Some((Action::ShowHelp, Step::Normal)));
    }

    #[test]
    fn italic_binding_does_not_shadow_coarse_zoom() {
        assert_eq!(
            resolve("ctrl+shift+i"),
            Some((Action::ToggleItalic, Step::Normal))
        );
        assert_eq!(resolve("ctrl+i"), Some((Action::ZoomIn, Step::Coarse)));
    }

    #[test]
    fn space_menu_entries_are_ordered_by_group() {
        let km = Keymap::default();
        let groups: Vec<MenuGroup> = km
            .leader_entries()
            .iter()
            .map(|(_, a)| a.menu_group())
            .collect();
        assert!(groups.windows(2).all(|w| w[0] <= w[1]), "{groups:?}");
        assert_eq!(groups.first(), Some(&MenuGroup::Add));
        assert_eq!(groups.last(), Some(&MenuGroup::File));
    }

    #[test]
    fn ctrl_d_duplicates() {
        let km = Keymap::default();
        let combo = KeyCombo::parse("ctrl+d").unwrap();
        assert_eq!(km.resolve(&combo), Some((Action::Duplicate, Step::Normal)));
    }

    #[test]
    fn file_actions_are_listed_last_in_the_space_menu() {
        use Action::*;
        let km = Keymap::default();
        let flags: Vec<bool> = km
            .leader_entries()
            .iter()
            .map(|(_, a)| a.is_file_action())
            .collect();
        let first_file = flags
            .iter()
            .position(|&f| f)
            .expect("there are file actions");
        assert!(
            flags[first_file..].iter().all(|&f| f),
            "file actions form one group at the end"
        );
        for a in [
            NewBoard,
            OpenBoard,
            OpenRecent,
            SaveBoard,
            SaveBoardAs,
            ExportPng,
        ] {
            assert!(a.is_file_action(), "{a:?}");
        }
        for a in [ImportImages, Paste, Copy, Arrange, ToggleGrid] {
            assert!(!a.is_file_action(), "{a:?}");
        }
    }

    #[test]
    fn frame_and_arrow_bindings() {
        let km = Keymap::default();
        assert_eq!(
            km.resolve_leader(&KeyCombo::parse("f").unwrap()),
            Some(Action::AddFrame)
        );
        assert_eq!(resolve("b"), None);
        assert_eq!(resolve("v"), Some((Action::ViewAll, Step::Normal)));
        assert_eq!(
            resolve("shift+v"),
            Some((Action::ViewSelection, Step::Normal))
        );
        assert_eq!(resolve("f"), None, "f no longer means view all");
        assert_eq!(resolve("a"), Some((Action::ArrowTool, Step::Normal)));
        assert_eq!(Action::AddFrame.category(), "Frames & arrows");
        assert_eq!(Action::ArrowTool.category(), "Frames & arrows");
    }

    #[test]
    fn every_action_has_a_category() {
        for a in Action::ALL {
            assert!(Action::CATEGORIES.contains(&a.category()), "{a:?}");
        }
    }

    #[test]
    fn m7_bindings() {
        let km = Keymap::default();
        let leader = |k: &str| km.resolve_leader(&KeyCombo::parse(k).unwrap());
        assert_eq!(resolve("r"), Some((Action::RotateClockwise, Step::Normal)));
        assert_eq!(
            resolve("shift+r"),
            Some((Action::RotateCounterClockwise, Step::Normal))
        );
        assert_eq!(resolve("g"), Some((Action::ToggleGrayscale, Step::Normal)));
        assert_eq!(resolve("c"), Some((Action::CropImage, Step::Normal)));
        assert_eq!(resolve("shift+c"), Some((Action::ResetCrop, Step::Normal)));
        assert_eq!(leader("h"), Some(Action::FlipHorizontal));
        assert_eq!(leader("v"), Some(Action::FlipVertical));
        assert_eq!(leader("a"), Some(Action::Arrange));
        assert_eq!(leader("i"), Some(Action::ImportImages));
        assert_eq!(leader("c"), Some(Action::Copy));
        assert_eq!(leader("y"), None);
        assert_eq!(leader("g"), Some(Action::ToggleGrid));
        assert_eq!(leader("x"), None);
        assert_eq!(leader("l"), None);
        assert_eq!(resolve("ctrl+c"), Some((Action::Copy, Step::Normal)));
        assert_eq!(leader("e"), Some(Action::ExportPng));
    }

    #[test]
    fn delete_is_leader_d_and_z_order_uses_page_keys() {
        let km = Keymap::default();
        assert_eq!(
            km.resolve_leader(&KeyCombo::parse("d").unwrap()),
            Some(Action::DeleteSelection)
        );
        assert_eq!(resolve("d"), None, "plain d no longer deletes");
        assert_eq!(
            resolve("Delete"),
            Some((Action::DeleteSelection, Step::Normal))
        );
        assert_eq!(
            resolve("Page_Up"),
            Some((Action::BringToFront, Step::Normal))
        );
        assert_eq!(
            resolve("Page_Down"),
            Some((Action::SendToBack, Step::Normal))
        );
        assert_eq!(resolve("bracketright"), None);
    }

    #[test]
    fn leader_bindings_are_exact_no_step_rule() {
        let km = Keymap::default();
        assert_eq!(
            km.resolve_leader(&KeyCombo::parse("shift+a").unwrap()),
            None
        );
    }

    #[test]
    fn bind_leader_replaces_in_place() {
        let mut km = Keymap::default();
        km.bind_leader(KeyCombo::parse("p").unwrap(), Action::ZoomReset);
        assert_eq!(
            km.resolve_leader(&KeyCombo::parse("p").unwrap()),
            Some(Action::ZoomReset)
        );
        let keys: Vec<String> = km
            .leader_entries()
            .iter()
            .map(|(c, _)| c.to_string())
            .collect();
        assert_eq!(
            keys,
            vec![
                "i", "p", "t", "f", "c", "d", "a", "h", "v", "g", "n", "o", "shift+o", "s",
                "shift+s", "e",
            ]
        );
        km.bind_leader(KeyCombo::parse("z").unwrap(), Action::ZoomReset);
        assert_eq!(km.leader_entries().len(), 17);
    }

    #[test]
    fn key_combo_display_roundtrips() {
        for spec in ["a", "shift+h", "ctrl+alt+super+shift+home"] {
            let c = KeyCombo::parse(spec).unwrap();
            assert_eq!(KeyCombo::parse(&c.to_string()).unwrap(), c, "{spec}");
        }
        assert_eq!(
            KeyCombo::parse("Ctrl+Shift+H").unwrap().to_string(),
            "ctrl+shift+h"
        );
    }

    #[test]
    fn hotkeys_md_documents_every_leader_binding() {
        let doc = include_str!("../../../hotkeys.md");
        for (spec, _) in DEFAULT_LEADER_BINDINGS {
            assert!(
                doc.contains(&format!("`space {spec}`")),
                "hotkeys.md is missing `space {spec}`"
            );
        }
    }

    #[test]
    fn hotkeys_md_documents_every_default_binding() {
        let doc = include_str!("../../../hotkeys.md");
        for (spec, _) in DEFAULT_BINDINGS {
            assert!(
                doc.contains(&format!("`{spec}`")),
                "hotkeys.md is missing `{spec}`"
            );
        }
    }
}
