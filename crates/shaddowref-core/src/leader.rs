//! Helix-style space menu ("leader") state machine.
//!
//! - Tap Space → menu opens; the next key runs its leader binding and closes it.
//!   Escape or an unknown key closes it; pressing Space again toggles it closed.
//! - Hold Space + key → runs the leader binding directly, no menu.
//! - Hold Space + drag (pointer use) → pan; releasing Space then does not open the menu.

use crate::keymap::{Action, KeyCombo, Keymap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Leader {
    #[default]
    Idle,
    /// Space is held. `used` = a chord key or pointer drag happened since it went down.
    Held { used: bool },
    /// The menu is showing and waiting for a key.
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Not a leader event; handle it normally.
    Ignored,
    /// Swallowed by the leader machinery.
    Consumed,
    /// Run this action.
    Run(Action),
}

/// Modifier keysyms (lowercase) that should not close an open menu on their own.
fn is_modifier_key(key: &str) -> bool {
    matches!(
        key,
        "shift_l"
            | "shift_r"
            | "control_l"
            | "control_r"
            | "alt_l"
            | "alt_r"
            | "super_l"
            | "super_r"
            | "meta_l"
            | "meta_r"
            | "hyper_l"
            | "hyper_r"
            | "caps_lock"
            | "iso_level3_shift"
            | "iso_level5_shift"
    )
}

impl Leader {
    pub fn is_open(self) -> bool {
        self == Leader::Open
    }

    pub fn is_held(self) -> bool {
        matches!(self, Leader::Held { .. })
    }

    pub fn space_pressed(&mut self) -> Outcome {
        match *self {
            Leader::Idle => *self = Leader::Held { used: false },
            Leader::Held { .. } => {} // key repeat
            Leader::Open => *self = Leader::Idle,
        }
        Outcome::Consumed
    }

    pub fn space_released(&mut self) -> Outcome {
        match *self {
            Leader::Held { used: false } => *self = Leader::Open,
            Leader::Held { used: true } => *self = Leader::Idle,
            Leader::Idle | Leader::Open => return Outcome::Ignored,
        }
        Outcome::Consumed
    }

    pub fn key_pressed(&mut self, combo: &KeyCombo, keymap: &Keymap) -> Outcome {
        match *self {
            Leader::Idle => Outcome::Ignored,
            _ if is_modifier_key(&combo.key) => Outcome::Consumed,
            Leader::Held { .. } => {
                *self = Leader::Held { used: true };
                keymap
                    .resolve_leader(combo)
                    .map_or(Outcome::Consumed, Outcome::Run)
            }
            Leader::Open => {
                *self = Leader::Idle;
                keymap
                    .resolve_leader(combo)
                    .map_or(Outcome::Consumed, Outcome::Run)
            }
        }
    }

    /// A pointer drag or click happened.
    pub fn pointer_used(&mut self) {
        match *self {
            Leader::Held { .. } => *self = Leader::Held { used: true },
            Leader::Open => *self = Leader::Idle,
            Leader::Idle => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Modifiers;

    fn key(name: &str) -> KeyCombo {
        KeyCombo::new(Modifiers::default(), name)
    }

    fn press(l: &mut Leader, name: &str) -> Outcome {
        l.key_pressed(&key(name), &Keymap::default())
    }

    #[test]
    fn tap_space_opens_menu() {
        let mut l = Leader::default();
        assert_eq!(l.space_pressed(), Outcome::Consumed);
        assert!(l.is_held());
        assert_eq!(l.space_released(), Outcome::Consumed);
        assert!(l.is_open());
    }

    #[test]
    fn open_menu_runs_bound_key_and_closes() {
        let mut l = Leader::Open;
        assert_eq!(press(&mut l, "i"), Outcome::Run(Action::ImportImages));
        assert_eq!(l, Leader::Idle);
    }

    #[test]
    fn open_menu_closes_on_unknown_key_and_escape() {
        let mut l = Leader::Open;
        assert_eq!(press(&mut l, "z"), Outcome::Consumed);
        assert_eq!(l, Leader::Idle);
        let mut l = Leader::Open;
        assert_eq!(press(&mut l, "Escape"), Outcome::Consumed);
        assert_eq!(l, Leader::Idle);
    }

    #[test]
    fn open_menu_ignores_lone_modifier_keys() {
        let mut l = Leader::Open;
        for m in [
            "Shift_L",
            "Control_R",
            "Alt_L",
            "Super_L",
            "ISO_Level3_Shift",
        ] {
            assert_eq!(press(&mut l, m), Outcome::Consumed, "{m}");
            assert!(l.is_open(), "{m} closed the menu");
        }
    }

    #[test]
    fn space_toggles_open_menu_closed() {
        let mut l = Leader::Open;
        assert_eq!(l.space_pressed(), Outcome::Consumed);
        assert_eq!(l, Leader::Idle);
        // The release belonging to that press must not reopen it.
        assert_eq!(l.space_released(), Outcome::Ignored);
        assert_eq!(l, Leader::Idle);
    }

    #[test]
    fn hold_chord_runs_without_menu() {
        let mut l = Leader::default();
        l.space_pressed();
        assert_eq!(press(&mut l, "i"), Outcome::Run(Action::ImportImages));
        assert!(l.is_held(), "still held after chord");
        // Repeating the chord while held works too.
        assert_eq!(press(&mut l, "f"), Outcome::Run(Action::AddFrame));
        l.space_released();
        assert_eq!(l, Leader::Idle);
    }

    #[test]
    fn hold_with_unknown_key_swallows_and_does_not_open_menu() {
        let mut l = Leader::default();
        l.space_pressed();
        assert_eq!(press(&mut l, "z"), Outcome::Consumed);
        l.space_released();
        assert_eq!(l, Leader::Idle);
    }

    #[test]
    fn hold_and_drag_does_not_open_menu() {
        let mut l = Leader::default();
        l.space_pressed();
        l.pointer_used();
        l.space_released();
        assert_eq!(l, Leader::Idle);
    }

    #[test]
    fn key_repeat_of_space_does_not_reset_used() {
        let mut l = Leader::default();
        l.space_pressed();
        l.pointer_used();
        assert_eq!(l.space_pressed(), Outcome::Consumed);
        l.space_released();
        assert_eq!(l, Leader::Idle);
    }

    #[test]
    fn click_closes_open_menu() {
        let mut l = Leader::Open;
        l.pointer_used();
        assert_eq!(l, Leader::Idle);
    }

    #[test]
    fn idle_keys_pass_through() {
        let mut l = Leader::default();
        assert_eq!(press(&mut l, "h"), Outcome::Ignored);
        assert_eq!(l.space_released(), Outcome::Ignored);
        assert_eq!(l, Leader::Idle);
    }
}
