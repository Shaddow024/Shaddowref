//! The board model: images placed in world space, plus the `Command`s that change it.
//!
//! Invariant: all mutation goes through [`Board::apply`].

use crate::geometry::{Rect, Vec2};
use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemId(pub u64);

/// Content hash (BLAKE3, hex) of an image's original bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AssetId(String);

impl AssetId {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(blake3::hash(bytes).to_hex().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageItem {
    pub id: ItemId,
    pub asset: AssetId,
    /// Top-left corner in world coordinates.
    pub position: Vec2,
    /// Native pixel size of the image.
    pub size: Vec2,
    pub scale: f64,
}

impl ImageItem {
    /// World-space bounding box.
    pub fn bounds(&self) -> Rect {
        Rect::from_origin_size(self.position, self.size * self.scale)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    AddImage(ImageItem),
}

#[derive(Debug, Error, PartialEq)]
pub enum BoardError {
    #[error("item {0:?} already exists")]
    DuplicateId(ItemId),
}

/// Items in z-order: later items are drawn on top.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Board {
    items: Vec<ImageItem>,
    next_id: u64,
}

impl Board {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[ImageItem] {
        &self.items
    }

    /// Reserve a fresh, never-before-used item id.
    pub fn alloc_id(&mut self) -> ItemId {
        let id = ItemId(self.next_id);
        self.next_id += 1;
        id
    }

    pub fn item(&self, id: ItemId) -> Option<&ImageItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn apply(&mut self, cmd: Command) -> Result<(), BoardError> {
        match cmd {
            Command::AddImage(item) => {
                if self.item(item.id).is_some() {
                    return Err(BoardError::DuplicateId(item.id));
                }
                self.next_id = self.next_id.max(item.id.0 + 1);
                self.items.push(item);
            }
        }
        Ok(())
    }

    /// Union of all item bounds, or `None` for an empty board.
    pub fn bounds(&self) -> Option<Rect> {
        self.items
            .iter()
            .map(ImageItem::bounds)
            .reduce(|a, b| a.union(&b))
    }

    /// Where to put a new image so it lands to the right of everything, top-aligned.
    pub fn next_placement(&self, gap: f64) -> Vec2 {
        match self.bounds() {
            Some(r) => Vec2::new(r.max.x + gap, r.min.y),
            None => Vec2::ZERO,
        }
    }
}

/// Top-left positions for laying `sizes` out in a top-aligned row, `gap` apart,
/// with the row's bounding box centered on `center`.
pub fn row_layout(sizes: &[Vec2], center: Vec2, gap: f64) -> Vec<Vec2> {
    if sizes.is_empty() {
        return Vec::new();
    }
    let total_w = sizes.iter().map(|s| s.x).sum::<f64>() + gap * (sizes.len() - 1) as f64;
    let max_h = sizes.iter().map(|s| s.y).fold(0.0, f64::max);
    let top = center.y - max_h / 2.0;
    let mut x = center.x - total_w / 2.0;
    sizes
        .iter()
        .map(|s| {
            let p = Vec2::new(x, top);
            x += s.x + gap;
            p
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_layout_empty() {
        assert!(row_layout(&[], Vec2::ZERO, 10.0).is_empty());
    }

    #[test]
    fn row_layout_single_is_centered() {
        let p = row_layout(&[Vec2::new(100.0, 50.0)], Vec2::new(500.0, 500.0), 10.0);
        assert_eq!(p, vec![Vec2::new(450.0, 475.0)]);
    }

    #[test]
    fn row_layout_multiple_top_aligned_with_gap() {
        let sizes = [Vec2::new(100.0, 50.0), Vec2::new(40.0, 100.0)];
        // total width 100 + 10 + 40 = 150, height 100
        let p = row_layout(&sizes, Vec2::new(0.0, 0.0), 10.0);
        assert_eq!(p, vec![Vec2::new(-75.0, -50.0), Vec2::new(35.0, -50.0)]);
    }

    fn item(board: &mut Board, pos: (f64, f64), size: (f64, f64)) -> ImageItem {
        ImageItem {
            id: board.alloc_id(),
            asset: AssetId::from_bytes(b"x"),
            position: Vec2::new(pos.0, pos.1),
            size: Vec2::new(size.0, size.1),
            scale: 1.0,
        }
    }

    #[test]
    fn asset_id_is_deterministic_content_hash() {
        let a = AssetId::from_bytes(b"hello");
        assert_eq!(a, AssetId::from_bytes(b"hello"));
        assert_ne!(a, AssetId::from_bytes(b"hello!"));
        assert_eq!(a.as_str().len(), 64);
        assert!(a.as_str().chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn item_bounds_include_scale() {
        let mut b = Board::new();
        let mut it = item(&mut b, (10.0, 20.0), (100.0, 50.0));
        it.scale = 0.5;
        let r = it.bounds();
        assert_eq!(r.min, Vec2::new(10.0, 20.0));
        assert_eq!(r.max, Vec2::new(60.0, 45.0));
    }

    #[test]
    fn alloc_id_is_unique() {
        let mut b = Board::new();
        let a = b.alloc_id();
        let c = b.alloc_id();
        assert_ne!(a, c);
    }

    #[test]
    fn add_image_appends_on_top() {
        let mut b = Board::new();
        let first = item(&mut b, (0.0, 0.0), (10.0, 10.0));
        let second = item(&mut b, (5.0, 5.0), (10.0, 10.0));
        b.apply(Command::AddImage(first.clone())).unwrap();
        b.apply(Command::AddImage(second.clone())).unwrap();
        assert_eq!(b.items(), &[first, second]);
    }

    #[test]
    fn add_image_rejects_duplicate_id() {
        let mut b = Board::new();
        let it = item(&mut b, (0.0, 0.0), (10.0, 10.0));
        b.apply(Command::AddImage(it.clone())).unwrap();
        assert_eq!(
            b.apply(Command::AddImage(it.clone())),
            Err(BoardError::DuplicateId(it.id))
        );
        assert_eq!(b.items().len(), 1);
    }

    #[test]
    fn added_item_with_external_id_does_not_collide_with_alloc() {
        // Commands may come from IPC or files with ids the board did not allocate.
        let mut b = Board::new();
        let mut it = item(&mut b, (0.0, 0.0), (1.0, 1.0));
        it.id = ItemId(41);
        b.apply(Command::AddImage(it)).unwrap();
        assert!(b.alloc_id().0 > 41);
    }

    #[test]
    fn bounds_of_empty_board_is_none() {
        assert_eq!(Board::new().bounds(), None);
    }

    #[test]
    fn bounds_is_union_of_items() {
        let mut b = Board::new();
        let a = item(&mut b, (0.0, 0.0), (10.0, 10.0));
        let c = item(&mut b, (-5.0, 20.0), (10.0, 10.0));
        b.apply(Command::AddImage(a)).unwrap();
        b.apply(Command::AddImage(c)).unwrap();
        let r = b.bounds().unwrap();
        assert_eq!(r.min, Vec2::new(-5.0, 0.0));
        assert_eq!(r.max, Vec2::new(10.0, 30.0));
    }

    #[test]
    fn next_placement_on_empty_board_is_origin() {
        assert_eq!(Board::new().next_placement(20.0), Vec2::ZERO);
    }

    #[test]
    fn next_placement_is_right_of_bounds_top_aligned() {
        let mut b = Board::new();
        let a = item(&mut b, (0.0, 10.0), (100.0, 50.0));
        let c = item(&mut b, (30.0, -40.0), (100.0, 50.0));
        b.apply(Command::AddImage(a)).unwrap();
        b.apply(Command::AddImage(c)).unwrap();
        assert_eq!(b.next_placement(20.0), Vec2::new(150.0, -40.0));
    }

    #[test]
    fn command_roundtrips_through_serde() {
        let mut b = Board::new();
        let cmd = Command::AddImage(item(&mut b, (1.5, 2.5), (3.0, 4.0)));
        let json = serde_json::to_string(&cmd).unwrap();
        let back: Command = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cmd);
    }
}
