//! The board model: elements (images, notes, …) placed in world space, plus the `Command`s
//! that change them.
//!
//! Invariant: all mutation goes through [`Board::apply`].

use crate::config::Color;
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
    /// The frame this element belongs to (moves with it, keeps it fitted). Like frames in
    /// Blender's node editor: membership is explicit, not "whatever happens to be inside".
    /// A reference to a frame that no longer exists is ignored (so deleting a frame and
    /// undoing restores the grouping). Frames may belong to frames (nesting), never in a
    /// loop: [`Board::apply`] rejects commands that would create one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<ItemId>,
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
    Frame(FrameData),
    Arrow(ArrowData),
}

/// What kind of element an item is (for summaries and type checks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementType {
    Image,
    Note,
    Frame,
    Arrow,
}

/// A titled rectangle that groups an area of the board. Drawn behind other elements;
/// moving it moves the elements inside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameData {
    pub size: Vec2,
    #[serde(default)]
    pub title: String,
    #[serde(default = "FrameData::default_color")]
    pub color: Color,
    /// Font family of the title; `None` = the default font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Title font size in world units.
    #[serde(default = "FrameData::default_title_font_size")]
    pub title_font_size: f64,
    #[serde(default)]
    pub title_bold: bool,
    #[serde(default)]
    pub title_italic: bool,
    #[serde(default)]
    pub title_underline: bool,
}

/// Font and emphasis of a text element (a note's text or a frame's title).
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    /// World units (= pixels at 100% zoom).
    pub font_size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Font family; `None` = the default font.
    pub font: Option<String>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size: NoteData::DEFAULT_FONT_SIZE,
            bold: false,
            italic: false,
            underline: false,
            font: None,
        }
    }
}

impl FrameData {
    /// The header band (inside the top edge) is this many times the title font size high.
    pub const HEADER_FACTOR: f64 = 1.8;

    pub fn default_color() -> Color {
        Color::rgb(0x8a, 0x8a, 0x8a)
    }

    pub fn default_title_font_size() -> f64 {
        NoteData::DEFAULT_FONT_SIZE
    }

    /// Height (world units) of the header band holding the title, inside the top edge.
    pub fn header_height(&self) -> f64 {
        self.title_font_size * Self::HEADER_FACTOR
    }
}

/// A straight arrow from `from` to `to` (head at `to`). Both points are offsets from the
/// item's `position`, which is the top-left of the arrow's bounding box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrowData {
    pub from: Vec2,
    pub to: Vec2,
    /// The arrow's own colour; `None` = the theme accent. Older boards stored the old fixed
    /// default (`LEGACY_DEFAULT_COLOR`), which is read as `None`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "ArrowData::deserialize_color"
    )]
    pub color: Option<Color>,
    /// Line width in world units.
    #[serde(default = "ArrowData::default_width")]
    pub width: f64,
}

impl ArrowData {
    /// The fixed arrow colour older boards stored for every arrow.
    pub const LEGACY_DEFAULT_COLOR: Color = Color::rgb(0xe5, 0xb5, 0x67);

    fn deserialize_color<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Color>, D::Error> {
        let c = Option::<Color>::deserialize(d)?;
        Ok(c.filter(|c| *c != Self::LEGACY_DEFAULT_COLOR))
    }

    pub fn default_width() -> f64 {
        4.0
    }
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
    /// The file name the image had when it was added (e.g. `forest.jpg`), if known.
    /// See `image_name`. Absent in older files and for pasted image data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// When the image was added to the board, in Unix seconds (UTC). Absent in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<i64>,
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
    #[serde(default)]
    pub italic: bool,
    /// Font family (e.g. "Inter"); `None` = the default font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
}

