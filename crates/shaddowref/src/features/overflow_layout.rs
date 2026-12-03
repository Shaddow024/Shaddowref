//! A horizontal layout that never forces its container wider than a small overflow
//! indicator: children are laid out left to right, and when they don't all fit, the ones at
//! the end are dropped and the indicator (the child named [`INDICATOR_NAME`]) takes their
//! place (if there is one, and if it fits). Its minimum width is the indicator's at most, so
//! what the info bar shows never makes the window grow: used for the bar's left part
//! (without an indicator) and its hint.
//!
//! Dropped children are still allocated (at their natural size, past the right edge) and
//! clipped by the container (`Overflow::Hidden`), so nothing toggles visibility during
//! allocation.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk4 as gtk;

/// The child with this widget name is the overflow indicator (e.g. a `…` key cap).
pub const INDICATOR_NAME: &str = "overflow-indicator";

/// How many of the leading children (natural `widths`) to show in `available` pixels.
/// All of them if they fit; otherwise as many as fit together with the indicator
/// (`indicator` pixels wide, after another `spacing`).
pub fn visible_count(widths: &[i32], spacing: i32, indicator: i32, available: i32) -> usize {
    let gaps = spacing * (widths.len().saturating_sub(1)) as i32;
    if widths.iter().sum::<i32>() + gaps <= available {
        return widths.len();
    }
    let mut used = indicator;
    let mut count = 0;
    for &w in widths {
        if used + w + spacing > available {
            break;
        }
        used += w + spacing;
        count += 1;
    }
    count
}

/// Widths for [`RightFirstLayout`]: the right-hand children (natural widths, left to right)
/// get theirs first, from the right edge inwards, as far as `available` allows; the first
/// child gets the rest. Returns (first child's width, right-hand widths).
pub fn right_first(right: &[i32], spacing: i32, available: i32) -> (i32, Vec<i32>) {
    let mut left = available.max(0);
    let mut widths = vec![0; right.len()];
    for (i, &w) in right.iter().enumerate().rev() {
        let given = w.min(left - spacing).max(0);
        if given > 0 {
            left -= given + spacing;
        }
        widths[i] = given;
    }
    (left.max(0), widths)
}

glib::wrapper! {
    /// A horizontal row whose minimum width is 0: the children after the first get their
    /// natural widths first (right to left), the first child takes what is left. Used by the
    /// info bar, so its right side (the drag hint) wins over its left side.
    pub struct RightFirstLayout(ObjectSubclass<right_first_imp::RightFirstLayout>)
        @extends gtk::LayoutManager;
}

impl RightFirstLayout {
    /// `spacing`: pixels between children.
    pub fn new(spacing: i32) -> Self {
        let layout: Self = glib::Object::new();
        layout.imp().spacing.set(spacing);
        layout
    }
}

/// All laid-out children of `widget`.
fn all_children(widget: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut child = widget.first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        if c.should_layout() {
            out.push(c);
        }
    }
    out
}

mod right_first_imp {
    use super::*;

    #[derive(Default)]
    pub struct RightFirstLayout {
        pub spacing: std::cell::Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RightFirstLayout {
        const NAME: &'static str = "ShaddowrefRightFirstLayout";
        type Type = super::RightFirstLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for RightFirstLayout {}

    impl LayoutManagerImpl for RightFirstLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            _for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let children = all_children(widget);
            match orientation {
                gtk::Orientation::Horizontal => {
                    let widths: Vec<i32> = children.iter().map(natural_width).collect();
                    let gaps = self.spacing.get() * (widths.len().saturating_sub(1)) as i32;
                    (0, widths.iter().sum::<i32>() + gaps, -1, -1)
                }
                _ => children
                    .iter()
                    .map(|c| c.measure(gtk::Orientation::Vertical, -1))
                    .fold((0, 0, -1, -1), |acc, m| {
                        (acc.0.max(m.0), acc.1.max(m.1), -1, -1)
                    }),
            }
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let children = all_children(widget);
            let Some((first, rest)) = children.split_first() else {
                return;
            };
            let spacing = self.spacing.get();
            let naturals: Vec<i32> = rest.iter().map(natural_width).collect();
            let (first_w, widths) = right_first(&naturals, spacing, width);
            place(first, 0, first_w, height);
            let mut x = width;
            for (child, &w) in rest.iter().zip(&widths).rev() {
                if w == 0 {
                    // Nothing left for it: past the right edge, clipped.
                    place(child, width + spacing, natural_width(child), height);
                    continue;
                }
                x -= w;
                place(child, x, w, height);
                x -= spacing;
            }
        }
    }
}

glib::wrapper! {
    pub struct OverflowLayout(ObjectSubclass<imp::OverflowLayout>)
        @extends gtk::LayoutManager;
}

