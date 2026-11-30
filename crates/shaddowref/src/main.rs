mod canvas;
mod config;
mod import;
mod window;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use shaddowref_core::config::DEFAULT_CONFIG_TOML;

pub const APP_ID: &str = "io.github.shaddowref";

fn main() -> glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "shaddowref=info".into()),
        )
        .init();

    // Handled before GTK so it works without a display.
    if std::env::args().any(|a| a == "--print-default-config") {
        print!("{DEFAULT_CONFIG_TOML}");
        return glib::ExitCode::SUCCESS;
    }

    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    // Dev/testing: run a separate process instead of forwarding to a running instance.
    if std::env::var_os("SHADDOWREF_NON_UNIQUE").is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE;
    }
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(flags)
        .build();

    app.connect_startup(|_| {
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("style.css"));
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
    });

    app.connect_activate(|app| {
        window::present(app);
    });

    // `shaddowref a.png b.jpg`, also forwarded to the running instance.
    app.connect_open(|app, files, _hint| {
        let window = window::present(app);
        import::load_files(&window.canvas(), files.to_vec());
    });

    app.run()
}
