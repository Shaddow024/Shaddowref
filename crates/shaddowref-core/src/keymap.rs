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
    FrameAll,
    Paste,
    ImportImages,
}

impl Action {
    /// Scalable actions take a [`Step`]: Shift makes them finer, Ctrl coarser.
    pub fn is_scalable(self) -> bool {
        use Action::*;
        matches!(
            self,
            PanLeft | PanDown | PanUp | PanRight | ZoomIn | ZoomOut
        )
    }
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
    ("f", Action::FrameAll),
    ("Home", Action::FrameAll),
    ("ctrl+v", Action::Paste),
    ("ctrl+shift+i", Action::ImportImages),
];

#[derive(Debug, Clone)]
pub struct Keymap {
    bindings: HashMap<KeyCombo, Action>,
}

impl Keymap {
    /// Bind `combo` to `action`, replacing any previous binding of that combo.
    pub fn bind(&mut self, combo: KeyCombo, action: Action) {
        self.bindings.insert(combo, action);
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
        };
        for (spec, action) in DEFAULT_BINDINGS {
            // Guarded by the `all_default_bindings_parse_and_are_unique` test.
            let combo = KeyCombo::parse(spec).expect("default binding parses");
            km.bind(combo, *action);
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
        assert_eq!(resolve("Home"), Some((Action::FrameAll, Step::Normal)));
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
        assert_eq!(resolve("shift+f"), None);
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
        km.bind(KeyCombo::new(ctrl(), "h"), Action::FrameAll);
        assert_eq!(
            km.resolve(&KeyCombo::new(ctrl(), "h")),
            Some((Action::FrameAll, Step::Normal))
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
        for a in [ZoomReset, FrameAll, Paste, ImportImages] {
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
        km.bind(KeyCombo::parse("h").unwrap(), Action::FrameAll);
        assert_eq!(
            km.lookup(&KeyCombo::parse("h").unwrap()),
            Some(Action::FrameAll)
        );
    }

    #[test]
    fn action_names_are_kebab_case() {
        let a: Action = serde_json::from_str("\"zoom-reset\"").unwrap();
        assert_eq!(a, Action::ZoomReset);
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
