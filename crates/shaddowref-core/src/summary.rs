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

/// A property all selected elements share, or not.
#[derive(Debug, Clone, PartialEq)]
pub enum Shared<T> {
    All(T),
    Mixed,
}

impl<T: PartialEq + Clone> Shared<T> {
    /// `All(v)` if every value equals the first, else `Mixed`. `None` for no values.
    pub fn of(values: impl IntoIterator<Item = T>) -> Option<Shared<T>> {
        let mut it = values.into_iter();
        let first = it.next()?;
        Some(if it.all(|v| v == first) {
            Shared::All(first)
        } else {
            Shared::Mixed
        })
    }
}

/// Text style shared by the selected notes (or frame titles).
#[derive(Debug, Clone, PartialEq)]
pub struct StyleSummary {
    /// Font size, if all share it.
    pub font_size: Option<f64>,
    pub bold: Tri,
    pub italic: Tri,
    pub underline: Tri,
    /// Font family (`None` = default font), or mixed.
    pub font: Shared<Option<String>>,
}

impl StyleSummary {
    /// Summary of these styles (at least one).
    pub fn of(styles: &[crate::board::TextStyle]) -> StyleSummary {
        let size = styles.first().map_or(0.0, |s| s.font_size);
        StyleSummary {
            font_size: styles.iter().all(|s| s.font_size == size).then_some(size),
            bold: Tri::of(styles.iter().map(|s| s.bold)),
            italic: Tri::of(styles.iter().map(|s| s.italic)),
            underline: Tri::of(styles.iter().map(|s| s.underline)),
            font: Shared::of(styles.iter().map(|s| s.font.clone())).unwrap_or(Shared::All(None)),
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
        /// The file name it was added from, if exactly one image is selected and it has one.
        name: Option<String>,
        /// When it was added (Unix seconds), if exactly one image is selected and it's known.
        added: Option<i64>,
    },
    Notes {
        count: usize,
        style: StyleSummary,
    },
    Frames {
        count: usize,
        /// The title, if exactly one frame is selected.
        title: Option<String>,
        /// Title style.
        style: StyleSummary,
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
            let single = (count == 1).then_some(imgs[0]);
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
                name: single.and_then(|i| i.name.clone()),
                added: single.and_then(|i| i.added),
            }
        }
        ElementType::Frame => SelectionSummary::Frames {
            count,
            title: (count == 1)
                .then(|| first.as_frame().map(|f| f.title.clone()))
                .flatten(),
            style: StyleSummary::of(&styles(items)),
        },
        ElementType::Arrow => SelectionSummary::Arrows { count },
        ElementType::Note => SelectionSummary::Notes {
            count,
            style: StyleSummary::of(&styles(items)),
        },
    }
}

fn styles(items: &[&Item]) -> Vec<crate::board::TextStyle> {
    items.iter().filter_map(|i| i.text_style()).collect()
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
                name: None,
                added: None,
            }
        );
        b.as_image_mut().unwrap().look.quarter_turns = 2;
        let SelectionSummary::Images { rotation, .. } = summarize(&[&a, &b]) else {
            panic!()
        };
        assert_eq!(rotation, None);
    }

    #[test]
    fn name_and_added_time_only_for_a_single_image() {
        let mut a = image(0);
        let img = a.as_image_mut().unwrap();
        img.name = Some("forest.jpg".into());
        img.added = Some(1_764_590_400);
        let SelectionSummary::Images { name, added, .. } = summarize(&[&a]) else {
            panic!()
        };
        assert_eq!(name.as_deref(), Some("forest.jpg"));
        assert_eq!(added, Some(1_764_590_400));

        let b = a.clone();
        let SelectionSummary::Images { name, added, .. } = summarize(&[&a, &b]) else {
            panic!()
        };
        assert_eq!((name, added), (None, None));

        let plain = image(2);
        let SelectionSummary::Images { name, added, .. } = summarize(&[&plain]) else {
            panic!()
        };
        assert_eq!((name, added), (None, None));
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
                style: StyleSummary {
                    font_size: Some(24.0),
                    bold: Tri::Mixed,
                    italic: Tri::No,
                    underline: Tri::No,
                    font: Shared::All(None),
                },
            }
        );
        b.as_note_mut().unwrap().font_size = 40.0;
        let SelectionSummary::Notes { style, .. } = summarize(&[&a, &b]) else {
            panic!()
        };
        assert_eq!(style.font_size, None);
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
                title: Some("Ships".into()),
                style: StyleSummary::of(&[crate::board::TextStyle::default()]),
            }
        );
        assert_eq!(
            summarize(&[&f, &g]),
            SelectionSummary::Frames {
                count: 2,
                title: None,
                style: StyleSummary::of(&[crate::board::TextStyle::default()]),
            }
        );
        let a = Item::arrow(ItemId(2), Vec2::ZERO, Vec2::new(1.0, 1.0));
        assert_eq!(summarize(&[&a]), SelectionSummary::Arrows { count: 1 });
    }

    #[test]
    fn shared_font_of_notes_and_frames() {
        use crate::geometry::Rect;
        let mut a = note(0);
        let mut b = note(1);
        let SelectionSummary::Notes { style, .. } = summarize(&[&a, &b]) else {
            panic!()
        };
        assert_eq!(style.font, Shared::All(None), "both default");
        a.as_note_mut().unwrap().font = Some("Inter".into());
        b.as_note_mut().unwrap().font = Some("Inter".into());
        let SelectionSummary::Notes { style, .. } = summarize(&[&a, &b]) else {
            panic!()
        };
        assert_eq!(style.font, Shared::All(Some("Inter".into())));
        b.as_note_mut().unwrap().font = None;
        let SelectionSummary::Notes { style, .. } = summarize(&[&a, &b]) else {
            panic!()
        };
        assert_eq!(style.font, Shared::Mixed);
        let mut f = Item::frame(
            ItemId(5),
            Rect::from_origin_size(Vec2::ZERO, Vec2::new(5.0, 5.0)),
            "F",
        );
        f.as_frame_mut().unwrap().font = Some("Serif".into());
        let SelectionSummary::Frames { style, .. } = summarize(&[&f]) else {
            panic!()
        };
        assert_eq!(style.font, Shared::All(Some("Serif".into())));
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
