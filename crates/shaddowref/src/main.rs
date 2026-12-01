mod canvas;
mod config;
mod document;
mod features;
mod import;
mod ipc_server;
mod recent;
mod ui_state;
mod window;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use shaddowref_core::config::DEFAULT_CONFIG_TOML;

pub const APP_ID: &str = "io.github.Shaddow024.Shaddowref";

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

    // `shaddowref --ipc '{"method":"info"}'`: one request to the running instance's socket.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--ipc") {
        return ipc_cli(args.get(i + 1));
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
        // Installed as data/icons/<APP_ID>.svg (see install.sh).
        gtk::Window::set_default_icon_name(APP_ID);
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
            ipc_server::start(app, &canvas);
            glib::spawn_future_local(async move {
                document::offer_recovery(&canvas).await;
            });
        }
    });

    // `shaddowref a.png b.jpg`, also forwarded to the running instance.
    app.connect_open(|app, files, _hint| {
        let window = window::present(app);
        let canvas = window.canvas();
        if window.created {
            ipc_server::start(app, &canvas);
        }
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

/// `shaddowref --ipc '<request>'`: send one request (JSON without `id`, e.g.
/// `{"method":"add_note","params":{"text":"hi"}}`) to the running instance and print the
/// result as pretty JSON. Errors go to stderr with exit code 1. Never starts a window.
fn ipc_cli(request: Option<&std::ffi::OsString>) -> glib::ExitCode {
    let fail = |msg: String| {
        eprintln!("shaddowref: {msg}");
        glib::ExitCode::FAILURE
    };
    let Some(json) = request.and_then(|r| r.to_str()) else {
        return fail(
            "usage: shaddowref --ipc '{\"method\":\"info\"}' (a request as JSON, without id)"
                .into(),
        );
    };
    let request = match shaddowref_ipc::parse_request_body(json) {
        Ok(r) => r,
        Err(e) => return fail(e.message),
    };
    let mut client = match shaddowref_ipc::Client::connect_default() {
        Ok(c) => c,
        Err(e) => return fail(e.to_string()),
    };
    match client.call(request) {
        Ok(response) => match serde_json::to_string_pretty(&response) {
            Ok(s) => {
                println!("{s}");
                glib::ExitCode::SUCCESS
            }
            Err(e) => fail(format!("could not print the response: {e}")),
        },
        Err(shaddowref_ipc::ClientError::Remote(e)) => {
            let code = serde_json::to_value(e.code)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("{:?}", e.code));
            fail(format!("{code}: {}", e.message))
        }
        Err(e) => fail(e.to_string()),
    }
}
