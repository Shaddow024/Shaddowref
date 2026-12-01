use super::*;
use shaddowref_core::board::ItemId;
use shaddowref_core::geometry::Vec2;
use shaddowref_ipc::{
    BoardInfo, ErrorCode, IpcError, Outcome, ResponseEnvelope, parse_request, response_line,
};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// A fake app: answers every connection on `path` with `answer`, recording the requests.
fn fake_app(
    path: &Path,
    answer: impl Fn(&Request) -> Outcome + Send + 'static,
) -> Arc<Mutex<Vec<Request>>> {
    let listener = UnixListener::bind(path).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let reply = match parse_request(&line) {
                    Ok(env) => {
                        log.lock().unwrap().push(env.request.clone());
                        ResponseEnvelope {
                            id: env.id,
                            outcome: answer(&env.request),
                        }
                    }
                    Err(e) => e,
                };
                if writer.write_all(response_line(&reply).as_bytes()).is_err() {
                    break;
                }
                line.clear();
            }
        }
    });
    seen
}

fn text_of(r: &CallToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn registers_every_tool_and_instructions() {
    let server = ShaddowrefServer::default();
    let mut names: Vec<String> = server
        .tool_router
        .list_all()
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    names.sort();
    let mut expected = vec![
        "board_info",
        "list_elements",
        "get_elements",
        "add_image",
        "add_note",
        "add_frame",
        "add_arrow",
        "update_elements",
        "move_elements",
        "delete_elements",
        "get_selection",
        "select",
        "frame_view",
        "arrange",
        "undo",
        "redo",
        "save_board",
        "open_board",
        "export_png",
        "screenshot",
    ];
    expected.sort();
    assert_eq!(names, expected);

    let info = server.get_info();
    assert_eq!(info.server_info.name, "shaddowref");
    assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
    assert!(info.instructions.unwrap().contains("world coordinates"));
}

#[tokio::test]
async fn add_note_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("shaddowref.sock");
    let seen = fake_app(&sock, |_| {
        Outcome::Result(Response::Added {
            ids: vec![ItemId(7)],
        })
    });
    let server = ShaddowrefServer::new(Some(sock));
    let result = server
        .add_note(Parameters(AddNoteArgs {
            text: "Palette ideas".into(),
            x: Some(10.0),
            y: Some(20.0),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(false));
    let text = text_of(&result);
    assert!(text.contains("\"added\"") && text.contains('7'), "{text}");
    assert_eq!(
        *seen.lock().unwrap(),
        vec![Request::AddNote {
            text: "Palette ideas".into(),
            at: Some(Vec2::new(10.0, 20.0)),
            font_size: None,
            width: None
        }]
    );
}

#[tokio::test]
async fn invalid_args_never_reach_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("shaddowref.sock");
    let seen = fake_app(&sock, |_| Outcome::Result(Response::Done));
    let server = ShaddowrefServer::new(Some(sock));
    let result = server
        .add_image(Parameters(AddImageArgs::default()))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("exactly one image source"));
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn remote_errors_become_tool_errors() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("shaddowref.sock");
    fake_app(&sock, |_| {
        Outcome::Error(IpcError::new(ErrorCode::NotFound, "no element 9"))
    });
    let server = ShaddowrefServer::new(Some(sock));
    let result = server
        .delete_elements(Parameters(IdsArgs { ids: vec![9] }))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(true));
    let text = text_of(&result);
    assert!(
        text.contains("not_found") && text.contains("no element 9"),
        "{text}"
    );
}

#[tokio::test]
async fn not_running_is_explained() {
    let dir = tempfile::tempdir().unwrap();
    let server = ShaddowrefServer::new(Some(dir.path().join("missing.sock")));
    let result = server.board_info().await.unwrap();
    assert_eq!(result.is_error, Some(true));
    assert!(text_of(&result).contains("isn't running — start it first"));
}

#[tokio::test]
async fn screenshot_returns_image_and_bounds() {
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("shaddowref.sock");
    let seen = fake_app(&sock, |req| match req {
        Request::Screenshot { .. } => Outcome::Result(Response::Png {
            width: 200,
            height: 100,
            base64: "iVBORw0KGgo=".into(),
            world: None, // older app: the MCP server falls back to the elements' bounds
        }),
        Request::Info => Outcome::Result(Response::Info {
            info: BoardInfo {
                file: None,
                dirty: false,
                images: 1,
                notes: 0,
                frames: 0,
                arrows: 0,
                bounds: Some(Rect::from_origin_size(
                    Vec2::new(0.0, 0.0),
                    Vec2::new(400.0, 200.0),
                )),
                selection: vec![],
            },
        }),
        _ => Outcome::Error(IpcError::new(ErrorCode::InvalidRequest, "unexpected")),
    });
    let server = ShaddowrefServer::new(Some(sock));
    let result = server
        .screenshot(Parameters(ScreenshotArgs {
            ids: vec![],
            max_size: Some(200),
        }))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(false));
    let image = result.content[0].as_image().expect("image content");
    assert_eq!(image.mime_type, "image/png");
    assert_eq!(image.data, "iVBORw0KGgo=");
    let text = text_of(&result);
    assert!(text.contains("200×100 px"), "{text}");
    assert!(text.contains("x 0..400, y 0..200"), "{text}");
    assert_eq!(
        seen.lock().unwrap()[0],
        Request::Screenshot {
            ids: vec![],
            max_size: Some(200)
        }
    );
}

#[test]
fn screenshot_text_prefers_the_world_rect_reported_by_the_app() {
    let resp = Response::Png {
        width: 230,
        height: 120,
        base64: "iVBORw0KGgo=".into(),
        world: Some(Rect::from_origin_size(
            Vec2::new(-20.0, -20.0),
            Vec2::new(460.0, 240.0),
        )),
    };
    let bounds = Some(Rect::from_origin_size(Vec2::ZERO, Vec2::new(400.0, 200.0)));
    let result = super::render(Ok(resp), bounds);
    let text = text_of(&result);
    assert!(text.contains("x -20..440, y -20..220"), "{text}");
}
