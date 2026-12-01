//! The single chromeless main window. niri handles placement, floating and opacity.

use crate::canvas::CanvasWidget;
use crate::config;
use crate::document;
use gtk::prelude::*;
use gtk4 as gtk;

/// Thin handle around the app window and its canvas.
pub struct MainWindow {
    window: gtk::ApplicationWindow,
    /// The window was created by this call (vs. an existing one re-presented).
    pub created: bool,
}

impl MainWindow {
    pub fn canvas(&self) -> CanvasWidget {
        self.window
            .child()
            .and_downcast::<CanvasWidget>()
            .expect("main window child is the canvas")
    }
}

/// The canvas of the existing main window, if there is one (doesn't create or present it).
pub fn existing_canvas(app: &gtk::Application) -> Option<CanvasWidget> {
    app.windows()
        .into_iter()
        .find_map(|w| w.downcast::<gtk::ApplicationWindow>().ok())
        .and_then(|w| w.child().and_downcast::<CanvasWidget>())
}

/// Return the existing main window, or create it.
pub fn present(app: &gtk::Application) -> MainWindow {
    if let Some(window) = app.active_window().and_downcast::<gtk::ApplicationWindow>() {
        window.present();
        return MainWindow {
            window,
            created: false,
        };
    }

    let canvas = CanvasWidget::new();
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Shaddowref")
        .default_width(1000)
        .default_height(700)
        .decorated(false)
        .child(&canvas)
        .build();

    config::install(&canvas);
    document::install_close_guard(&window, &canvas);
    document::install_autosave(&canvas);
    crate::features::click_through::install(window.upcast_ref());

    window.present();
    canvas.grab_focus();
    canvas.update_title();
    MainWindow {
        window,
        created: true,
    }
}
