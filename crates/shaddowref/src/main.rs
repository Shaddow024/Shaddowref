mod canvas;
mod config;
mod document;
mod features;
mod import;
mod recent;
mod ui_state;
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
    if std::env::args_os().any(|a| a == "--print-default-config") {
        print!("{DEFAULT_CONFIG_TOML}");
        return glib::ExitCode::SUCCESS;
    }

    // Toggle click-through in the running instance (works while its window ignores the mouse).
    if std::env::args_os().skip(1).any(|a| a == "--click-through") {
        return toggle_click_through_remote();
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

    app.connect_startup(|app| {
        let toggle = gio::SimpleAction::new(features::click_through::ACTION_NAME, None);
        let weak = app.downgrade();
        toggle.connect_activate(move |_, _| {
            let canvas = weak.upgrade().and_then(|app| window::existing_canvas(&app));
            match canvas {
                Some(canvas) => features::click_through::toggle(&canvas),
                None => tracing::warn!("click-through: no window to toggle"),
            }
        });
        app.add_action(&toggle);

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
        let window = window::present(app);
        if window.created {
            let canvas = window.canvas();
            glib::spawn_future_local(async move {
                document::offer_recovery(&canvas).await;
            });
        }
    });

    // `shaddowref a.png b.jpg`, also forwarded to the running instance.
    app.connect_open(|app, files, _hint| {
        let window = window::present(app);
        let canvas = window.canvas();
        let (boards, images): (Vec<gio::File>, Vec<gio::File>) = files
            .iter()
            .cloned()
            .partition(|f| f.path().is_some_and(|p| document::is_board_file(&p)));
        if boards.len() > 1 {
            tracing::warn!("several boards given; opening only the first");
        }
        let board = boards.first().and_then(|f| f.path());
        document::spawn_handle_cli(&canvas, window.created, board, images);
    });

    app.run()
}

/// `shaddowref --click-through`: activate `app.toggle-click-through` in the running
/// instance over D-Bus. Never starts a window.
fn toggle_click_through_remote() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    if let Err(e) = app.register(None::<&gio::Cancellable>) {
        eprintln!("shaddowref: could not reach the session bus: {e}");
        return glib::ExitCode::FAILURE;
    }
    if !app.is_remote() {
        eprintln!("shaddowref: Shaddowref isn't running");
        return glib::ExitCode::FAILURE;
    }
    app.activate_action(features::click_through::ACTION_NAME, None);
    // The call is sent asynchronously; make sure it leaves before we exit.
    if let Some(conn) = app.dbus_connection()
        && let Err(e) = conn.flush_sync(None::<&gio::Cancellable>)
    {
        eprintln!("shaddowref: could not send the request: {e}");
        return glib::ExitCode::FAILURE;
    }
    glib::ExitCode::SUCCESS
}
