//! A horizontal layout that never forces its container wider than a small overflow
//! indicator: children are laid out left to right, and when they don't all fit, the ones at
//! the end are dropped and the indicator (the child named [`INDICATOR_NAME`]) takes their
//! place. Used by the info-bar hint, so a long hint never makes the window grow.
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

/// Space between children (pixels).
pub const SPACING: i32 = 12;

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

glib::wrapper! {
    pub struct OverflowLayout(ObjectSubclass<imp::OverflowLayout>)
        @extends gtk::LayoutManager;
}

impl Default for OverflowLayout {
    fn default() -> Self {
        glib::Object::new()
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

/// Give `child` its natural size (at most `height` tall), vertically centred, at `x`.
fn place(child: &gtk::Widget, x: i32, width: i32, height: i32) {
    let h = child
        .measure(gtk::Orientation::Vertical, width)
        .1
        .min(height);
    let y = (height - h) / 2;
    child.size_allocate(&gtk::Allocation::new(x, y, width, h), -1);
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct OverflowLayout;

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
            match orientation {
                gtk::Orientation::Horizontal => {
                    // Minimum: just the indicator. Natural: every item.
                    let min = indicator.as_ref().map_or(0, natural_width);
                    let widths: Vec<i32> = items.iter().map(natural_width).collect();
                    let gaps = SPACING * (widths.len().saturating_sub(1)) as i32;
                    let nat = (widths.iter().sum::<i32>() + gaps).max(min);
                    (min, nat, -1, -1)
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
            let widths: Vec<i32> = items.iter().map(natural_width).collect();
            let indicator_w = indicator.as_ref().map_or(0, natural_width);
            let shown = visible_count(&widths, SPACING, indicator_w, width);
            let mut x = 0;
            for (i, (child, &w)) in items.iter().zip(&widths).enumerate() {
                // Dropped items go past the right edge, where the container clips them.
                let at = if i < shown { x } else { width + SPACING };
                place(child, at, w, height);
                if i < shown {
                    x += w + SPACING;
                }
            }
            if let Some(ind) = indicator {
                let at = if shown < items.len() {
                    x
                } else {
                    width + SPACING
                };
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
    fn no_items() {
        assert_eq!(visible_count(&[], 10, 20, 0), 0);
    }
}