/// A font family name is valid if it's absent (default font) or a short, non-blank name.
pub fn font_name_is_valid(font: &Option<String>) -> bool {
    font.as_ref()
        .is_none_or(|f| !f.trim().is_empty() && f.len() <= 200 && !f.chars().any(char::is_control))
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
            && font_name_is_valid(&self.font)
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
            && self.name.as_deref().is_none_or(crate::image_name::is_valid)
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
            frame: None,
            kind: ItemKind::Image(ImageData {
                asset,
                size,
                scale: 1.0,
                look: Look::default(),
                name: None,
                added: None,
            }),
        }
    }

    /// A new note with the default font.
    pub fn note(id: ItemId, position: Vec2, text: impl Into<String>, size: Vec2) -> Item {
        Item {
            id,
            position,
            frame: None,
            kind: ItemKind::Note(NoteData {
                text: text.into(),
                size,
                font_size: NoteData::DEFAULT_FONT_SIZE,
                bold: false,
                underline: false,
                font: None,
                italic: false,
            }),
        }
    }

    /// A frame covering `rect` (world coordinates) with a title.
    pub fn frame(id: ItemId, rect: Rect, title: impl Into<String>) -> Item {
        Item {
            id,
            position: rect.min,
            frame: None,
            kind: ItemKind::Frame(FrameData {
                size: rect.size(),
                title: title.into(),
                color: FrameData::default_color(),
                font: None,
                title_font_size: FrameData::default_title_font_size(),
                title_bold: false,
                title_italic: false,
                title_underline: false,
            }),
        }
    }

    /// An arrow between two world points (head at `to`). Its position is the top-left of
    /// the two points' bounding box.
    pub fn arrow(id: ItemId, from: Vec2, to: Vec2) -> Item {
        let min = Vec2::new(from.x.min(to.x), from.y.min(to.y));
        Item {
            id,
            position: min,
            frame: None,
            kind: ItemKind::Arrow(ArrowData {
                from: from - min,
                to: to - min,
                color: None,
                width: ArrowData::default_width(),
            }),
        }
    }

    /// World endpoints of an arrow item.
    pub fn arrow_points(&self) -> Option<(Vec2, Vec2)> {
        self.as_arrow()
            .map(|a| (self.position + a.from, self.position + a.to))
    }

    /// The smallest `next_id` a board holding this item may use: past its own id and the
    /// frame it references, so a new element can never take over a (deleted) frame's
    /// identity and adopt its old members.
    pub fn min_next_id(&self) -> u64 {
        let own = self.id.0.saturating_add(1);
        self.frame.map_or(own, |f| own.max(f.0.saturating_add(1)))
    }

    /// Font and emphasis of the element's text (note text, frame title); `None` for
    /// elements without text.
    pub fn text_style(&self) -> Option<TextStyle> {
        match &self.kind {
            ItemKind::Note(n) => Some(TextStyle {
                font_size: n.font_size,
                bold: n.bold,
                italic: n.italic,
                underline: n.underline,
                font: n.font.clone(),
            }),
            ItemKind::Frame(f) => Some(TextStyle {
                font_size: f.title_font_size,
                bold: f.title_bold,
                italic: f.title_italic,
                underline: f.title_underline,
                font: f.font.clone(),
            }),
            ItemKind::Image(_) | ItemKind::Arrow(_) => None,
        }
    }

    /// The element with its text style replaced (unchanged for elements without text).
    pub fn with_text_style(&self, style: &TextStyle) -> Item {
        let mut it = self.clone();
        match &mut it.kind {
            ItemKind::Note(n) => {
                n.font_size = style.font_size;
                n.bold = style.bold;
                n.italic = style.italic;
                n.underline = style.underline;
                n.font = style.font.clone();
            }
            ItemKind::Frame(f) => {
                f.title_font_size = style.font_size;
                f.title_bold = style.bold;
                f.title_italic = style.italic;
                f.title_underline = style.underline;
                f.font = style.font.clone();
            }
            ItemKind::Image(_) | ItemKind::Arrow(_) => {}
        }
        it
    }

    pub fn element_type(&self) -> ElementType {
        match self.kind {
            ItemKind::Image(_) => ElementType::Image,
            ItemKind::Note(_) => ElementType::Note,
            ItemKind::Frame(_) => ElementType::Frame,
            ItemKind::Arrow(_) => ElementType::Arrow,
        }
    }

    pub fn as_frame(&self) -> Option<&FrameData> {
        match &self.kind {
            ItemKind::Frame(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_frame_mut(&mut self) -> Option<&mut FrameData> {
        match &mut self.kind {
            ItemKind::Frame(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_arrow(&self) -> Option<&ArrowData> {
        match &self.kind {
            ItemKind::Arrow(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_arrow_mut(&mut self) -> Option<&mut ArrowData> {
        match &mut self.kind {
            ItemKind::Arrow(d) => Some(d),
            _ => None,
        }
    }

    /// Whether world point `p` hits this element. `tolerance` is a world distance (a few
    /// screen pixels at the current zoom). Images and notes are hit anywhere inside; frames
    /// only on their border or the title strip above it (so clicks inside reach their
    /// contents); arrows along their line.
    pub fn hit(&self, p: Vec2, tolerance: f64) -> bool {
        let b = self.bounds();
        match &self.kind {
            ItemKind::Image(_) | ItemKind::Note(_) => b.contains(p),
            ItemKind::Frame(_) => {
                let t = tolerance;
                let outer = Rect {
                    min: b.min - Vec2::new(t, t),
                    max: b.max + Vec2::new(t, t),
                };
                let inner = Rect {
                    min: b.min + Vec2::new(t, t),
                    max: b.max - Vec2::new(t, t),
                };
                let on_border = outer.contains(p)
                    && !(inner.width() > 0.0 && inner.height() > 0.0 && inner.contains(p));
                // The title sits in a header band inside the top edge.
                let header = match &self.kind {
                    ItemKind::Frame(f) => f.header_height().min(b.height()),
                    _ => 0.0,
                };
                let in_header = b.contains(p) && p.y <= b.min.y + header;
                on_border || in_header
            }
            ItemKind::Arrow(a) => {
                let (from, to) = (self.position + a.from, self.position + a.to);
                distance_to_segment(p, from, to) <= tolerance + a.width / 2.0
            }
        }
    }

    /// Whether a rubber band `r` selects this element: images and notes when they touch it,
    /// frames and arrows only when fully inside it.
    pub fn selected_by_rect(&self, r: &Rect) -> bool {
        let b = self.bounds();
        match self.kind {
            ItemKind::Image(_) | ItemKind::Note(_) => b.intersects(r),
            ItemKind::Frame(_) | ItemKind::Arrow(_) => r.contains(b.min) && r.contains(b.max),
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
        // Not its own frame (longer loops are a board-level check).
        let membership_ok = self.frame != Some(self.id);
        membership_ok
            && self.position.x.is_finite()
            && self.position.y.is_finite()
            && match &self.kind {
                ItemKind::Image(d) => d.is_valid(),
                ItemKind::Note(d) => d.is_valid(),
                ItemKind::Frame(d) => {
                    d.size.x.is_finite()
                        && d.size.y.is_finite()
                        && d.size.x > 0.0
                        && d.size.y > 0.0
                        && font_name_is_valid(&d.font)
                        && (NoteData::MIN_FONT_SIZE..=NoteData::MAX_FONT_SIZE)
                            .contains(&d.title_font_size)
                }
                ItemKind::Arrow(d) => {
                    let finite = [d.from.x, d.from.y, d.to.x, d.to.y]
                        .iter()
                        .all(|v| v.is_finite());
                    finite && d.from != d.to && d.width.is_finite() && d.width > 0.0
                }
            }
    }

    /// Size of the bounding box on the board.
    pub fn display_size(&self) -> Vec2 {
        match &self.kind {
            ItemKind::Image(d) => d.display_size(),
            ItemKind::Note(d) => d.size,
            ItemKind::Frame(d) => d.size,
            ItemKind::Arrow(d) => Vec2::new((d.to.x - d.from.x).abs(), (d.to.y - d.from.y).abs()),
        }
    }

    /// World-space bounding box.
    pub fn bounds(&self) -> Rect {
        match &self.kind {
            // From the actual endpoints: offsets written by hand or by an agent need not be
            // normalized to start at (0, 0).
            ItemKind::Arrow(a) => Rect::from_origin_size(self.position + a.from, a.to - a.from),
            _ => Rect::from_origin_size(self.position, self.display_size()),
        }
    }

    /// Resized by `factor` around world point `anchor` (handle dragging). Images scale;
    /// notes resize their text box and keep their font size.
    pub fn resized_about(&self, anchor: Vec2, factor: f64) -> Item {
        let mut it = self.clone();
        it.position = anchor + (it.position - anchor) * factor;
        match &mut it.kind {
            ItemKind::Image(d) => d.scale *= factor,
            ItemKind::Note(d) => d.size = d.size * factor,
            ItemKind::Frame(d) => d.size = d.size * factor,
            ItemKind::Arrow(d) => {
                d.from = d.from * factor;
                d.to = d.to * factor;
            }
        }
        it
    }

    /// Whether `other` may replace this item: same kind, and for images the same asset and
    /// native size (those identify the pixels).
    pub fn can_be_replaced_by(&self, other: &Item) -> bool {
        match (&self.kind, &other.kind) {
            (ItemKind::Image(a), ItemKind::Image(b)) => a.asset == b.asset && a.size == b.size,
            (ItemKind::Note(_), ItemKind::Note(_))
            | (ItemKind::Frame(_), ItemKind::Frame(_))
            | (ItemKind::Arrow(_), ItemKind::Arrow(_)) => true,
            _ => false,
        }
    }
}

/// Distance from `p` to the segment `a`–`b`.
fn distance_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f64 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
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
    #[error("frame {0:?} would end up inside itself")]
    MembershipCycle(ItemId),
}

/// A frame that is (indirectly) its own member, if any: following `frame` links between
/// existing frames from it leads back to it. References to missing items, or to items that
/// aren't frames, end a chain.
pub fn membership_cycle(items: &[Item]) -> Option<ItemId> {
    let frames: HashSet<ItemId> = items
        .iter()
        .filter(|i| i.as_frame().is_some())
        .map(|i| i.id)
        .collect();
    let parent: HashMap<ItemId, ItemId> = items
        .iter()
        .filter(|i| frames.contains(&i.id))
        .filter_map(|i| i.frame.filter(|f| frames.contains(f)).map(|f| (i.id, f)))
        .collect();
    let mut acyclic: HashSet<ItemId> = HashSet::new();
    for i in items.iter().filter(|i| frames.contains(&i.id)) {
        let mut path = HashSet::new();
        let mut cur = i.id;
        loop {
            if acyclic.contains(&cur) {
                break;
            }
            if !path.insert(cur) {
                return Some(cur);
            }
            match parent.get(&cur) {
                Some(&p) => cur = p,
                None => break,
            }
        }
        acyclic.extend(path);
    }
    None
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
        if let Some(id) = membership_cycle(&items) {
            return Err(BoardError::MembershipCycle(id));
        }
        let next_id = items.iter().map(Item::min_next_id).max().unwrap_or(0);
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
    /// Commands that would put a frame (indirectly) inside itself fail with `MembershipCycle`.
    pub fn apply(&mut self, cmd: Command) -> Result<Command, BoardError> {
        // Only adding or replacing items can change memberships.
        let check = matches!(
            cmd,
            Command::AddItem(_) | Command::Insert(_) | Command::Replace(_)
        );
        let next_id = self.next_id;
        let inverse = self.apply_unchecked(cmd)?;
        if check && let Some(id) = membership_cycle(&self.items) {
            // The inverse of a just-applied command cannot fail.
            let _ = self.apply_unchecked(inverse);
            self.next_id = next_id;
            return Err(BoardError::MembershipCycle(id));
        }
        Ok(inverse)
    }

    fn apply_unchecked(&mut self, cmd: Command) -> Result<Command, BoardError> {
        match cmd {
            Command::AddItem(item) => {
                if !item.is_valid() {
                    return Err(BoardError::InvalidGeometry(item.id));
                }
                if self.item(item.id).is_some() {
                    return Err(BoardError::DuplicateId(item.id));
                }
                let id = item.id;
                self.next_id = self.next_id.max(item.min_next_id());
                self.items.push(item);
                Ok(Command::Remove(vec![id]))
            }
            Command::Insert(list) => {
                let mut seen = HashSet::new();
                for (_, it) in &list {
                    if !it.is_valid() {
                        return Err(BoardError::InvalidGeometry(it.id));
                    }
                    if self.item(it.id).is_some() || !seen.insert(it.id) {
                        return Err(BoardError::DuplicateId(it.id));
                    }
                }
                let ids = list.iter().map(|(_, it)| it.id).collect();
                for (index, it) in list {
                    self.next_id = self.next_id.max(it.min_next_id());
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
                // Reject moves whose result isn't finite (would be saved as `null`).
                for &i in &indices {
                    let p = self.items[i].position + delta;
                    if !(p.x.is_finite() && p.y.is_finite()) {
                        return Err(BoardError::InvalidGeometry(self.items[i].id));
                    }
                }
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
                    self.next_id = self.next_id.max(it.min_next_id());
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

    /// Topmost item hit at world point `p` (see [`Item::hit`]).
    pub fn hit_test(&self, p: Vec2, tolerance: f64) -> Option<ItemId> {
        self.items
            .iter()
            .rev()
            .find(|i| i.hit(p, tolerance))
            .map(|i| i.id)
    }

    /// Items a rubber band `r` selects (see [`Item::selected_by_rect`]), bottom to top.
    pub fn ids_in_rect(&self, r: &Rect) -> Vec<ItemId> {
        self.items
            .iter()
            .filter(|i| i.selected_by_rect(r))
            .map(|i| i.id)
            .collect()
    }

    /// The members of frame `id` (elements whose `frame` is `id`), bottom to top. They move
    /// along when the frame is dragged. Empty if `id` isn't a frame.
    pub fn contents_of_frame(&self, id: ItemId) -> Vec<ItemId> {
        if !self.item(id).is_some_and(|f| f.as_frame().is_some()) {
            return Vec::new();
        }
        self.items
            .iter()
            .filter(|i| i.id != id && i.frame == Some(id))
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
            frame: None,
            kind: ItemKind::Image(ImageData {
                asset: AssetId::from_bytes(b"x"),
                size: Vec2::new(size.0, size.1),
                scale: 1.0,
                look: Default::default(),
                name: None,
                added: None,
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

    // ---- frames & arrows ----

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::from_origin_size(Vec2::new(x, y), Vec2::new(w, h))
    }

    #[test]
    fn frame_constructor_and_bounds() {
        let f = Item::frame(ItemId(1), rect(10.0, 20.0, 300.0, 200.0), "Ships");
        assert_eq!(f.bounds(), rect(10.0, 20.0, 300.0, 200.0));
        assert_eq!(f.as_frame().unwrap().title, "Ships");
        assert!(f.is_valid());
        assert_eq!(f.element_type(), ElementType::Frame);
    }

    #[test]
    fn arrow_constructor_normalizes_position_and_keeps_direction() {
        let a = Item::arrow(ItemId(2), Vec2::new(100.0, 50.0), Vec2::new(40.0, 80.0));
        assert_eq!(a.position, Vec2::new(40.0, 50.0));
        assert_eq!(a.bounds(), rect(40.0, 50.0, 60.0, 30.0));
        assert_eq!(
            a.arrow_points(),
            Some((Vec2::new(100.0, 50.0), Vec2::new(40.0, 80.0)))
        );
        assert!(a.is_valid());
        // Moving the item moves both endpoints.
        let mut moved = a.clone();
        moved.position += Vec2::new(5.0, 5.0);
        assert_eq!(
            moved.arrow_points(),
            Some((Vec2::new(105.0, 55.0), Vec2::new(45.0, 85.0)))
        );
    }

    #[test]
    fn degenerate_arrow_is_invalid() {
        let a = Item::arrow(ItemId(2), Vec2::new(1.0, 1.0), Vec2::new(1.0, 1.0));
        assert!(!a.is_valid());
    }

    #[test]
    fn resizing_frames_and_arrows() {
        let f = Item::frame(ItemId(1), rect(0.0, 0.0, 100.0, 50.0), "");
        assert_eq!(
            f.resized_about(Vec2::ZERO, 2.0).bounds(),
            rect(0.0, 0.0, 200.0, 100.0)
        );
        let a = Item::arrow(ItemId(2), Vec2::new(0.0, 0.0), Vec2::new(10.0, 20.0));
        let r = a.resized_about(Vec2::ZERO, 3.0);
        assert_eq!(r.arrow_points(), Some((Vec2::ZERO, Vec2::new(30.0, 60.0))));
        assert_eq!(
            r.as_arrow().unwrap().width,
            a.as_arrow().unwrap().width,
            "width unchanged"
        );
    }

    #[test]
    fn frame_is_hit_on_border_and_header_not_inside() {
        let f = Item::frame(ItemId(1), rect(0.0, 0.0, 300.0, 300.0), "T");
        let header = f.as_frame().unwrap().header_height();
        assert!(header > 0.0);
        let tol = 2.0;
        assert!(f.hit(Vec2::new(150.0, 1.0), tol), "top edge");
        assert!(f.hit(Vec2::new(299.0, 150.0), tol), "right edge");
        assert!(
            f.hit(Vec2::new(150.0, 301.5), tol),
            "just outside bottom edge"
        );
        assert!(
            f.hit(Vec2::new(20.0, header * 0.5), tol),
            "inside the header band"
        );
        assert!(
            !f.hit(Vec2::new(150.0, header + 20.0), tol),
            "below the header: the contents"
        );
        assert!(!f.hit(Vec2::new(150.0, -20.0), tol), "above the frame");
        assert!(!f.hit(Vec2::new(400.0, 150.0), tol), "outside");
    }

    #[test]
    fn frame_header_grows_with_title_size() {
        let mut f = Item::frame(ItemId(1), rect(0.0, 0.0, 300.0, 300.0), "T");
        let small = f.as_frame().unwrap().header_height();
        f.as_frame_mut().unwrap().title_font_size = 48.0;
        assert!(f.as_frame().unwrap().header_height() > small);
        assert!(f.is_valid());
        f.as_frame_mut().unwrap().title_font_size = 0.5;
        assert!(!f.is_valid(), "title size out of range");
    }

    #[test]
    fn text_style_round_trips_for_notes_and_frames() {
        let style = TextStyle {
            font_size: 40.0,
            bold: true,
            italic: true,
            underline: false,
            font: Some("Inter".into()),
        };
        let n = Item::note(ItemId(1), Vec2::ZERO, "t", Vec2::new(100.0, 30.0));
        assert_eq!(n.text_style(), Some(TextStyle::default()));
        let n2 = n.with_text_style(&style);
        assert_eq!(n2.text_style(), Some(style.clone()));
        assert!(n2.as_note().unwrap().italic);
        let f = Item::frame(ItemId(2), rect(0.0, 0.0, 10.0, 10.0), "T");
        let f2 = f.with_text_style(&style);
        assert_eq!(f2.text_style(), Some(style.clone()));
        assert_eq!(f2.as_frame().unwrap().title_font_size, 40.0);
        let img = Item::image(
            ItemId(3),
            AssetId::from_bytes(b"x"),
            Vec2::ZERO,
            Vec2::new(1.0, 1.0),
        );
        assert_eq!(img.text_style(), None);
        assert_eq!(
            img.with_text_style(&style),
            img,
            "images have no text style"
        );
        // Old frames/notes without the new fields load with defaults.
        let json =
            r#"{"id":4,"position":{"x":0.0,"y":0.0},"type":"frame","size":{"x":5.0,"y":5.0}}"#;
        let it: Item = serde_json::from_str(json).unwrap();
        assert_eq!(it.text_style(), Some(TextStyle::default()));
    }

    #[test]
    fn arrow_is_hit_along_its_line_only() {
        let a = Item::arrow(ItemId(2), Vec2::new(0.0, 0.0), Vec2::new(100.0, 100.0));
        let tol = 2.0;
        assert!(a.hit(Vec2::new(50.0, 50.0), tol));
        assert!(a.hit(Vec2::new(51.0, 49.0), tol), "near the line");
        assert!(
            !a.hit(Vec2::new(80.0, 20.0), tol),
            "inside the bounding box but far from the line"
        );
        assert!(!a.hit(Vec2::new(110.0, 110.0), tol), "beyond the head");
    }

    #[test]
    fn rubber_band_rules_per_kind() {
        let img = Item::image(
            ItemId(0),
            AssetId::from_bytes(b"x"),
            Vec2::ZERO,
            Vec2::new(10.0, 10.0),
        );
        let frame = Item::frame(ItemId(1), rect(0.0, 0.0, 100.0, 100.0), "");
        let arrow = Item::arrow(ItemId(2), Vec2::new(0.0, 0.0), Vec2::new(50.0, 50.0));
        let partial = rect(5.0, 5.0, 60.0, 60.0);
        assert!(img.selected_by_rect(&partial), "images: touching is enough");
        assert!(
            !frame.selected_by_rect(&partial),
            "frames: must be fully inside"
        );
        assert!(
            !arrow.selected_by_rect(&rect(10.0, 10.0, 60.0, 60.0)),
            "arrows: must be fully inside"
        );
        let all = rect(-1.0, -1.0, 200.0, 200.0);
        assert!(frame.selected_by_rect(&all) && arrow.selected_by_rect(&all));
    }

    #[test]
    fn hit_test_inside_frame_finds_the_content_or_nothing() {
        let mut b = Board::new();
        let frame = Item::frame(b.alloc_id(), rect(0.0, 0.0, 100.0, 100.0), "");
        let img = Item::image(
            b.alloc_id(),
            AssetId::from_bytes(b"x"),
            Vec2::new(10.0, 10.0),
            Vec2::new(20.0, 20.0),
        );
        let (fid, iid) = (frame.id, img.id);
        b.apply(Command::AddItem(frame)).unwrap();
        b.apply(Command::AddItem(img)).unwrap();
        assert_eq!(b.hit_test(Vec2::new(15.0, 15.0), 1.0), Some(iid));
        assert_eq!(
            b.hit_test(Vec2::new(60.0, 60.0), 1.0),
            None,
            "empty inside: rubber band, not the frame"
        );
        assert_eq!(b.hit_test(Vec2::new(60.0, 0.5), 1.0), Some(fid));
    }

    #[test]
    fn contents_of_frame_are_its_members_not_what_is_inside() {
        let mut b = Board::new();
        let frame = Item::frame(b.alloc_id(), rect(0.0, 0.0, 100.0, 100.0), "");
        let inside = Item::image(
            b.alloc_id(),
            AssetId::from_bytes(b"x"),
            Vec2::new(10.0, 10.0),
            Vec2::new(20.0, 20.0),
        );
        let across = Item::image(
            b.alloc_id(),
            AssetId::from_bytes(b"x"),
            Vec2::new(90.0, 10.0),
            Vec2::new(20.0, 20.0),
        );
        let arrow = Item::arrow(b.alloc_id(), Vec2::new(5.0, 5.0), Vec2::new(50.0, 50.0));
        let (fid, iid, aid) = (frame.id, inside.id, arrow.id);
        // Membership is explicit: `inside` is geometrically inside but not a member;
        // `across` (partly outside) and the arrow are members.
        let mut across = across;
        across.frame = Some(fid);
        let mut arrow = arrow;
        arrow.frame = Some(fid);
        let across_id = across.id;
        for it in [frame, inside, across, arrow] {
            b.apply(Command::AddItem(it)).unwrap();
        }
        assert_eq!(b.contents_of_frame(fid), vec![across_id, aid]);
        assert!(!b.contents_of_frame(fid).contains(&iid));
        assert!(b.contents_of_frame(iid).is_empty(), "not a frame");
    }

    #[test]
    fn frames_and_arrows_serialize_with_type_tags() {
        let f = Item::frame(ItemId(1), rect(0.0, 0.0, 10.0, 10.0), "t");
        let a = Item::arrow(ItemId(2), Vec2::ZERO, Vec2::new(5.0, 5.0));
        for it in [f, a] {
            let json = serde_json::to_value(&it).unwrap();
            assert!(json.get("type").is_some());
            let back: Item = serde_json::from_value(json).unwrap();
            assert_eq!(back, it);
        }
        // Color/width/title defaults when absent.
        let minimal = r#"{"id":3,"position":{"x":0.0,"y":0.0},"type":"arrow","from":{"x":0.0,"y":0.0},"to":{"x":1.0,"y":1.0}}"#;
        let it: Item = serde_json::from_str(minimal).unwrap();
        assert_eq!(it.as_arrow().unwrap().width, ArrowData::default_width());
    }

    #[test]
    fn image_name_and_added_time_round_trip_and_are_optional() {
        let mut it = Item::image(
            ItemId(1),
            AssetId::from_bytes(b"n"),
            Vec2::ZERO,
            Vec2::new(4.0, 3.0),
        );
        // Absent fields aren't written at all (older apps read the file unchanged).
        let json = serde_json::to_value(&it).unwrap();
        assert!(json.get("name").is_none() && json.get("added").is_none());

        let img = it.as_image_mut().unwrap();
        img.name = Some("forest.jpg".into());
        img.added = Some(1_764_590_400);
        let json = serde_json::to_value(&it).unwrap();
        assert_eq!(json["name"], "forest.jpg");
        assert_eq!(json["added"], 1_764_590_400);
        let back: Item = serde_json::from_value(json).unwrap();
        assert_eq!(back, it);
        assert!(it.is_valid());
    }

    #[test]
    fn an_image_with_a_bad_name_is_invalid() {
        let mut it = Item::image(
            ItemId(1),
            AssetId::from_bytes(b"n"),
            Vec2::ZERO,
            Vec2::new(4.0, 3.0),
        );
        it.as_image_mut().unwrap().name = Some("../etc/passwd".into());
        assert!(!it.is_valid());
        it.as_image_mut().unwrap().name = Some(String::new());
        assert!(!it.is_valid());
    }

    #[test]
    fn arrows_follow_the_accent_unless_they_have_their_own_colour() {
        let a = Item::arrow(ItemId(1), Vec2::ZERO, Vec2::new(5.0, 5.0));
        assert_eq!(
            a.as_arrow().unwrap().color,
            None,
            "new arrows use the theme accent"
        );
        let json = serde_json::to_value(&a).unwrap();
        assert!(json.get("color").is_none());
        // Older boards stored the old fixed default; it now means "follow the accent".
        let old = r##"{"id":2,"position":{"x":0.0,"y":0.0},"type":"arrow","from":{"x":0.0,"y":0.0},"to":{"x":1.0,"y":1.0},"color":"#e5b567"}"##;
        let it: Item = serde_json::from_str(old).unwrap();
        assert_eq!(it.as_arrow().unwrap().color, None);
        // A different stored colour is kept.
        let custom = old.replace("#e5b567", "#ff0000");
        let it: Item = serde_json::from_str(&custom).unwrap();
        assert_eq!(it.as_arrow().unwrap().color, Some(Color::rgb(0xff, 0, 0)));
        let back: Item = serde_json::from_value(serde_json::to_value(&it).unwrap()).unwrap();
        assert_eq!(back, it);
    }

    #[test]
    fn kinds_cannot_replace_each_other() {
        let f = Item::frame(ItemId(1), rect(0.0, 0.0, 10.0, 10.0), "");
        let mut a = Item::arrow(ItemId(1), Vec2::ZERO, Vec2::new(5.0, 5.0));
        assert!(!f.can_be_replaced_by(&a));
        a.position.x += 1.0;
        assert!(Item::arrow(ItemId(1), Vec2::ZERO, Vec2::new(5.0, 5.0)).can_be_replaced_by(&a));
    }

    #[test]
    fn moves_that_overflow_are_rejected_without_change() {
        let mut b = three();
        let before = b.items().to_vec();
        let huge = Command::Move {
            ids: vec![ItemId(0)],
            delta: Vec2::new(1e308, 0.0),
        };
        b.apply(huge.clone()).unwrap();
        assert_eq!(b.apply(huge), Err(BoardError::InvalidGeometry(ItemId(0))));
        assert!(b.items().iter().all(Item::is_valid));
        let mut b = three();
        let g = Geometry {
            id: ItemId(1),
            position: Vec2::new(f64::NAN, 0.0),
        };
        assert_eq!(
            b.apply(Command::SetGeometry(vec![g])),
            Err(BoardError::InvalidGeometry(ItemId(1)))
        );
        assert_eq!(b.items(), &before[..]);
    }

    #[test]
    fn insert_validates_items() {
        let mut b = three();
        let wide = Item::frame(ItemId(50), rect(-1e308, 0.0, 0.0, 10.0), "");
        let mut wide = wide;
        if let Some(f) = wide.as_frame_mut() {
            f.size.x = f64::INFINITY;
        }
        assert_eq!(
            b.apply(Command::Insert(vec![(0, wide)])),
            Err(BoardError::InvalidGeometry(ItemId(50)))
        );
        assert_eq!(b.items().len(), 3);
    }

    #[test]
    fn frames_may_belong_to_frames_but_never_in_a_cycle() {
        let fr = |id: u64, parent: Option<u64>| {
            let mut f = Item::frame(ItemId(id), rect(0.0, 0.0, 10.0, 10.0), "");
            f.frame = parent.map(ItemId);
            f
        };
        // Nesting is fine; a frame in itself is not.
        assert!(fr(2, Some(1)).is_valid());
        assert!(!fr(1, Some(1)).is_valid());
        let mut b = Board::from_items(vec![fr(1, None), fr(2, Some(1)), fr(3, Some(2))]).unwrap();
        let before = b.items().to_vec();
        // 1 joining its grandchild 3 would close a loop.
        assert_eq!(
            b.apply(Command::Replace(vec![fr(1, Some(3))])),
            Err(BoardError::MembershipCycle(ItemId(1)))
        );
        assert_eq!(b.items(), &before[..], "unchanged after the rejection");
        // Also inside a batch, which rolls back as a whole.
        let batch = Command::Batch(vec![
            Command::Move {
                ids: vec![ItemId(2)],
                delta: Vec2::new(5.0, 0.0),
            },
            Command::Replace(vec![fr(2, Some(3))]),
        ]);
        assert!(b.apply(batch).is_err());
        assert_eq!(b.items(), &before[..]);
        // Inserting a frame that would close a loop with existing ones.
        let mut b2 = Board::from_items(vec![fr(2, Some(1))]).unwrap();
        assert_eq!(
            b2.apply(Command::Insert(vec![(0, fr(1, Some(2)))])),
            Err(BoardError::MembershipCycle(ItemId(1)))
        );
        assert_eq!(b2.items().len(), 1);
        // Loading a cyclic board fails; a dangling reference doesn't count.
        assert!(Board::from_items(vec![fr(1, Some(2)), fr(2, Some(1))]).is_err());
        assert!(Board::from_items(vec![fr(1, Some(9))]).is_ok());
        assert_eq!(membership_cycle(&[fr(1, Some(2)), fr(2, Some(3))]), None);
    }

    #[test]
    fn frames_with_infinite_size_are_invalid() {
        let mut f = Item::frame(ItemId(1), rect(0.0, 0.0, 10.0, 10.0), "");
        f.as_frame_mut().unwrap().size.x = f64::INFINITY;
        assert!(!f.is_valid());
    }

    #[test]
    fn arrow_bounds_follow_the_endpoints_even_if_not_normalized() {
        let mut a = Item::arrow(ItemId(1), Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0));
        // An editor/agent writes world-like offsets: `to` left of `position`.
        let d = a.as_arrow_mut().unwrap();
        d.from = Vec2::new(0.0, 0.0);
        d.to = Vec2::new(-100.0, 50.0);
        assert_eq!(a.bounds(), rect(-100.0, 0.0, 100.0, 50.0));
        assert!(a.selected_by_rect(&rect(-101.0, -1.0, 102.0, 52.0)));
    }

    #[test]
    fn fonts_are_optional_and_validated() {
        let mut n = Item::note(ItemId(1), Vec2::ZERO, "t", Vec2::new(100.0, 30.0));
        assert_eq!(n.as_note().unwrap().font, None, "default font");
        n.as_note_mut().unwrap().font = Some("Inter".into());
        assert!(n.is_valid());
        n.as_note_mut().unwrap().font = Some(String::new());
        assert!(!n.is_valid(), "empty family name");
        n.as_note_mut().unwrap().font = Some("x".repeat(300));
        assert!(!n.is_valid(), "absurdly long family name");
        let mut f = Item::frame(ItemId(2), rect(0.0, 0.0, 10.0, 10.0), "T");
        assert_eq!(f.as_frame().unwrap().font, None);
        f.as_frame_mut().unwrap().font = Some(" ".into());
        assert!(!f.is_valid(), "blank family name");
        // Older files without the field load with the default font.
        let json = r#"{"id":3,"position":{"x":0.0,"y":0.0},"type":"note","text":"a","size":{"x":10.0,"y":10.0},"font_size":24.0}"#;
        let it: Item = serde_json::from_str(json).unwrap();
        assert_eq!(it.as_note().unwrap().font, None);
        // The default isn't written out.
        let out = serde_json::to_string(&it).unwrap();
        assert!(!out.contains("font\""), "{out}");
    }

    // ---- queries ----

    #[test]
    fn hit_test_returns_topmost() {
        let mut b = three();
        let top = item(&mut b, (5.0, 5.0), (10.0, 10.0));
        let top_id = top.id;
        b.apply(Command::AddItem(top)).unwrap();
        assert_eq!(b.hit_test(Vec2::new(7.0, 7.0), 0.5), Some(top_id));
        assert_eq!(b.hit_test(Vec2::new(1.0, 1.0), 0.5), Some(ItemId(0)));
        assert_eq!(b.hit_test(Vec2::new(15.0, 1.0), 0.5), None);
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
