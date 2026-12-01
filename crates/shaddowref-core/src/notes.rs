//! Pure rules for text notes: padding, box fitting, font-size steps, style toggles.
//!
//! Text measuring needs a font engine, so [`fit`] takes the measurement as a closure; the
//! GTK app passes a Pango-based one. Everything here is in world units.

use crate::board::NoteData;

/// Padding inside the note box, as a fraction of the font size.
pub const PADDING_EM: f64 = 0.4;
/// Width of a new note on screen (pixels).
pub const NEW_NOTE_SCREEN_WIDTH: f64 = 240.0;
/// Font sizes that [`step_font_size`] moves between (world units).
pub const FONT_SIZE_STEPS: &[f64] = &[
    4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0,
    40.0, 48.0, 56.0, 64.0, 72.0, 80.0, 96.0, 112.0, 128.0, 144.0, 160.0, 192.0, 224.0, 256.0,
    320.0, 384.0, 448.0, 512.0,
];

/// Padding between the box edge and the text, rounded to whole units so an editor widget
/// (integer margins) lines up with the rendered text.
pub fn padding(font_size: f64) -> f64 {
    (font_size * PADDING_EM).round().max(1.0)
}

/// Clamp a font size into the valid range (NaN becomes the default).
pub fn clamp_font_size(size: f64) -> f64 {
    if size.is_nan() {
        return NoteData::DEFAULT_FONT_SIZE;
    }
    size.clamp(NoteData::MIN_FONT_SIZE, NoteData::MAX_FONT_SIZE)
}

/// Narrowest box that still fits one character plus padding.
pub fn min_width(font_size: f64) -> f64 {
    font_size + 2.0 * padding(font_size)
}

/// Width available for the text inside the box.
pub fn content_width(note: &NoteData) -> f64 {
    (note.size.x - 2.0 * padding(note.font_size)).max(1.0)
}

/// `note` with a valid font size, at least [`min_width`] wide, and its height fitted to the
/// text. `measure` gets the clamped note and returns the height of its text laid out at
/// [`content_width`]. The height is never less than one line (the font size).
pub fn fit(note: &NoteData, measure: impl FnOnce(&NoteData) -> f64) -> NoteData {
    let mut n = note.clone();
    n.font_size = clamp_font_size(n.font_size);
    let min_w = min_width(n.font_size);
    if !(n.size.x.is_finite() && n.size.x >= min_w) {
        n.size.x = min_w;
    }
    let text_h = measure(&n);
    let text_h = if text_h.is_finite() { text_h } else { 0.0 };
    n.size.y = text_h.max(n.font_size) + 2.0 * padding(n.font_size);
    n
}

/// Width and font size for a new note at camera `zoom`: it appears
/// [`NEW_NOTE_SCREEN_WIDTH`] pixels wide with the default font size on screen (as far as
/// the font size range allows).
pub fn new_note_geometry(zoom: f64) -> (f64, f64) {
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    // Whole numbers: the info bar shows integer sizes, and a fractional size would be
    // silently rounded (and recorded) by the first +/- click.
    let font = clamp_font_size((NoteData::DEFAULT_FONT_SIZE / zoom).round());
    let width = (NEW_NOTE_SCREEN_WIDTH / zoom).max(min_width(font));
    (width, font)
}

/// The font size `steps` entries along [`FONT_SIZE_STEPS`] from `current` (up if positive).
/// A size between two steps moves to the neighbouring step first. Clamped at the ends.
pub fn step_font_size(current: f64, steps: i32) -> f64 {
    const EPS: f64 = 1e-6;
    let current = clamp_font_size(current);
    let last = FONT_SIZE_STEPS.len() - 1;
    let n = steps.unsigned_abs() as usize;
    if steps > 0 {
        let first_above = FONT_SIZE_STEPS
            .iter()
            .position(|&s| s > current + EPS)
            .unwrap_or(last);
        FONT_SIZE_STEPS[(first_above + n - 1).min(last)]
    } else if steps < 0 {
        let first_below = FONT_SIZE_STEPS
            .iter()
            .rposition(|&s| s < current - EPS)
            .unwrap_or(0);
        FONT_SIZE_STEPS[first_below.saturating_sub(n - 1)]
    } else {
        current
    }
}

