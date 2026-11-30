//! Undo/redo on top of [`Board::apply`]'s inverse commands.

use crate::board::{Board, BoardError, Command};

#[derive(Debug, Clone)]
pub struct History {
    /// Inverses of applied commands, newest last.
    undo: Vec<Command>,
    /// Inverses of undone commands, newest last.
    redo: Vec<Command>,
    limit: usize,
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
        }
    }

    /// Apply a command as a new undo step. Clears the redo stack.
    pub fn apply(&mut self, board: &mut Board, cmd: Command) -> Result<(), BoardError> {
        let inverse = board.apply(cmd)?;
        self.undo.push(inverse);
        if self.undo.len() > self.limit {
            self.undo.remove(0);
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

    /// Pop a command from `from`, apply it, push its inverse onto `to`.
    /// On failure the command is put back so the stacks stay consistent.
    fn step(
        board: &mut Board,
        from: &mut Vec<Command>,
        to: &mut Vec<Command>,
    ) -> Result<bool, BoardError> {
        let Some(cmd) = from.pop() else {
            return Ok(false);
        };
        match board.apply(cmd.clone()) {
            Ok(inverse) => {
                to.push(inverse);
                Ok(true)
            }
            Err(e) => {
                from.push(cmd);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{AssetId, ImageItem, ItemId};
    use crate::geometry::Vec2;

    fn add(board: &mut Board, x: f64) -> Command {
        Command::AddImage(ImageItem {
            id: board.alloc_id(),
            asset: AssetId::from_bytes(b"a"),
            position: Vec2::new(x, 0.0),
            size: Vec2::new(10.0, 10.0),
            scale: 1.0,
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
}
