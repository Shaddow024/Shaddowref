//! The UI palette: fixed neutral greys plus one configurable accent and colours derived
//! from it. Pure colour math (mixing, alpha, luminance, contrast) lives here so the app's
//! CSS and canvas drawing share one source of truth.

use crate::config::Color;

/// WCAG relative luminance of an (opaque) colour, 0 (black) to 1 (white).
pub fn relative_luminance(c: Color) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG contrast ratio between two opaque colours (1 to 21). Alpha is ignored.
pub fn contrast_ratio(a: Color, b: Color) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Linear blend of the RGB channels: `t = 0` is `a`, `t = 1` is `b`. Alpha comes from `a`.
pub fn mix(a: Color, b: Color, t: f64) -> Color {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * t).round() as u8;
    Color {
        r: ch(a.r, b.r),
        g: ch(a.g, b.g),
        b: ch(a.b, b.b),
        a: a.a,
    }
}

/// `c` with its alpha replaced (`alpha` in 0..=1).
pub fn with_alpha(c: Color, alpha: f64) -> Color {
    Color {
        a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        ..c
    }
}

const WHITE: Color = Color::rgb(0xff, 0xff, 0xff);
/// Dark text on light accents: near-black, not pure black.
const INK: Color = Color::rgb(0x12, 0x12, 0x14);

/// Text colour (near-black or white) that reads best on `background`.
pub fn readable_on(background: Color) -> Color {
    if contrast_ratio(INK, background) >= contrast_ratio(WHITE, background) {
        INK
    } else {
        WHITE
    }
}

/// `fg`, lightened (on dark `bg`) or darkened (on light `bg`) just enough to reach
/// `min_ratio` contrast against `bg`, if it can.
pub fn ensure_contrast(fg: Color, bg: Color, min_ratio: f64) -> Color {
    let target = if relative_luminance(bg) < 0.18 {
        WHITE
    } else {
        Color::rgb(0, 0, 0)
    };
    (0..=20)
        .map(|i| mix(fg, target, f64::from(i) * 0.05))
        .find(|c| contrast_ratio(*c, bg) >= min_ratio)
        .unwrap_or(target)
}

/// CSS `rgba(...)` / `#rrggbb` form of a colour.
pub fn css(c: Color) -> String {
    if c.a == 255 {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    } else {
        format!(
            "rgba({}, {}, {}, {:.3})",
            c.r,
            c.g,
            c.b,
            f64::from(c.a) / 255.0
        )
    }
}

/// The default accent: a calm blue. It was already the canvas selection colour, it reads on
/// the dark chrome, and it stays apart from the warm tones common in reference images and
/// from the default frame/arrow colours.
pub const DEFAULT_ACCENT: Color = Color::rgb(0x5a, 0x9a, 0xff);

/// Every colour the UI chrome and canvas overlays use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Menus, popovers, the help overlay.
    pub surface: Color,
    /// The info bar (a touch darker than menus).
    pub bar: Color,
    /// Key caps, chips, hovered buttons.
    pub raised: Color,
    /// Borders and separators.
    pub border: Color,
    pub text: Color,
    /// Titles and names.
    pub text_strong: Color,
    /// Secondary text.
    pub text_dim: Color,
    /// The configured accent, as is (canvas selection, handles, outlines).
    pub accent: Color,
    /// Accent used as text on `surface`/`bar` (lightened if needed to stay readable).
    pub accent_text: Color,
    /// Text on an opaque accent background.
    pub on_accent: Color,
    /// Accent tint for subtle fills (chips, key labels).
    pub accent_fill: Color,
    /// Stronger accent tint (active toggles, selected rows, text selection).
    pub accent_fill_strong: Color,
    /// Accent for borders and focus rings.
    pub accent_border: Color,
}

impl Palette {
    pub fn new(accent: Color) -> Palette {
        let accent = Color { a: 255, ..accent };
        let surface = Color::rgb(0x1c, 0x1c, 0x1e);
        Palette {
            surface,
            bar: Color::rgb(0x16, 0x16, 0x17),
            raised: Color::rgb(0x2a, 0x2a, 0x2d),
            border: Color::rgb(0x3a, 0x3a, 0x3d),
            text: Color::rgb(0xd8, 0xd8, 0xd8),
            text_strong: WHITE,
            text_dim: with_alpha(Color::rgb(0xd8, 0xd8, 0xd8), 0.55),
            accent,
            accent_text: ensure_contrast(accent, surface, 4.5),
            on_accent: readable_on(accent),
            accent_fill: with_alpha(accent, 0.16),
            accent_fill_strong: with_alpha(accent, 0.32),
            accent_border: with_alpha(accent, 0.6),
        }
    }