/// Toggle target for a style over several notes: on if any is off, else off.
/// `None` if there are no notes.
pub fn toggle_target(states: impl IntoIterator<Item = bool>) -> Option<bool> {
    let mut any = false;
    for on in states {
        if !on {
            return Some(true);
        }
        any = true;
    }
    any.then_some(false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn new_note_font_size_is_a_whole_number() {
        for zoom in [0.3, 0.77, 1.0, 1.37, 2.5] {
            let (_, font) = new_note_geometry(zoom);
            assert_eq!(font, font.round(), "zoom {zoom}");
        }
    }

    use super::*;
    use crate::geometry::Vec2;

    fn note(w: f64, h: f64, font: f64) -> NoteData {
        NoteData {
            text: "hello".into(),
            size: Vec2::new(w, h),
            font_size: font,
            bold: false,
            underline: false,
            font: None,
            italic: false,
        }
    }

    #[test]
    fn padding_scales_with_font_and_is_whole() {
        assert_eq!(padding(24.0), 10.0);
        assert_eq!(padding(4.0), 2.0);
        assert_eq!(padding(1.0), 1.0);
        assert_eq!(padding(37.3), 15.0);
    }

    #[test]
    fn fit_sets_height_from_measurement_plus_padding() {
        let n = fit(&note(200.0, 5.0, 24.0), |_| 90.0);
        assert_eq!(n.size, Vec2::new(200.0, 90.0 + 20.0));
    }

    #[test]
    fn fit_never_shrinks_below_one_line() {
        let n = fit(&note(200.0, 500.0, 24.0), |_| 3.0);
        assert_eq!(n.size.y, 24.0 + 20.0);
        let n = fit(&note(200.0, 500.0, 24.0), |_| f64::NAN);
        assert_eq!(n.size.y, 24.0 + 20.0);
    }

    #[test]
    fn fit_enforces_min_width_and_font_range_before_measuring() {
        let n = fit(&note(3.0, 10.0, 1000.0), |m| {
            assert_eq!(m.font_size, NoteData::MAX_FONT_SIZE);
            assert_eq!(m.size.x, min_width(NoteData::MAX_FONT_SIZE));
            assert!(content_width(m) >= NoteData::MAX_FONT_SIZE);
            10.0
        });
        assert!(n.is_valid());
        let n = fit(&note(f64::NAN, 10.0, 24.0), |_| 10.0);
        assert_eq!(n.size.x, min_width(24.0));
    }

    #[test]
    fn fit_keeps_text_and_style() {
        let mut src = note(200.0, 10.0, 24.0);
        src.bold = true;
        src.underline = true;
        let n = fit(&src, |_| 30.0);
        assert_eq!(
            (n.text.as_str(), n.bold, n.underline),
            ("hello", true, true)
        );
    }

    #[test]
    fn content_width_subtracts_padding() {
        assert_eq!(content_width(&note(200.0, 10.0, 24.0)), 180.0);
        assert_eq!(content_width(&note(5.0, 10.0, 24.0)), 1.0);
    }

    #[test]
    fn new_note_looks_the_same_on_screen_at_any_zoom() {
        assert_eq!(new_note_geometry(1.0), (240.0, 24.0));
        assert_eq!(new_note_geometry(2.0), (120.0, 12.0));
        assert_eq!(new_note_geometry(0.5), (480.0, 48.0));
        // Font clamped at extreme zoom; the box still fits it.
        let (w, f) = new_note_geometry(100.0);
        assert_eq!(f, NoteData::MIN_FONT_SIZE);
        assert!(w >= min_width(f));
        assert_eq!(new_note_geometry(0.0), (240.0, 24.0));
    }

    #[test]
    fn step_font_size_walks_the_ladder() {
        assert_eq!(step_font_size(24.0, 1), 28.0);
        assert_eq!(step_font_size(24.0, -1), 20.0);
        assert_eq!(step_font_size(24.0, 3), 36.0);
        assert_eq!(step_font_size(24.0, -2), 18.0);
        assert_eq!(step_font_size(24.0, 0), 24.0);
    }

    #[test]
    fn step_font_size_from_between_steps_goes_to_neighbour() {
        assert_eq!(step_font_size(37.3, 1), 40.0);
        assert_eq!(step_font_size(37.3, -1), 36.0);
        assert_eq!(step_font_size(37.3, 0), 37.3);
    }

    #[test]
    fn step_font_size_clamps_at_ends() {
        assert_eq!(step_font_size(512.0, 1), 512.0);
        assert_eq!(step_font_size(4.0, -1), 4.0);
        assert_eq!(step_font_size(24.0, 1000), 512.0);
        assert_eq!(step_font_size(24.0, -1000), 4.0);
        assert_eq!(step_font_size(9000.0, -1), 448.0);
    }

    #[test]
    fn clamp_font_size_handles_garbage() {
        assert_eq!(clamp_font_size(0.0), NoteData::MIN_FONT_SIZE);
        assert_eq!(clamp_font_size(f64::INFINITY), NoteData::MAX_FONT_SIZE);
        assert_eq!(clamp_font_size(f64::NAN), NoteData::DEFAULT_FONT_SIZE);
    }

    #[test]
    fn toggle_turns_on_if_any_off() {
        assert_eq!(toggle_target([true, false]), Some(true));
        assert_eq!(toggle_target([false, false]), Some(true));
        assert_eq!(toggle_target([true, true]), Some(false));
        assert_eq!(toggle_target([]), None);
    }
}
