//! The board model: elements (images, notes, …) placed in world space, plus the `Command`s
//! that change them.
//!
//! Invariant: all mutation goes through [`Board::apply`].

use crate::geometry::{Rect, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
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

/// One element on the board. `position` is the top-left corner of its bounding box in
/// world coordinates; everything kind-specific lives in [`ItemKind`].
/// New element types (frames, arrows, …) are new `ItemKind` variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub position: Vec2,
    #[serde(flatten)]
    pub kind: ItemKind,
}

/// Serialized with a `"type"` tag next to the common fields, e.g.
/// `{"id": 1, "position": {..}, "type": "note", "text": ..}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ItemKind {
    Image(ImageData),
    Note(NoteData),
}

/// What kind of element an item is (for summaries and type checks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementType {
    Image,
    Note,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageData {
    pub asset: AssetId,
    /// Native pixel size of the image.
    pub size: Vec2,
    pub scale: f64,
    /// Rotation, flips, crop and colour. Absent in older files (= defaults).
    #[serde(default)]
    pub look: Look,
}

/// A text note: text laid out in a box. Resizing the note changes the box (the text
/// re-wraps); the font size is a separate property.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoteData {
    pub text: String,
    /// Size of the text box in world units.
    pub size: Vec2,
    /// Font size in world units (= pixels at 100% zoom).
    pub font_size: f64,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub underline: bool,
}

impl NoteData {
    pub const DEFAULT_FONT_SIZE: f64 = 24.0;
    pub const MIN_FONT_SIZE: f64 = 4.0;
    pub const MAX_FONT_SIZE: f64 = 512.0;

    pub fn is_valid(&self) -> bool {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        positive(self.size.x)
            && positive(self.size.y)
            && (Self::MIN_FONT_SIZE..=Self::MAX_FONT_SIZE).contains(&self.font_size)
    }
}

/// How an image is displayed, apart from position and scale.
/// Order of operations: crop the source, flip it, then rotate around its center.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Clockwise quarter turns, 0..=3.
    pub quarter_turns: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    /// Visible part of the source image in normalized coordinates (0..1); `None` = all.
    pub crop: Option<Rect>,
    pub grayscale: bool,
}

impl Look {
    /// Turns in range and the crop (if any) a non-empty rect inside the unit square.
    pub fn is_valid(&self) -> bool {
        self.quarter_turns < 4
            && self.crop.is_none_or(|c| {
                [c.min.x, c.min.y, c.max.x, c.max.y]
                    .iter()
                    .all(|v| v.is_finite())
                    && c.min.x >= 0.0
                    && c.min.y >= 0.0
                    && c.max.x <= 1.0
                    && c.max.y <= 1.0
                    && c.width() > 0.0
                    && c.height() > 0.0
            })
    }

    /// The crop rect, or the full unit rect.
    pub fn crop_or_full(&self) -> Rect {
        self.crop
            .unwrap_or(Rect::from_origin_size(Vec2::ZERO, Vec2::new(1.0, 1.0)))
    }
}

impl ImageData {
    /// Positive finite size and scale, and a valid look.
    pub fn is_valid(&self) -> bool {
        let positive = |v: f64| v.is_finite() && v > 0.0;
        positive(self.size.x)
            && positive(self.size.y)
            && positive(self.scale)
            && self.look.is_valid()
    }

    /// Size of the cropped image at its scale, before rotation (its "local" size).
    pub fn local_size(&self) -> Vec2 {
        let crop = self.look.crop_or_full().size();
        Vec2::new(crop.x * self.size.x, crop.y * self.size.y) * self.scale
    }

    /// Size on the board: local size, with width/height swapped for odd quarter turns.
    pub fn display_size(&self) -> Vec2 {
        let s = self.local_size();
        if self.look.quarter_turns % 2 == 1 {
            Vec2::new(s.y, s.x)
        } else {
            s
        }
    }
}

impl Item {
    /// A new image at scale 1 with the default look.
    pub fn image(id: ItemId, asset: AssetId, position: Vec2, size: Vec2) -> Item {
        Item {
            id,
            position,
            kind: ItemKind::Image(ImageData {
                asset,
                size,
                scale: 1.0,
                look: Look::default(),
            }),
        }
    }

