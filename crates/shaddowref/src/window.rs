//! The single chromeless main window. niri handles placement, floating and opacity.

use crate::canvas::CanvasWidget;
use crate::config;
use gtk::prelude::*;
use gtk4 as gtk;

/// Thin handle around the app window and its canvas.
pub struct MainWindow {
    window: gtk::ApplicationWindow,
}

impl MainWindow {
    pub fn canvas(&self) -> CanvasWidget {
        self.window
            .child()
            .and_downcast::<CanvasWidget>()
            .expect("main window child is the canvas")
    }
}

/// Return the existing main window, or create it.
pub fn present(app: &gtk::Application) -> MainWindow {
    if let Some(window) = app.active_window().and_downcast::<gtk::ApplicationWindow>() {
        window.present();
        return MainWindow { window };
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

    window.present();
    canvas.grab_focus();
    MainWindow { window }
}