impl OverflowLayout {
    /// `spacing`: pixels between children.
    pub fn new(spacing: i32) -> Self {
        let layout: Self = glib::Object::new();
        layout.imp().spacing.set(spacing);
        layout
    }
}

/// The laid-out children of `widget`: the items, and the indicator (if any).
fn children(widget: &gtk::Widget) -> (Vec<gtk::Widget>, Option<gtk::Widget>) {
    let mut items = Vec::new();
    let mut indicator = None;
    let mut child = widget.first_child();
    while let Some(c) = child {
        child = c.next_sibling();
        if !c.should_layout() {
            continue;
        }
        if c.widget_name() == INDICATOR_NAME {
            indicator = Some(c);
        } else {
            items.push(c);
        }
    }
    (items, indicator)
}

fn natural_width(w: &gtk::Widget) -> i32 {
    w.measure(gtk::Orientation::Horizontal, -1).1
}

/// Place `child` at `x`, `width` wide: the full `height` if it fills vertically (like a
/// separator), else its natural height, vertically centred.
fn place(child: &gtk::Widget, x: i32, width: i32, height: i32) {
    let h = if child.valign() == gtk::Align::Fill {
        height
    } else {
        child
            .measure(gtk::Orientation::Vertical, width)
            .1
            .min(height)
    };
    let y = (height - h) / 2;
    child.size_allocate(&gtk::Allocation::new(x, y, width, h), -1);
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct OverflowLayout {
        pub spacing: std::cell::Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for OverflowLayout {
        const NAME: &'static str = "ShaddowrefOverflowLayout";
        type Type = super::OverflowLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for OverflowLayout {}

    impl LayoutManagerImpl for OverflowLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            _for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let (items, indicator) = children(widget);
            let spacing = self.spacing.get();
            match orientation {
                gtk::Orientation::Horizontal => {
                    // Minimum: nothing (even the indicator is dropped if it doesn't fit).
                    // Natural: every item.
                    let widths: Vec<i32> = items.iter().map(natural_width).collect();
                    let gaps = spacing * (widths.len().saturating_sub(1)) as i32;
                    (0, widths.iter().sum::<i32>() + gaps, -1, -1)
                }
                _ => items
                    .iter()
                    .chain(indicator.as_ref())
                    .map(|c| c.measure(gtk::Orientation::Vertical, -1))
                    .fold((0, 0, -1, -1), |acc, m| {
                        (acc.0.max(m.0), acc.1.max(m.1), -1, -1)
                    }),
            }
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let (items, indicator) = children(widget);
            let spacing = self.spacing.get();
            let widths: Vec<i32> = items.iter().map(natural_width).collect();
            let indicator_w = indicator.as_ref().map_or(0, natural_width);
            let shown = visible_count(&widths, spacing, indicator_w, width);
            let off = width + spacing;
            let mut x = 0;
            for (i, (child, &w)) in items.iter().zip(&widths).enumerate() {
                // Dropped items go past the right edge, where the container clips them.
                let at = if i < shown { x } else { off };
                place(child, at, w, height);
                if i < shown {
                    x += w + spacing;
                }
            }
            if let Some(ind) = indicator {
                let needed = shown < items.len() && x + indicator_w <= width;
                let at = if needed { x } else { off };
                place(&ind, at, indicator_w, height);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::visible_count;

    #[test]
    fn everything_fits() {
        assert_eq!(visible_count(&[50, 60, 70], 10, 20, 200), 3);
        assert_eq!(visible_count(&[50, 60, 70], 10, 20, 1000), 3);
    }

    #[test]
    fn trailing_items_make_room_for_the_indicator() {
        // 50 + 10 + 60 + 10 + 20 (indicator) = 150 fits; the third item doesn't.
        assert_eq!(visible_count(&[50, 60, 70], 10, 20, 199), 2);
        assert_eq!(visible_count(&[50, 60, 70], 10, 20, 150), 2);
        assert_eq!(visible_count(&[50, 60, 70], 10, 20, 149), 1);
        // Only the indicator fits.
        assert_eq!(visible_count(&[50, 60, 70], 10, 20, 25), 0);
        assert_eq!(visible_count(&[50, 60, 70], 10, 20, 0), 0);
    }

    #[test]
    fn right_side_wins() {
        use super::right_first;
        // Everything fits: the first child gets the slack.
        assert_eq!(right_first(&[100, 20], 8, 400), (264, vec![100, 20]));
        // Too narrow: the right-hand children keep their widths, the first one shrinks.
        assert_eq!(right_first(&[100, 20], 8, 140), (4, vec![100, 20]));
        // Even narrower: the rightmost child first, then what's left.
        assert_eq!(right_first(&[100, 20], 8, 60), (0, vec![24, 20]));
        assert_eq!(right_first(&[100, 20], 8, 0), (0, vec![0, 0]));
    }

    #[test]
    fn no_items() {
        assert_eq!(visible_count(&[], 10, 20, 0), 0);
    }
}