    /// A new note with the default font.
    pub fn note(id: ItemId, position: Vec2, text: impl Into<String>, size: Vec2) -> Item {
        Item {
            id,
            position,
            kind: ItemKind::Note(NoteData {
                text: text.into(),
                size,
                font_size: NoteData::DEFAULT_FONT_SIZE,
                bold: false,
                underline: false,
            }),
        }
    }

    pub fn element_type(&self) -> ElementType {
        match self.kind {
            ItemKind::Image(_) => ElementType::Image,
            ItemKind::Note(_) => ElementType::Note,
        }
    }

    pub fn as_image(&self) -> Option<&ImageData> {
        match &self.kind {
            ItemKind::Image(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_image_mut(&mut self) -> Option<&mut ImageData> {
        match &mut self.kind {
            ItemKind::Image(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_note(&self) -> Option<&NoteData> {
        match &self.kind {
            ItemKind::Note(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_note_mut(&mut self) -> Option<&mut NoteData> {
        match &mut self.kind {
            ItemKind::Note(d) => Some(d),
            _ => None,
        }
    }

    /// The image asset this item uses, if any.
    pub fn asset(&self) -> Option<&AssetId> {
        self.as_image().map(|d| &d.asset)
    }

    /// Finite position and valid kind-specific data.
    pub fn is_valid(&self) -> bool {
        self.position.x.is_finite()
            && self.position.y.is_finite()
            && match &self.kind {
                ItemKind::Image(d) => d.is_valid(),
                ItemKind::Note(d) => d.is_valid(),
            }
    }

    /// Size of the bounding box on the board.
    pub fn display_size(&self) -> Vec2 {
        match &self.kind {
            ItemKind::Image(d) => d.display_size(),
            ItemKind::Note(d) => d.size,
        }
    }

    /// World-space bounding box.
    pub fn bounds(&self) -> Rect {
        Rect::from_origin_size(self.position, self.display_size())
    }

    /// Resized by `factor` around world point `anchor` (handle dragging). Images scale;
    /// notes resize their text box and keep their font size.
    pub fn resized_about(&self, anchor: Vec2, factor: f64) -> Item {
        let mut it = self.clone();
        it.position = anchor + (it.position - anchor) * factor;
        match &mut it.kind {
            ItemKind::Image(d) => d.scale *= factor,
            ItemKind::Note(d) => d.size = d.size * factor,
        }
        it
    }

    /// Whether `other` may replace this item: same kind, and for images the same asset and
    /// native size (those identify the pixels).
    pub fn can_be_replaced_by(&self, other: &Item) -> bool {
        match (&self.kind, &other.kind) {
            (ItemKind::Image(a), ItemKind::Image(b)) => a.asset == b.asset && a.size == b.size,
            (ItemKind::Note(_), ItemKind::Note(_)) => true,
            _ => false,
        }
    }
}

/// New position of one item, used by [`Command::SetGeometry`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Geometry {
    pub id: ItemId,
    pub position: Vec2,
}

/// A board change. [`Board::apply`] returns the inverse command, which is what undo replays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Add on top.
    AddItem(Item),
    /// Insert items at z-indices (ascending). Inverse of `Remove`.
    Insert(Vec<(usize, Item)>),
    Remove(Vec<ItemId>),
    Move {
        ids: Vec<ItemId>,
        delta: Vec2,
    },
    SetGeometry(Vec<Geometry>),
    /// The complete new z-order (bottom to top); must be a permutation of the current items.
    Reorder(Vec<ItemId>),
    /// Replace items (matched by id) with new states, keeping z-order. For look changes
    /// (rotate/flip/crop/grayscale) and anything else that edits items wholesale.
    Replace(Vec<Item>),
    /// Applied in order, atomically: if one fails, the earlier ones are rolled back.
    Batch(Vec<Command>),
}

#[derive(Debug, Error, PartialEq)]
pub enum BoardError {
    #[error("item {0:?} already exists")]
    DuplicateId(ItemId),
    #[error("item {0:?} does not exist")]
    UnknownId(ItemId),
    #[error("reorder is not a permutation of the current items")]
    InvalidOrder,
    #[error("item {0:?}: its type, asset and native size can't be changed")]
    ImmutableField(ItemId),
    #[error("replace list contains item {0:?} twice")]
    DuplicateInReplace(ItemId),
    #[error("item {0:?} has invalid geometry")]
    InvalidGeometry(ItemId),
}

/// Items in z-order: later items are drawn on top.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Board {
    items: Vec<Item>,
    next_id: u64,
}

impl Board {
    pub fn new() -> Self {
        Self::default()
    }

    /// Board with exactly these items in this z-order. Fails on duplicate ids and on
    /// invalid geometry (non-finite position, or size/scale not finite and positive).
    /// `next_id` is one past the largest id (0 if empty).
    pub fn from_items(items: Vec<Item>) -> Result<Board, BoardError> {
        let mut seen = HashSet::with_capacity(items.len());
        for it in &items {
            if !it.is_valid() {
                return Err(BoardError::InvalidGeometry(it.id));
            }
            if !seen.insert(it.id) {
                return Err(BoardError::DuplicateId(it.id));
            }
        }
        let next_id = items
            .iter()
            .map(|i| i.id.0.saturating_add(1))
            .max()
            .unwrap_or(0);
        Ok(Board { items, next_id })
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Reserve a fresh, never-before-used item id.
    pub fn alloc_id(&mut self) -> ItemId {
        let id = ItemId(self.next_id);
        self.next_id += 1;
        id
    }

    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Apply `cmd` and return its inverse. On error the board is unchanged (including `next_id`).
    pub fn apply(&mut self, cmd: Command) -> Result<Command, BoardError> {
        match cmd {
            Command::AddItem(item) => {
                if !item.is_valid() {
                    return Err(BoardError::InvalidGeometry(item.id));
                }
                if self.item(item.id).is_some() {
                    return Err(BoardError::DuplicateId(item.id));
                }
                let id = item.id;
                self.next_id = self.next_id.max(id.0 + 1);
                self.items.push(item);
                Ok(Command::Remove(vec![id]))
            }
            Command::Insert(list) => {
                let mut seen = HashSet::new();
                for (_, it) in &list {
                    if self.item(it.id).is_some() || !seen.insert(it.id) {
                        return Err(BoardError::DuplicateId(it.id));
                    }
                }
                let ids = list.iter().map(|(_, it)| it.id).collect();
                for (index, it) in list {
                    self.next_id = self.next_id.max(it.id.0 + 1);
                    let index = index.min(self.items.len());
                    self.items.insert(index, it);
                }
                Ok(Command::Remove(ids))
            }
            Command::Remove(ids) => {
                let mut seen = HashSet::new();
                let mut indices = Vec::new();
                for id in ids {
                    if seen.insert(id) {
                        indices.push(self.index_of(id).ok_or(BoardError::UnknownId(id))?);
                    }
                }
                indices.sort_unstable();
                let removed: Vec<(usize, Item)> = indices
                    .iter()
                    .rev()
                    .map(|&i| (i, self.items.remove(i)))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                Ok(Command::Insert(removed))
            }
            Command::Move { ids, delta } => {
                let indices = self.indices_of(&ids)?;
                // The inverse restores the exact old positions: `(p + d) - d` drifts in floating point.
                let mut old = Vec::with_capacity(indices.len());
                for &i in &indices {
                    let it = &self.items[i];
                    old.push(Geometry {
                        id: it.id,
                        position: it.position,
                    });
                }
                for i in indices {
                    self.items[i].position += delta;
                }
                old.reverse();
                Ok(Command::SetGeometry(old))
            }
            Command::SetGeometry(geoms) => {
                let ids: Vec<ItemId> = geoms.iter().map(|g| g.id).collect();
                let indices = self.indices_of(&ids)?;
                for g in &geoms {
                    let valid = g.position.x.is_finite() && g.position.y.is_finite();
                    if !valid {
                        return Err(BoardError::InvalidGeometry(g.id));
                    }
                }
                let mut old = Vec::with_capacity(geoms.len());
                for (i, g) in indices.into_iter().zip(geoms) {
                    let it = &mut self.items[i];
                    old.push(Geometry {
                        id: it.id,
                        position: it.position,
                    });
                    it.position = g.position;
                }
                // Restore in reverse so duplicate ids end up at their original values.
                old.reverse();
                Ok(Command::SetGeometry(old))
            }
            Command::Reorder(order) => {
                if order.len() != self.items.len() {
                    return Err(BoardError::InvalidOrder);
                }
                let mut by_id: HashMap<ItemId, &Item> =
                    self.items.iter().map(|i| (i.id, i)).collect();
                let mut new_items = Vec::with_capacity(order.len());
                for id in &order {
                    let it = by_id.remove(id).ok_or(BoardError::InvalidOrder)?;
                    new_items.push(it.clone());
                }
                let old = self.items.iter().map(|i| i.id).collect();
                self.items = new_items;
                Ok(Command::Reorder(old))
            }
            Command::Replace(items) => {
                let mut seen = HashSet::new();
                for it in &items {
                    if !seen.insert(it.id) {
                        return Err(BoardError::DuplicateInReplace(it.id));
                    }
                }
                let ids: Vec<ItemId> = items.iter().map(|i| i.id).collect();
                let indices = self.indices_of(&ids)?;
                for (&i, it) in indices.iter().zip(&items) {
                    if !it.is_valid() {
                        return Err(BoardError::InvalidGeometry(it.id));
                    }
                    let current = &self.items[i];
                    if !current.can_be_replaced_by(it) {
                        return Err(BoardError::ImmutableField(it.id));
                    }
                }
                let mut old = Vec::with_capacity(items.len());
                for (i, it) in indices.into_iter().zip(items) {
                    old.push(std::mem::replace(&mut self.items[i], it));
                }
                Ok(Command::Replace(old))
            }
            Command::Batch(cmds) => {
                let next_id = self.next_id;
                let mut inverses = Vec::with_capacity(cmds.len());
                for c in cmds {
                    match self.apply(c) {
                        Ok(inv) => inverses.push(inv),
                        Err(e) => {
                            for inv in inverses.into_iter().rev() {
                                // Inverses of just-applied commands cannot fail.
                                let _ = self.apply(inv);
                            }
                            self.next_id = next_id;
                            return Err(e);
                        }
                    }
                }
                inverses.reverse();
                Ok(Command::Batch(inverses))
            }
        }
    }

    fn index_of(&self, id: ItemId) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }

    /// Indices of `ids`, failing on the first unknown one.
    fn indices_of(&self, ids: &[ItemId]) -> Result<Vec<usize>, BoardError> {
        ids.iter()
            .map(|&id| self.index_of(id).ok_or(BoardError::UnknownId(id)))
            .collect()
    }

    /// Topmost item containing world point `p`.
    pub fn hit_test(&self, p: Vec2) -> Option<ItemId> {
        self.items
            .iter()
            .rev()
            .find(|i| i.bounds().contains(p))
            .map(|i| i.id)
    }

    /// Items intersecting `r`, bottom to top.
    pub fn ids_in_rect(&self, r: &Rect) -> Vec<ItemId> {
        self.items
            .iter()
            .filter(|i| i.bounds().intersects(r))
            .map(|i| i.id)
            .collect()
    }

    /// Union of the bounds of the given items (unknown ids are skipped).
    pub fn bounds_of(&self, ids: &[ItemId]) -> Option<Rect> {
        self.items
            .iter()
            .filter(|i| ids.contains(&i.id))
            .map(Item::bounds)
            .reduce(|a, b| a.union(&b))
    }

    /// Current z-order with `ids` moved to the top, keeping their relative order.
    pub fn order_bring_to_front(&self, ids: &[ItemId]) -> Vec<ItemId> {
        let (sel, rest): (Vec<ItemId>, Vec<ItemId>) = self
            .items
            .iter()
            .map(|i| i.id)
            .partition(|id| ids.contains(id));
        rest.into_iter().chain(sel).collect()
    }

    /// Current z-order with `ids` moved to the bottom, keeping their relative order.
    pub fn order_send_to_back(&self, ids: &[ItemId]) -> Vec<ItemId> {
        let (sel, rest): (Vec<ItemId>, Vec<ItemId>) = self
            .items
            .iter()
            .map(|i| i.id)
            .partition(|id| ids.contains(id));
        sel.into_iter().chain(rest).collect()
    }

    /// Union of all item bounds, or `None` for an empty board.
    pub fn bounds(&self) -> Option<Rect> {
        self.items
            .iter()
            .map(Item::bounds)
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

/// Test-only shorthand for the image data of an item known to be an image.
#[cfg(test)]
pub(crate) trait TestImage {
    fn im(&self) -> &ImageData;
    fn imm(&mut self) -> &mut ImageData;
}

#[cfg(test)]
impl TestImage for Item {
    fn im(&self) -> &ImageData {
        self.as_image().expect("test item is an image")
    }
    fn imm(&mut self) -> &mut ImageData {
        self.as_image_mut().expect("test item is an image")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(unused_imports)]
    use crate::board::{ImageData, ItemKind, TestImage};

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

    fn item(board: &mut Board, pos: (f64, f64), size: (f64, f64)) -> Item {
        Item {
            id: board.alloc_id(),
            position: Vec2::new(pos.0, pos.1),
            kind: ItemKind::Image(ImageData {
                asset: AssetId::from_bytes(b"x"),
                size: Vec2::new(size.0, size.1),
                scale: 1.0,
                look: Default::default(),
            }),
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
        it.imm().scale = 0.5;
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
        b.apply(Command::AddItem(first.clone())).unwrap();
        b.apply(Command::AddItem(second.clone())).unwrap();
        assert_eq!(b.items(), &[first, second]);
    }

    // ---- commands & inverses ----

    /// Board with three 10x10 items at x = 0, 20, 40 (ids 0, 1, 2).
    fn three() -> Board {
        let mut b = Board::new();
        for x in [0.0, 20.0, 40.0] {
            let it = item(&mut b, (x, 0.0), (10.0, 10.0));
            b.apply(Command::AddItem(it)).unwrap();
        }
        b
    }

    fn ids(b: &Board) -> Vec<u64> {
        b.items().iter().map(|i| i.id.0).collect()
    }

    /// Applying a command and then its inverse restores the items exactly.
    fn assert_roundtrip(mut b: Board, cmd: Command) {
        let before = b.items().to_vec();
        let inverse = b.apply(cmd.clone()).unwrap();
        assert_ne!(b.items(), &before[..], "{cmd:?} changed nothing");
        let redo = b.apply(inverse).unwrap();
        assert_eq!(b.items(), &before[..], "inverse of {cmd:?} did not restore");
        b.apply(redo).unwrap();
    }

    #[test]
    fn add_image_inverse_is_remove() {
        let mut b = three();
        let it = item(&mut b, (0.0, 50.0), (5.0, 5.0));
        let id = it.id;
        assert_eq!(
            b.apply(Command::AddItem(it)).unwrap(),
            Command::Remove(vec![id])
        );
    }

    #[test]
    fn remove_restores_original_z_positions() {
        assert_roundtrip(three(), Command::Remove(vec![ItemId(0), ItemId(2)]));
        let mut b = three();
        b.apply(Command::Remove(vec![ItemId(1)])).unwrap();
        assert_eq!(ids(&b), vec![0, 2]);
    }

    #[test]
    fn remove_unknown_id_fails_without_change() {
        let mut b = three();
        assert_eq!(
            b.apply(Command::Remove(vec![ItemId(0), ItemId(99)])),
            Err(BoardError::UnknownId(ItemId(99)))
        );
        assert_eq!(ids(&b), vec![0, 1, 2]);
    }

    #[test]
    fn move_and_inverse() {
        let mut b = three();
        b.apply(Command::Move {
            ids: vec![ItemId(1)],
            delta: Vec2::new(5.0, -5.0),
        })
        .unwrap();
        assert_eq!(b.item(ItemId(1)).unwrap().position, Vec2::new(25.0, -5.0));
        assert_roundtrip(
            three(),
            Command::Move {
                ids: vec![ItemId(0), ItemId(2)],
                delta: Vec2::new(1.0, 2.0),
            },
        );
    }

    #[test]
    fn set_geometry_and_inverse() {
        let g = Geometry {
            id: ItemId(2),
            position: Vec2::new(-1.0, -1.0),
        };
        let mut b = three();
        b.apply(Command::SetGeometry(vec![g])).unwrap();
        let it = b.item(ItemId(2)).unwrap();
        assert_eq!(
            (it.position, it.im().scale),
            (g.position, 1.0),
            "SetGeometry only moves"
        );
        assert_roundtrip(three(), Command::SetGeometry(vec![g]));
    }

    #[test]
    fn reorder_and_inverse() {
        let mut b = three();
        b.apply(Command::Reorder(vec![ItemId(2), ItemId(0), ItemId(1)]))
            .unwrap();
        assert_eq!(ids(&b), vec![2, 0, 1]);
        assert_roundtrip(
            three(),
            Command::Reorder(vec![ItemId(1), ItemId(2), ItemId(0)]),
        );
    }

    #[test]
    fn reorder_must_be_a_permutation() {
        let mut b = three();
        for bad in [vec![0, 1], vec![0, 1, 1], vec![0, 1, 2, 3], vec![0, 1, 9]] {
            let order = bad.into_iter().map(ItemId).collect();
            assert_eq!(
                b.apply(Command::Reorder(order)),
                Err(BoardError::InvalidOrder)
            );
        }
        assert_eq!(ids(&b), vec![0, 1, 2]);
    }

    #[test]
    fn batch_roundtrip_and_atomicity() {
        assert_roundtrip(
            three(),
            Command::Batch(vec![
                Command::Move {
                    ids: vec![ItemId(0)],
                    delta: Vec2::new(1.0, 1.0),
                },
                Command::Remove(vec![ItemId(1)]),
            ]),
        );
        let mut b = three();
        let before = b.items().to_vec();
        let res = b.apply(Command::Batch(vec![
            Command::Move {
                ids: vec![ItemId(0)],
                delta: Vec2::new(1.0, 1.0),
            },
            Command::Remove(vec![ItemId(42)]),
        ]));
        assert_eq!(res, Err(BoardError::UnknownId(ItemId(42))));
        assert_eq!(b.items(), &before[..], "failed batch must roll back");
    }

    #[test]
    fn move_undo_is_bit_exact() {
        let mut b = Board::new();
        let mut it = item(&mut b, (0.1, 0.7), (10.0, 10.0));
        it.id = ItemId(0);
        b.apply(Command::AddItem(it)).unwrap();
        let before = b.items().to_vec();
        let inverse = b
            .apply(Command::Move {
                ids: vec![ItemId(0)],
                delta: Vec2::new(0.2, 0.1),
            })
            .unwrap();
        b.apply(inverse).unwrap();
        assert_eq!(b.items(), &before[..], "float drift after undo");
    }

    #[test]
    fn failed_batch_leaves_board_fully_unchanged() {
        let mut b = Board::new();
        let before = b.clone();
        let mut it = item(&mut b.clone(), (0.0, 0.0), (1.0, 1.0));
        it.id = ItemId(100);
        let res = b.apply(Command::Batch(vec![
            Command::AddItem(it),
            Command::Remove(vec![ItemId(7)]),
        ]));
        assert!(res.is_err());
        assert_eq!(b, before, "next_id must be restored too");
    }

    #[test]
    fn local_and_display_size_with_crop_and_rotation() {
        let mut b = Board::new();
        let mut it = item(&mut b, (0.0, 0.0), (200.0, 100.0));
        it.imm().scale = 2.0;
        assert_eq!(it.im().local_size(), Vec2::new(400.0, 200.0));
        it.imm().look.crop = Some(Rect::from_origin_size(
            Vec2::new(0.5, 0.0),
            Vec2::new(0.5, 0.5),
        ));
        assert_eq!(it.im().local_size(), Vec2::new(200.0, 100.0));
        assert_eq!(it.display_size(), Vec2::new(200.0, 100.0));
        it.imm().look.quarter_turns = 1;
        assert_eq!(it.display_size(), Vec2::new(100.0, 200.0));
        assert_eq!(it.bounds().size(), Vec2::new(100.0, 200.0));
        it.imm().look.quarter_turns = 2;
        assert_eq!(it.display_size(), Vec2::new(200.0, 100.0));
    }

    #[test]
    fn replace_and_inverse() {
        let mut b = three();
        let mut new = b.item(ItemId(1)).unwrap().clone();
        new.imm().look.grayscale = true;
        new.imm().look.quarter_turns = 3;
        new.position = Vec2::new(-5.0, -5.0);
        b.apply(Command::Replace(vec![new.clone()])).unwrap();
        assert_eq!(b.item(ItemId(1)), Some(&new));
        assert_eq!(ids(&b), vec![0, 1, 2], "z-order kept");
        assert_roundtrip(three(), Command::Replace(vec![new]));
    }

    #[test]
    fn replace_rejects_unknown_and_duplicate_ids_without_change() {
        let mut b = three();
        let before = b.items().to_vec();
        let mut ghost = before[0].clone();
        ghost.id = ItemId(99);
        assert_eq!(
            b.apply(Command::Replace(vec![ghost])),
            Err(BoardError::UnknownId(ItemId(99)))
        );
        let one = before[1].clone();
        assert_eq!(
            b.apply(Command::Replace(vec![one.clone(), one])),
            Err(BoardError::DuplicateInReplace(ItemId(1)))
        );
        assert_eq!(b.items(), &before[..]);
    }

    #[test]
    fn commands_reject_invalid_items_without_change() {
        let mut b = three();
        let before = b.items().to_vec();
        let mut bad_look = before[0].clone();
        bad_look.imm().look.quarter_turns = 5;
        assert_eq!(
            b.apply(Command::Replace(vec![bad_look])),
            Err(BoardError::InvalidGeometry(ItemId(0)))
        );
        let mut bad_pos = before[1].clone();
        bad_pos.position.x = f64::NAN;
        assert_eq!(
            b.apply(Command::Replace(vec![bad_pos])),
            Err(BoardError::InvalidGeometry(ItemId(1)))
        );
        let mut other_asset = before[2].clone();
        other_asset.imm().asset = AssetId::from_bytes(b"something else");
        assert_eq!(
            b.apply(Command::Replace(vec![other_asset])),
            Err(BoardError::ImmutableField(ItemId(2)))
        );
        let mut other_size = before[2].clone();
        other_size.imm().size = Vec2::new(1.0, 1.0);
        assert_eq!(
            b.apply(Command::Replace(vec![other_size])),
            Err(BoardError::ImmutableField(ItemId(2)))
        );
        let g = Geometry {
            id: ItemId(0),
            position: Vec2::new(f64::INFINITY, 0.0),
        };
        assert_eq!(
            b.apply(Command::SetGeometry(vec![g])),
            Err(BoardError::InvalidGeometry(ItemId(0)))
        );
        let mut new = item(&mut b, (0.0, 0.0), (10.0, 10.0));
        new.imm().scale = -1.0;
        let new_id = new.id;
        assert_eq!(
            b.apply(Command::AddItem(new)),
            Err(BoardError::InvalidGeometry(new_id))
        );
        assert_eq!(b.items(), &before[..]);
    }

    #[test]
    fn items_without_look_deserialize_with_defaults() {
        let json = r#"{"id":3,"type":"image","asset":"ab","position":{"x":1.0,"y":2.0},"size":{"x":3.0,"y":4.0},"scale":1.0}"#;
        let it: Item = serde_json::from_str(json).unwrap();
        assert_eq!(it.im().look, Look::default());
    }

    #[test]
    fn from_items_rejects_invalid_look() {
        let mut b = Board::new();
        let base = item(&mut b, (0.0, 0.0), (10.0, 10.0));
        let unit = |x, y, w, h| Some(Rect::from_origin_size(Vec2::new(x, y), Vec2::new(w, h)));
        for (turns, crop) in [
            (4, None),
            (0, unit(-0.1, 0.0, 0.5, 0.5)),
            (0, unit(0.6, 0.0, 0.5, 0.5)),
            (0, unit(0.0, 0.0, 0.0, 0.5)),
        ] {
            let mut it = base.clone();
            it.imm().look.quarter_turns = turns;
            it.imm().look.crop = crop;
            assert_eq!(
                Board::from_items(vec![it.clone()]),
                Err(BoardError::InvalidGeometry(it.id)),
                "{turns} {crop:?}"
            );
        }
    }

    // ---- queries ----

    #[test]
    fn hit_test_returns_topmost() {
        let mut b = three();
        let top = item(&mut b, (5.0, 5.0), (10.0, 10.0));
        let top_id = top.id;
        b.apply(Command::AddItem(top)).unwrap();
        assert_eq!(b.hit_test(Vec2::new(7.0, 7.0)), Some(top_id));
        assert_eq!(b.hit_test(Vec2::new(1.0, 1.0)), Some(ItemId(0)));
        assert_eq!(b.hit_test(Vec2::new(15.0, 1.0)), None);
    }

    #[test]
    fn ids_in_rect_intersects_in_z_order() {
        let b = three();
        let r = Rect::from_origin_size(Vec2::new(5.0, 5.0), Vec2::new(20.0, 20.0));
        assert_eq!(b.ids_in_rect(&r), vec![ItemId(0), ItemId(1)]);
    }

    #[test]
    fn bounds_of_subset() {
        let b = three();
        let r = b.bounds_of(&[ItemId(0), ItemId(2), ItemId(77)]).unwrap();
        assert_eq!((r.min, r.max), (Vec2::new(0.0, 0.0), Vec2::new(50.0, 10.0)));
        assert_eq!(b.bounds_of(&[]), None);
    }

    #[test]
    fn z_order_helpers() {
        let mut b = three();
        let extra = item(&mut b, (0.0, 0.0), (1.0, 1.0));
        b.apply(Command::AddItem(extra)).unwrap(); // order: 0 1 2 3
        let front = b.order_bring_to_front(&[ItemId(2), ItemId(0)]);
        assert_eq!(front, vec![ItemId(1), ItemId(3), ItemId(0), ItemId(2)]);
        let back = b.order_send_to_back(&[ItemId(3), ItemId(1)]);
        assert_eq!(back, vec![ItemId(1), ItemId(3), ItemId(0), ItemId(2)]);
    }

    #[test]
    fn add_image_rejects_duplicate_id() {
        let mut b = Board::new();
        let it = item(&mut b, (0.0, 0.0), (10.0, 10.0));
        b.apply(Command::AddItem(it.clone())).unwrap();
        assert_eq!(
            b.apply(Command::AddItem(it.clone())),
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
        b.apply(Command::AddItem(it)).unwrap();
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
        b.apply(Command::AddItem(a)).unwrap();
        b.apply(Command::AddItem(c)).unwrap();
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
        b.apply(Command::AddItem(a)).unwrap();
        b.apply(Command::AddItem(c)).unwrap();
        assert_eq!(b.next_placement(20.0), Vec2::new(150.0, -40.0));
    }

    #[test]
    fn from_items_keeps_order_and_sets_next_id() {
        let mut scratch = Board::new();
        let mut a = item(&mut scratch, (0.0, 0.0), (1.0, 1.0));
        let mut c = item(&mut scratch, (5.0, 0.0), (1.0, 1.0));
        a.id = ItemId(7);
        c.id = ItemId(3);
        let mut b = Board::from_items(vec![a.clone(), c.clone()]).unwrap();
        assert_eq!(b.items(), &[a, c]);
        assert_eq!(b.alloc_id(), ItemId(8));
    }

    #[test]
    fn from_items_empty() {
        let mut b = Board::from_items(Vec::new()).unwrap();
        assert!(b.items().is_empty());
        assert_eq!(b.alloc_id(), ItemId(0));
        assert_eq!(Board::from_items(Vec::new()).unwrap(), Board::new());
    }

    #[test]
    fn from_items_rejects_duplicate_ids() {
        let mut scratch = Board::new();
        let a = item(&mut scratch, (0.0, 0.0), (1.0, 1.0));
        let mut c = item(&mut scratch, (5.0, 0.0), (1.0, 1.0));
        c.id = a.id;
        assert_eq!(
            Board::from_items(vec![a.clone(), c]),
            Err(BoardError::DuplicateId(a.id))
        );
    }

    #[test]
    fn from_items_rejects_invalid_geometry() {
        let mut scratch = Board::new();
        let good = item(&mut scratch, (0.0, 0.0), (10.0, 10.0));
        let bad_values = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
        let mut cases: Vec<Item> = Vec::new();
        for v in bad_values {
            let mut it = good.clone();
            it.position.x = v;
            cases.push(it);
            let mut it = good.clone();
            it.position.y = v;
            cases.push(it);
        }
        for v in bad_values.into_iter().chain([0.0, -0.0, -1.0]) {
            let mut it = good.clone();
            it.imm().size.x = v;
            cases.push(it);
            let mut it = good.clone();
            it.imm().size.y = v;
            cases.push(it);
            let mut it = good.clone();
            it.imm().scale = v;
            cases.push(it);
        }
        for bad in cases {
            let mut ok = good.clone();
            ok.id = ItemId(100);
            assert_eq!(
                Board::from_items(vec![ok, bad.clone()]),
                Err(BoardError::InvalidGeometry(bad.id)),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn from_items_accepts_extreme_but_valid_geometry() {
        let mut scratch = Board::new();
        let mut it = item(&mut scratch, (-1e300, 1e300), (1e-300, 1e300));
        it.imm().scale = 1e-300;
        assert!(Board::from_items(vec![it.clone()]).is_ok());
        it.imm().scale = 1e300;
        assert!(Board::from_items(vec![it]).is_ok());
    }

    #[test]
    fn command_roundtrips_through_serde() {
        let mut b = Board::new();
        let cmd = Command::AddItem(item(&mut b, (1.5, 2.5), (3.0, 4.0)));
        let json = serde_json::to_string(&cmd).unwrap();
        let back: Command = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cmd);
    }
}
