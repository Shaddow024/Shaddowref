use super::*;
use std::os::unix::net::UnixListener;

#[test]
fn socket_path_needs_absolute_runtime_dir() {
    assert_eq!(
        socket_path(Some(OsStr::new("/run/user/1000"))),
        Some(PathBuf::from("/run/user/1000/shaddowref.sock"))
    );
    assert_eq!(socket_path(Some(OsStr::new("relative"))), None);
    assert_eq!(socket_path(Some(OsStr::new(""))), None);
    assert_eq!(socket_path(None), None);
}

#[test]
fn socket_override_wins_when_absolute() {
    let xdg = Some(OsStr::new("/run/user/1000"));
    assert_eq!(
        resolve_socket_path(Some(OsStr::new("/run/user/1000/shaddowref-test.sock")), xdg),
        Some(PathBuf::from("/run/user/1000/shaddowref-test.sock"))
    );
    assert_eq!(
        resolve_socket_path(Some(OsStr::new("relative.sock")), xdg),
        None,
        "a relative override is an error, not a silent fallback to the real socket"
    );
    assert_eq!(
        resolve_socket_path(None, xdg),
        Some(PathBuf::from("/run/user/1000/shaddowref.sock"))
    );
}

#[test]
fn request_wire_format() {
    let r: RequestEnvelope = serde_json::from_str(r#"{"id":1,"method":"ping"}"#).unwrap();
    assert_eq!(
        r,
        RequestEnvelope {
            id: 1,
            request: Request::Ping
        }
    );
    let r: RequestEnvelope =
        serde_json::from_str(r#"{"id":2,"method":"add_note","params":{"text":"hi"}}"#).unwrap();
    assert_eq!(
        r.request,
        Request::AddNote {
            text: "hi".into(),
            at: None,
            font_size: None,
            width: None
        }
    );
    let r: RequestEnvelope = serde_json::from_str(
        r#"{"id":3,"method":"add_image","params":{"source":{"url":"https://x/y.png"},"at":{"x":1.0,"y":2.0}}}"#,
    )
    .unwrap();
    assert_eq!(
        r.request,
        Request::AddImage {
            source: ImageSource::Url("https://x/y.png".into()),
            at: Some(Vec2::new(1.0, 2.0)),
            name: None,
        }
    );
    let r: RequestEnvelope = serde_json::from_str(
        r#"{"id":5,"method":"add_image","params":{"source":{"base64":"AAAA"},"name":"forest.jpg"}}"#,
    )
    .unwrap();
    assert_eq!(
        r.request,
        Request::AddImage {
            source: ImageSource::Base64("AAAA".into()),
            at: None,
            name: Some("forest.jpg".into()),
        }
    );
    let r: RequestEnvelope =
        serde_json::from_str(r#"{"id":4,"method":"screenshot","params":{}}"#).unwrap();
    assert_eq!(
        r.request,
        Request::Screenshot {
            ids: vec![],
            max_size: None
        }
    );
}

#[test]
fn params_may_be_omitted_when_all_optional() {
    for (json, expected) in [
        (
            r#"{"id":1,"method":"frame_view"}"#,
            Request::View { ids: vec![] },
        ),
        (
            r#"{"id":1,"method":"arrange"}"#,
            Request::Arrange { ids: vec![] },
        ),
        (r#"{"id":1,"method":"save"}"#, Request::Save { path: None }),
        (
            r#"{"id":1,"method":"screenshot"}"#,
            Request::Screenshot {
                ids: vec![],
                max_size: None,
            },
        ),
        (r#"{"id":1,"method":"ping","params":{}}"#, Request::Ping),
    ] {
        assert_eq!(
            parse_request(json).map(|e| e.request),
            Ok(expected),
            "{json}"
        );
    }
    assert_eq!(
        parse_request_body(r#"{"method":"frame_view"}"#),
        Ok(Request::View { ids: vec![] })
    );
    assert!(parse_request_body("[1]").is_err());
    // Required params are still required.
    assert!(parse_request(r#"{"id":1,"method":"add_note"}"#).is_err());
}

#[test]
fn unknown_params_are_rejected() {
    // A typo must not silently turn into "arrange everything" / "save to the current file".
    assert!(parse_request(r#"{"id":1,"method":"arrange","params":{"idz":[1]}}"#).is_err());
    assert!(parse_request(r#"{"id":1,"method":"save","params":{"pth":"/x.shref"}}"#).is_err());
    assert!(parse_request(r#"{"id":1,"method":"arrange","params":{"ids":[1]}}"#).is_ok());
}

#[test]
fn every_request_roundtrips() {
    let reqs = vec![
        Request::Ping,
        Request::Info,
        Request::ListItems,
        Request::GetItems {
            ids: vec![ItemId(1)],
        },
        Request::AddImage {
            source: ImageSource::Path("/a.png".into()),
            at: None,
            name: None,
        },
        Request::AddImage {
            source: ImageSource::Path("/a.png".into()),
            at: None,
            name: Some("forest.jpg".into()),
        },
        Request::AddImage {
            source: ImageSource::Base64("AAAA".into()),
            at: None,
            name: None,
        },
        Request::AddFrame {
            rect: None,
            around: vec![ItemId(2)],
            title: "T".into(),
        },
        Request::AddArrow {
            from: Vec2::ZERO,
            to: Vec2::new(1.0, 1.0),
        },
        Request::MoveItems {
            ids: vec![ItemId(1)],
            delta: Vec2::new(5.0, 0.0),
        },
        Request::DeleteItems {
            ids: vec![ItemId(1)],
        },
        Request::GetSelection,
        Request::SetSelection { ids: vec![] },
        Request::View { ids: vec![] },
        Request::Arrange { ids: vec![] },
        Request::Undo,
        Request::Redo,
        Request::Save { path: None },
        Request::Open {
            path: "/b.shref".into(),
            discard_unsaved: false,
        },
        Request::ExportPng {
            path: "/c.png".into(),
            ids: vec![],
        },
        Request::Screenshot {
            ids: vec![],
            max_size: Some(800),
        },
    ];
    for (i, request) in reqs.into_iter().enumerate() {
        let env = RequestEnvelope {
            id: i as u64,
            request,
        };
        let json = serde_json::to_string(&env).unwrap();
        let back: RequestEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(back, env, "{json}");
    }
}

#[test]
fn response_wire_format() {
    let ok = ResponseEnvelope {
        id: 7,
        outcome: Outcome::Result(Response::Added {
            ids: vec![ItemId(3)],
        }),
    };
    let v: serde_json::Value = serde_json::from_str(&response_line(&ok)).unwrap();
    assert_eq!(v["id"], 7);
    assert_eq!(v["result"]["type"], "added");
    assert_eq!(v["result"]["ids"][0], 3);
    let err = ResponseEnvelope {
        id: 8,
        outcome: Outcome::Error(IpcError::new(ErrorCode::NotFound, "no item 9")),
    };
    let line = response_line(&err);
    assert!(line.ends_with('\n') && !line.trim_end().contains('\n'));
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["error"]["code"], "not_found");
    let back: ResponseEnvelope = serde_json::from_str(&line).unwrap();
    assert_eq!(back, err);
}

#[test]
fn parse_request_errors_carry_the_id_when_possible() {
    assert_eq!(parse_request(r#"{"id":5,"method":"ping"}"#).unwrap().id, 5);
    let e = parse_request(r#"{"id":6,"method":"fly_to_moon"}"#).unwrap_err();
    assert_eq!(e.id, 6);
    assert!(matches!(&e.outcome, Outcome::Error(err) if err.code == ErrorCode::InvalidRequest));
    let e = parse_request("not json").unwrap_err();
    assert_eq!(e.id, 0);
    assert!(matches!(&e.outcome, Outcome::Error(err) if err.code == ErrorCode::InvalidRequest));
}

fn temp_socket(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shaddowref-ipc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("s.sock")
}

/// A tiny server answering each line with `answer(request)`.
fn serve(path: &Path, answer: fn(Request) -> Outcome) -> std::thread::JoinHandle<()> {
    let listener = UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 0 {
            let reply = match parse_request(&line) {
                Ok(env) => ResponseEnvelope {
                    id: env.id,
                    outcome: answer(env.request),
                },
                Err(e) => e,
            };
            writer.write_all(response_line(&reply).as_bytes()).unwrap();
            line.clear();
        }
    })
}

#[test]
fn client_round_trips_and_maps_remote_errors() {
    let path = temp_socket("client");
    let server = serve(&path, |req| match req {
        Request::Ping => Outcome::Result(Response::Pong {
            protocol: PROTOCOL_VERSION,
            app_version: "x".into(),
        }),
        _ => Outcome::Error(IpcError::new(ErrorCode::NotFound, "nope")),
    });
    let mut client = Client::connect(&path).unwrap();
    assert!(matches!(
        client.call(Request::Ping).unwrap(),
        Response::Pong {
            protocol: PROTOCOL_VERSION,
            ..
        }
    ));
    match client.call(Request::Undo) {
        Err(ClientError::Remote(e)) => assert_eq!(e.code, ErrorCode::NotFound),
        other => panic!("expected remote error, got {other:?}"),
    }
    // Several calls on one connection keep working.
    assert!(client.call(Request::Ping).is_ok());
    drop(client);
    server.join().unwrap();
}

#[test]
fn connecting_without_a_server_is_not_running() {
    let path = temp_socket("none");
    assert!(matches!(
        Client::connect(&path),
        Err(ClientError::NotRunning(_))
    ));
}
