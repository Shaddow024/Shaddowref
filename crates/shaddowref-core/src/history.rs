//! Undo/redo on top of [`Board::apply`]'s inverse commands.

use crate::board::{Board, BoardError, Command};

/// Opaque token identifying a board state reachable through history.
///
/// Each applied command gets a unique sequence number; a state is identified by the
/// number of the newest command on the undo stack (or of the last trimmed one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revision(u64);

/// An inverse command plus the sequence number of the command it belongs to.
/// The number travels with the entry between the undo and redo stacks.
#[derive(Debug, Clone)]
struct Entry {
    cmd: Command,
    seq: u64,
}

#[derive(Debug, Clone)]
pub struct History {
    /// Inverses of applied commands, newest last.
    undo: Vec<Entry>,
    /// Inverses of undone commands, newest last.
    redo: Vec<Entry>,
    limit: usize,
    /// Sequence number for the next applied command (0 is the initial state).
    next_seq: u64,
    /// Revision of the state with an empty undo stack: the initial state, or the
    /// state right after the most recently trimmed step.
    base: u64,
    saved: Revision,
}

impl Default for History {
    fn default() -> Self {
        Self::new(500)
    }
}

impl History {
    /// Keep at most `limit` undo steps.
    pub fn new(limit: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            next_seq: 1,
            base: 0,
            saved: Revision(0),
        }
    }

    /// Apply a command as a new undo step. Clears the redo stack.
    pub fn apply(&mut self, board: &mut Board, cmd: Command) -> Result<(), BoardError> {
        let inverse = board.apply(cmd)?;
        let seq = self.next_seq;
        self.next_seq += 1;
        self.undo.push(Entry { cmd: inverse, seq });
        if self.undo.len() > self.limit {
            self.base = self.undo.remove(0).seq;
        }
        self.redo.clear();
        Ok(())
    }

    /// Undo one step. `Ok(false)` if there was nothing to undo.
    pub fn undo(&mut self, board: &mut Board) -> Result<bool, BoardError> {
        Self::step(board, &mut self.undo, &mut self.redo)
    }

    /// Redo one step. `Ok(false)` if there was nothing to redo.
    pub fn redo(&mut self, board: &mut Board) -> Result<bool, BoardError> {
        Self::step(board, &mut self.redo, &mut self.undo)
    }

    /// Pop an entry from `from`, apply it, push its inverse (same sequence number) onto `to`.
    /// On failure the entry is put back so the stacks stay consistent.
    fn step(
        board: &mut Board,
        from: &mut Vec<Entry>,
        to: &mut Vec<Entry>,
    ) -> Result<bool, BoardError> {
        let Some(entry) = from.pop() else {
            return Ok(false);
        };
        match board.apply(entry.cmd.clone()) {
            Ok(inverse) => {
                to.push(Entry {
                    cmd: inverse,
                    seq: entry.seq,
                });
                Ok(true)
            }
            Err(e) => {
                from.push(entry);
                Err(e)
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Token for the current state.
    pub fn revision(&self) -> Revision {
        Revision(self.undo.last().map_or(self.base, |e| e.seq))
    }

    /// Record `rev` as the saved state (used after an async save that started at `rev`).
    pub fn mark_saved_at(&mut self, rev: Revision) {
        self.saved = rev;
    }

    /// Shorthand for `mark_saved_at(self.revision())`.
    pub fn mark_saved(&mut self) {
        self.mark_saved_at(self.revision());
    }

    /// True if the current state differs from the saved one.
    pub fn is_dirty(&self) -> bool {
        self.revision() != self.saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{AssetId, Item, ItemId};
    #[allow(unused_imports)]
    use crate::board::{ImageData, ItemKind, TestImage};
    use crate::geometry::Vec2;

    fn add(board: &mut Board, x: f64) -> Command {
        Command::AddItem(Item {
            id: board.alloc_id(),
            position: Vec2::new(x, 0.0),
            frame: None,
            kind: ItemKind::Image(ImageData {
                asset: AssetId::from_bytes(b"a"),
                size: Vec2::new(10.0, 10.0),
                scale: 1.0,
                look: Default::default(),
                name: None,
                added: None,
            }),
        })
    }

    fn mv(id: u64, dx: f64) -> Command {
        Command::Move {
            ids: vec![ItemId(id)],
            delta: Vec2::new(dx, 0.0),
        }
    }

    fn xs(b: &Board) -> Vec<f64> {
        b.items().iter().map(|i| i.position.x).collect()
    }

    #[test]
    fn undo_redo_roundtrip() {
        let mut b = Board::new();
        let mut h = History::default();
        let c = add(&mut b, 0.0);
        h.apply(&mut b, c).unwrap();
        h.apply(&mut b, mv(0, 5.0)).unwrap();
        assert_eq!(xs(&b), vec![5.0]);
        assert!(h.undo(&mut b).unwrap());
        assert_eq!(xs(&b), vec![0.0]);
        assert!(h.undo(&mut b).unwrap());
        assert!(b.items().is_empty());
        assert!(!h.undo(&mut b).unwrap(), "nothing left to undo");
        assert!(h.redo(&mut b).unwrap());
        assert!(h.redo(&mut b).unwrap());
        assert_eq!(xs(&b), vec![5.0]);
        assert!(!h.redo(&mut b).unwrap());
    }

    #[test]
    fn new_command_clears_redo() {
        let mut b = Board::new();
        let mut h = History::default();
        let c = add(&mut b, 0.0);
        h.apply(&mut b, c).unwrap();
        h.apply(&mut b, mv(0, 5.0)).unwrap();
        h.undo(&mut b).unwrap();
        assert!(h.can_redo());
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        assert!(!h.can_redo());
        assert_eq!(xs(&b), vec![1.0]);
    }

    #[test]
    fn failed_command_is_not_recorded() {
        let mut b = Board::new();
        let mut h = History::default();
        assert!(h.apply(&mut b, mv(99, 1.0)).is_err());
        assert!(!h.can_undo());
    }

    #[test]
    fn limit_drops_oldest_steps() {
        let mut b = Board::new();
        let mut h = History::new(2);
        let c = add(&mut b, 0.0);
        h.apply(&mut b, c).unwrap();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        assert!(h.undo(&mut b).unwrap());
        assert!(h.undo(&mut b).unwrap());
        assert!(!h.undo(&mut b).unwrap(), "only 2 steps kept");
        assert_eq!(xs(&b), vec![0.0], "the add itself is no longer undoable");
    }

    // ---- revisions / dirty tracking ----

    /// Board with one item (id 0) and a history that has no steps.
    fn setup() -> (Board, History) {
        let mut b = Board::new();
        let c = add(&mut b, 0.0);
        b.apply(c).unwrap();
        (b, History::default())
    }

    #[test]
    fn fresh_history_is_clean() {
        let h = History::default();
        assert!(!h.is_dirty());
    }

    #[test]
    fn apply_makes_dirty_and_save_cleans() {
        let (mut b, mut h) = setup();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        assert!(h.is_dirty());
        h.mark_saved();
        assert!(!h.is_dirty());
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        assert!(h.is_dirty());
    }

    #[test]
    fn undo_back_to_saved_is_clean_and_redo_is_dirty() {
        let (mut b, mut h) = setup();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        h.mark_saved();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        h.undo(&mut b).unwrap();
        assert!(!h.is_dirty(), "back at the saved state");
        h.undo(&mut b).unwrap();
        assert!(h.is_dirty(), "before the saved state");
        h.redo(&mut b).unwrap();
        assert!(!h.is_dirty());
        h.redo(&mut b).unwrap();
        assert!(h.is_dirty());
    }

    #[test]
    fn undo_to_initial_state_is_clean() {
        let (mut b, mut h) = setup();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        h.undo(&mut b).unwrap();
        assert!(!h.is_dirty());
        h.redo(&mut b).unwrap();
        assert!(h.is_dirty());
    }

    #[test]
    fn new_branch_at_same_depth_is_dirty() {
        let (mut b, mut h) = setup();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        h.mark_saved();
        h.undo(&mut b).unwrap();
        h.apply(&mut b, mv(0, 2.0)).unwrap();
        assert!(h.is_dirty(), "same depth, different state");
    }

    #[test]
    fn revisions_are_distinct_per_state() {
        let (mut b, mut h) = setup();
        let r0 = h.revision();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        let r1 = h.revision();
        assert_ne!(r0, r1);
        h.undo(&mut b).unwrap();
        assert_eq!(h.revision(), r0);
        h.redo(&mut b).unwrap();
        assert_eq!(h.revision(), r1);
        h.undo(&mut b).unwrap();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        assert_ne!(h.revision(), r1);
        assert_ne!(h.revision(), r0);
    }

    #[test]
    fn failed_apply_does_not_change_dirtiness() {
        let (mut b, mut h) = setup();
        let r = h.revision();
        assert!(h.apply(&mut b, mv(99, 1.0)).is_err());
        assert!(!h.is_dirty());
        assert_eq!(h.revision(), r);
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        assert!(h.apply(&mut b, mv(99, 1.0)).is_err());
        assert!(h.is_dirty());
    }

    #[test]
    fn trimming_keeps_clean_state_clean() {
        let (mut b, mut h) = (setup().0, History::new(2));
        for _ in 0..5 {
            h.apply(&mut b, mv(0, 1.0)).unwrap();
            h.mark_saved();
            assert!(!h.is_dirty());
        }
        // Undo everything that is left: the oldest reachable state is not the saved one.
        h.undo(&mut b).unwrap();
        h.undo(&mut b).unwrap();
        assert!(h.is_dirty());
        h.redo(&mut b).unwrap();
        h.redo(&mut b).unwrap();
        assert!(!h.is_dirty());
    }

    #[test]
    fn trimmed_base_state_stays_identifiable() {
        let (mut b, mut h) = (setup().0, History::new(1));
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        h.mark_saved();
        h.apply(&mut b, mv(0, 1.0)).unwrap(); // trims the saved step off the stack
        assert!(h.is_dirty());
        h.undo(&mut b).unwrap();
        assert!(
            !h.is_dirty(),
            "back at the saved state via the trimmed base"
        );
    }

    #[test]
    fn save_at_older_revision_stays_dirty() {
        let (mut b, mut h) = setup();
        h.apply(&mut b, mv(0, 1.0)).unwrap();
        let started = h.revision();
        h.apply(&mut b, mv(0, 1.0)).unwrap(); // edit during the async save
        h.mark_saved_at(started);
        assert!(h.is_dirty());
        h.undo(&mut b).unwrap();
        assert!(!h.is_dirty());
    }
}
