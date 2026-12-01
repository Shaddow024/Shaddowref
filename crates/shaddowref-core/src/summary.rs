//! A summary of the current selection, for the info bar.

use crate::board::{ElementType, Item};

/// A boolean property across several elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tri {
    No,
    Mixed,
    Yes,
}

impl Tri {
    pub fn of(values: impl IntoIterator<Item = bool>) -> Tri {
        let (mut any_true, mut any_false) = (false, false);
        for v in values {
            if v {
                any_true = true;
            } else {
                any_false = true;
            }
        }
        match (any_true, any_false) {
            (true, true) => Tri::Mixed,
            (true, false) => Tri::Yes,
            _ => Tri::No,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SelectionSummary {
    Empty,
    Images {
        count: usize,
        flip_h: Tri,
        flip_v: Tri,
        grayscale: Tri,
        cropped: Tri,
        /// Clockwise rotation in degrees, if all images share it.
        rotation: Option<u16>,
    },
    Notes {
        count: usize,
        /// Font size, if all notes share it.
        font_size: Option<f64>,
        bold: Tri,
        underline: Tri,
    },
    Frames {
        count: usize,
        /// The title, if exactly one frame is selected.
        title: Option<String>,
    },
    Arrows {
        count: usize,
    },
    /// Different element types selected.
    Mixed {
        count: usize,
        types: Vec<ElementType>,
    },
}

/// Summarize `items` (the selected elements, in any order).
pub fn summarize(items: &[&Item]) -> SelectionSummary {
    let Some(first) = items.first() else {
        return SelectionSummary::Empty;
    };
    let count = items.len();
    let mut types: Vec<ElementType> = Vec::new();
    for it in items {
        if !types.contains(&it.element_type()) {
            types.push(it.element_type());
        }
    }
    if types.len() > 1 {
        return SelectionSummary::Mixed { count, types };
    }
    match first.element_type() {
        ElementType::Image => {
            let imgs: Vec<_> = items.iter().filter_map(|i| i.as_image()).collect();
            let turns = imgs[0].look.quarter_turns;
            SelectionSummary::Images {
                count,
                flip_h: Tri::of(imgs.iter().map(|i| i.look.flip_h)),
                flip_v: Tri::of(imgs.iter().map(|i| i.look.flip_v)),
                grayscale: Tri::of(imgs.iter().map(|i| i.look.grayscale)),
                cropped: Tri::of(imgs.iter().map(|i| i.look.crop.is_some())),
                rotation: imgs
                    .iter()
                    .all(|i| i.look.quarter_turns == turns)
                    .then_some(u16::from(turns) * 90),
            }
        }
        ElementType::Frame => SelectionSummary::Frames {
            count,
            title: (count == 1)
                .then(|| first.as_frame().map(|f| f.title.clone()))
                .flatten(),
        },
        ElementType::Arrow => SelectionSummary::Arrows { count },
        ElementType::Note => {
            let notes: Vec<_> = items.iter().filter_map(|i| i.as_note()).collect();
            let size = notes[0].font_size;
            SelectionSummary::Notes {
                count,
                font_size: notes.iter().all(|n| n.font_size == size).then_some(size),
                bold: Tri::of(notes.iter().map(|n| n.bold)),
                underline: Tri::of(notes.iter().map(|n| n.underline)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{AssetId, ItemId};
    use crate::geometry::Vec2;

    fn image(id: u64) -> Item {
        Item::image(
            ItemId(id),
            AssetId::from_bytes(b"x"),
            Vec2::ZERO,
            Vec2::new(10.0, 10.0),
        )
    }

    fn note(id: u64) -> Item {
        Item::note(ItemId(id), Vec2::ZERO, "hi", Vec2::new(100.0, 40.0))
    }

    #[test]
    fn tri_of() {
        assert_eq!(Tri::of([true, true]), Tri::Yes);
        assert_eq!(Tri::of([false, false]), Tri::No);
        assert_eq!(Tri::of([true, false]), Tri::Mixed);
        assert_eq!(Tri::of([]), Tri::No);
    }

    #[test]
    fn empty() {
        assert_eq!(summarize(&[]), SelectionSummary::Empty);
    }

    #[test]
    fn images_with_shared_and_mixed_properties() {
        let mut a = image(0);
        let mut b = image(1);
        a.as_image_mut().unwrap().look.flip_h = true;
        b.as_image_mut().unwrap().look.flip_h = true;
        a.as_image_mut().unwrap().look.grayscale = true;
        a.as_image_mut().unwrap().look.quarter_turns = 1;
        b.as_image_mut().unwrap().look.quarter_turns = 1;
        assert_eq!(
            summarize(&[&a, &b]),
            SelectionSummary::Images {
                count: 2,
                flip_h: Tri::Yes,
                flip_v: Tri::No,
                grayscale: Tri::Mixed,
                cropped: Tri::No,
                rotation: Some(90),
            }
        );
        b.as_image_mut().unwrap().look.quarter_turns = 2;
        let SelectionSummary::Images { rotation, .. } = summarize(&[&a, &b]) else {
            panic!()
        };
        assert_eq!(rotation, None);
    }

    #[test]
    fn notes_font_size_shared_or_not() {
        let a = note(0);
        let mut b = note(1);
        b.as_note_mut().unwrap().bold = true;
        assert_eq!(
            summarize(&[&a, &b]),
            SelectionSummary::Notes {
                count: 2,
                font_size: Some(24.0),
                bold: Tri::Mixed,
                underline: Tri::No,
            }
        );
        b.as_note_mut().unwrap().font_size = 40.0;
        let SelectionSummary::Notes { font_size, .. } = summarize(&[&a, &b]) else {
            panic!()
        };
        assert_eq!(font_size, None);
    }

    #[test]
    fn frames_and_arrows() {
        use crate::geometry::Rect;
        let f = Item::frame(
            ItemId(0),
            Rect::from_origin_size(Vec2::ZERO, Vec2::new(5.0, 5.0)),
            "Ships",
        );
        let g = Item::frame(
            ItemId(1),
            Rect::from_origin_size(Vec2::ZERO, Vec2::new(5.0, 5.0)),
            "Other",
        );
        assert_eq!(
            summarize(&[&f]),
            SelectionSummary::Frames {
                count: 1,
                title: Some("Ships".into())
            }
        );
        assert_eq!(
            summarize(&[&f, &g]),
            SelectionSummary::Frames {
                count: 2,
                title: None
            }
        );
        let a = Item::arrow(ItemId(2), Vec2::ZERO, Vec2::new(1.0, 1.0));
        assert_eq!(summarize(&[&a]), SelectionSummary::Arrows { count: 1 });
    }

    #[test]
    fn mixed_types() {
        let (a, b, c) = (image(0), note(1), image(2));
        assert_eq!(
            summarize(&[&a, &b, &c]),
            SelectionSummary::Mixed {
                count: 3,
                types: vec![ElementType::Image, ElementType::Note],
            }
        );
    }
}
