//! The live UI palette: one place for the chrome's CSS and the canvas overlay colours.
//!
//! The palette (from `shaddowref_core::theme`) is held per UI thread and rebuilt only when
//! the configured accent changes; the stylesheet is `style.css` with the palette's
//! `@define-color` lines prepended, loaded into one display-wide provider.

use gtk::gdk;
use gtk4 as gtk;
use shaddowref_core::config::{Color, ThemeConfig};
use shaddowref_core::theme::Palette;
use std::cell::{Cell, OnceCell};

const STYLE_CSS: &str = include_str!("style.css");

thread_local! {
    static PALETTE: Cell<Option<Palette>> = const { Cell::new(None) };
    static PROVIDER: OnceCell<gtk::CssProvider> = const { OnceCell::new() };
}

/// The current palette (the default one before [`apply`] runs).
pub fn palette() -> Palette {
    PALETTE.with(|p| p.get()).unwrap_or_default()
}

pub fn rgba(c: Color) -> gdk::RGBA {
    gdk::RGBA::new(
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
        f32::from(c.a) / 255.0,
    )
}

/// The accent at `alpha` opacity, for canvas overlays (selection, handles, outlines).
pub fn accent(alpha: f32) -> gdk::RGBA {
    let mut c = rgba(palette().accent);
    c.set_alpha(alpha);
    c
}

/// The full stylesheet for `palette`.
pub fn stylesheet(palette: &Palette) -> String {
    format!("{}\n{STYLE_CSS}", palette.css_defines())
}

/// Use `theme`: rebuild the palette and reload the stylesheet if it changed. Cheap when
/// nothing changed (reloading a display-wide provider restyles every widget).
pub fn apply(theme: &ThemeConfig) {
    let palette = Palette::new(theme.accent);
    let unchanged = PALETTE.with(|p| p.replace(Some(palette))) == Some(palette);
    let provider = PROVIDER.with(|cell| {
        let mut fresh = false;
        let provider = cell
            .get_or_init(|| {
                fresh = true;
                let provider = gtk::CssProvider::new();
                if let Some(display) = gdk::Display::default() {
                    gtk::style_context_add_provider_for_display(
                        &display,
                        &provider,
                        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                    );
                }
                provider
            })
            .clone();
        (!unchanged || fresh).then_some(provider)
    });
    if let Some(provider) = provider {
        tracing::debug!("theme: accent {}", String::from(palette.accent));
        provider.load_from_string(&stylesheet(&palette));
    }
}

#[cfg(test)]
mod tests {
    /// Every colour in `style.css` comes from the palette (`@accent`, `@surface`, …), so one
    /// accent in the config re-themes the whole UI.
    #[test]
    fn style_css_has_no_literal_colours() {
        let css = include_str!("style.css");
        for (n, line) in css.lines().enumerate() {
            let code = line.split("/*").next().unwrap_or(line);
            let hex = code.split('#').skip(1).any(|rest| {
                let digits = rest.chars().take_while(|c| c.is_ascii_hexdigit()).count();
                matches!(digits, 3 | 4 | 6 | 8)
            });
            assert!(
                !hex && !code.contains("rgb(") && !code.contains("rgba("),
                "style.css:{}: literal colour: {line}",
                n + 1
            );
        }
    }
}