    /// GTK CSS `@define-color` lines for every palette entry (prepended to the stylesheet).
    pub fn css_defines(&self) -> String {
        let entries = [
            ("surface", self.surface),
            ("bar", self.bar),
            ("raised", self.raised),
            ("border", self.border),
            ("text", self.text),
            ("text_strong", self.text_strong),
            ("text_dim", self.text_dim),
            ("accent", self.accent),
            ("accent_text", self.accent_text),
            ("on_accent", self.on_accent),
            ("accent_fill", self.accent_fill),
            ("accent_fill_strong", self.accent_fill_strong),
            ("accent_border", self.accent_border),
        ];
        entries
            .iter()
            .map(|(name, c)| format!("@define-color {name} {};\n", css(*c)))
            .collect()
    }
}

impl Default for Palette {
    fn default() -> Self {
        Palette::new(DEFAULT_ACCENT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Color = Color::rgb(0, 0, 0);

    #[test]
    fn luminance_extremes() {
        assert_eq!(relative_luminance(BLACK), 0.0);
        assert!((relative_luminance(WHITE) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn contrast_is_symmetric_and_maxes_at_21() {
        assert!((contrast_ratio(BLACK, WHITE) - 21.0).abs() < 1e-9);
        assert_eq!(contrast_ratio(WHITE, BLACK), contrast_ratio(BLACK, WHITE));
        assert!((contrast_ratio(WHITE, WHITE) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn mix_endpoints_and_middle() {
        let a = Color::rgb(0, 100, 200);
        assert_eq!(mix(a, WHITE, 0.0), a);
        assert_eq!(mix(a, WHITE, 1.0), WHITE);
        assert_eq!(mix(BLACK, WHITE, 0.5), Color::rgb(128, 128, 128));
        assert_eq!(mix(a, WHITE, 7.0), WHITE, "t is clamped");
        let translucent = with_alpha(a, 0.5);
        assert_eq!(mix(translucent, WHITE, 0.5).a, translucent.a);
    }

    #[test]
    fn alpha_is_replaced_and_clamped() {
        assert_eq!(with_alpha(WHITE, 0.5).a, 128);
        assert_eq!(with_alpha(WHITE, 2.0).a, 255);
        assert_eq!(with_alpha(WHITE, -1.0).a, 0);
        assert_eq!(with_alpha(WHITE, 0.0).r, 255);
    }

    #[test]
    fn readable_text_on_accents() {
        assert_eq!(readable_on(Color::rgb(0xff, 0xe0, 0x60)), INK, "yellow");
        assert_eq!(readable_on(Color::rgb(0x20, 0x30, 0x90)), WHITE, "navy");
        assert_eq!(readable_on(DEFAULT_ACCENT), INK);
    }

    #[test]
    fn ensure_contrast_lightens_dark_accents_on_dark_surfaces() {
        let surface = Palette::default().surface;
        let navy = Color::rgb(0x20, 0x30, 0x90);
        let fixed = ensure_contrast(navy, surface, 4.5);
        assert!(contrast_ratio(fixed, surface) >= 4.5);
        assert!(relative_luminance(fixed) > relative_luminance(navy));
        // Already readable: unchanged.
        let amber = Color::rgb(0xe5, 0xb5, 0x67);
        assert_eq!(ensure_contrast(amber, surface, 4.5), amber);
        // On a light background it darkens instead.
        let pale = Color::rgb(0xff, 0xf0, 0xa0);
        let fixed = ensure_contrast(pale, WHITE, 4.5);
        assert!(contrast_ratio(fixed, WHITE) >= 4.5);
    }

    #[test]
    fn css_forms() {
        assert_eq!(css(Color::rgb(0xab, 0xcd, 0xef)), "#abcdef");
        assert_eq!(
            css(with_alpha(Color::rgb(1, 2, 3), 0.5)),
            "rgba(1, 2, 3, 0.502)"
        );
    }

    #[test]
    fn palette_derives_from_accent() {
        let accent = Color::rgb(0xe5, 0xb5, 0x67);
        let p = Palette::new(accent);
        assert_eq!(p.accent, accent);
        assert_eq!(
            (p.accent_fill.r, p.accent_fill.g, p.accent_fill.b),
            (0xe5, 0xb5, 0x67)
        );
        assert!(p.accent_fill.a < p.accent_fill_strong.a);
        assert!(p.accent_fill_strong.a < p.accent_border.a);
        assert!(contrast_ratio(p.accent_text, p.surface) >= 4.5);
        assert!(contrast_ratio(p.on_accent, p.accent) >= 4.5);
        // Neutrals don't depend on the accent.
        let q = Palette::new(Color::rgb(0x10, 0x80, 0x40));
        assert_eq!((p.surface, p.border, p.text), (q.surface, q.border, q.text));
    }

    #[test]
    fn palette_ignores_accent_alpha() {
        let p = Palette::new(with_alpha(DEFAULT_ACCENT, 0.2));
        assert_eq!(p.accent, DEFAULT_ACCENT);
    }

    #[test]
    fn css_defines_names_every_entry() {
        let defs = Palette::default().css_defines();
        for name in [
            "surface",
            "border",
            "text_dim",
            "accent",
            "accent_fill",
            "on_accent",
        ] {
            assert!(
                defs.contains(&format!("@define-color {name} ")),
                "{name} missing in {defs}"
            );
        }
        assert!(defs.contains("@define-color accent #5a9aff;"));
    }
}
