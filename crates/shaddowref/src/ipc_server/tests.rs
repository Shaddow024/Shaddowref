use super::*;
use shaddowref_core::board::AssetId;
use shaddowref_ipc::Client;
use std::io::Cursor;
use std::sync::atomic::AtomicU64;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::from_origin_size(v(x, y), v(w, h))
}

fn sample_items() -> Vec<Item> {
    vec![
        Item::image(
            ItemId(1),
            AssetId::from_bytes(b"a"),
            v(0.0, 0.0),
            v(100.0, 50.0),
        ),
        Item::note(ItemId(2), v(200.0, 0.0), "hi", v(80.0, 40.0)),
        Item::frame(ItemId(3), rect(-50.0, -50.0, 400.0, 300.0), "F"),
        Item::arrow(ItemId(4), v(10.0, 10.0), v(60.0, 90.0)),
        Item::image(
            ItemId(5),
            AssetId::from_bytes(b"b"),
            v(0.0, 100.0),
            v(10.0, 10.0),
        ),
    ]
}

/// A fresh directory under the system temp dir (short, for socket path limits).
fn temp_dir() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "shref-ipc-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// ---- pure helpers ----

#[test]
fn board_info_counts_types_and_bounds() {
    let items = sample_items();
    let info = board_info(&items, vec![ItemId(2)], Some("/b.shref".into()), true);
    assert_eq!(
        (info.images, info.notes, info.frames, info.arrows),
        (2, 1, 1, 1)
    );
    assert_eq!(info.bounds, Some(rect(-50.0, -50.0, 400.0, 300.0)));
    assert_eq!(info.selection, vec![ItemId(2)]);
    assert!(info.dirty);
    assert_eq!(info.file, Some(PathBuf::from("/b.shref")));

    let empty = board_info(&[], vec![], None, false);
    assert_eq!(empty.bounds, None);
    assert_eq!(empty.images + empty.notes + empty.frames + empty.arrows, 0);
}

#[test]
fn find_items_keeps_request_order_and_reports_unknown_ids() {
    let items = sample_items();
    let found = find_items(&items, &[ItemId(5), ItemId(1)]).unwrap();
    assert_eq!(
        found.iter().map(|i| i.id).collect::<Vec<_>>(),
        [ItemId(5), ItemId(1)]
    );
    let err = find_items(&items, &[ItemId(1), ItemId(99)]).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert!(err.message.contains("99"));
}

#[test]
fn targets_are_in_board_order_or_everything() {
    let items = sample_items();
    let t = targets(&items, &[ItemId(5), ItemId(1)]).unwrap();
    assert_eq!(
        t.iter().map(|i| i.id).collect::<Vec<_>>(),
        [ItemId(1), ItemId(5)]
    );
    assert_eq!(targets(&items, &[]).unwrap().len(), items.len());
    assert_eq!(
        targets(&items, &[ItemId(42)]).unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[test]
fn existing_ids_dedupes() {
    let items = sample_items();
    assert_eq!(
        existing_ids(&items, &[ItemId(2), ItemId(1), ItemId(2)]).unwrap(),
        [ItemId(2), ItemId(1)]
    );
    assert!(existing_ids(&items, &[ItemId(7)]).is_err());
}

#[test]
fn frame_rect_around_items_adds_margin() {
    let items = sample_items();
    let r = frame_rect(&items, &[ItemId(1), ItemId(5)], None).unwrap();
    let m = FRAME_AROUND_MARGIN;
    assert_eq!(r, rect(-m, -m, 100.0 + 2.0 * m, 110.0 + 2.0 * m));
    // `around` wins over `rect`.
    let r2 = frame_rect(&items, &[ItemId(1)], Some(rect(0.0, 0.0, 1.0, 1.0))).unwrap();
    assert_eq!(r2, rect(-m, -m, 100.0 + 2.0 * m, 50.0 + 2.0 * m));
}

#[test]
fn frame_rect_validation() {
    let items = sample_items();
    assert_eq!(
        frame_rect(&items, &[], Some(rect(1.0, 2.0, 3.0, 4.0))).unwrap(),
        rect(1.0, 2.0, 3.0, 4.0)
    );
    let none = frame_rect(&items, &[], None).unwrap_err();
    assert_eq!(none.code, ErrorCode::InvalidArgument);
    let flat = Rect {
        min: v(0.0, 0.0),
        max: v(10.0, 0.0),
    };
    assert_eq!(
        frame_rect(&items, &[], Some(flat)).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
    let inverted = Rect {
        min: v(10.0, 10.0),
        max: v(0.0, 0.0),
    };
    assert!(frame_rect(&items, &[], Some(inverted)).is_err());
    assert_eq!(
        frame_rect(&items, &[ItemId(77)], None).unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[test]
fn note_data_defaults_and_validation() {
    let d = note_data("hello\n\n", None, None).unwrap();
    assert_eq!(d.text, "hello");
    assert_eq!(d.font_size, NoteData::DEFAULT_FONT_SIZE);
    assert_eq!(d.size.x, DEFAULT_NOTE_WIDTH);

    let d = note_data("x", Some(48.0), Some(500.0)).unwrap();
    assert_eq!((d.font_size, d.size.x), (48.0, 500.0));

    for bad in [0.0, 3.9, 513.0, f64::NAN, f64::INFINITY] {
        let e = note_data("x", Some(bad), None).unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidArgument, "{bad}");
    }
    for bad in [0.0, -5.0, f64::NAN] {
        assert!(note_data("x", None, Some(bad)).is_err(), "{bad}");
    }
    assert!(note_data("   \n", None, None).is_err());
}

#[test]
fn screenshot_size_defaults_and_caps() {
    assert_eq!(screenshot_max_px(None).unwrap(), 1600);
    assert_eq!(screenshot_max_px(Some(300)).unwrap(), 300);
    assert_eq!(screenshot_max_px(Some(100_000)).unwrap(), 4096);
    assert_eq!(
        screenshot_max_px(Some(0)).unwrap_err().code,
        ErrorCode::InvalidArgument
    );
}

#[test]
fn update_rejects_membership_cycles_and_keeps_frames_above_parents() {
    let frame = |id: u64, parent: Option<u64>| {
        let mut f = Item::frame(ItemId(id), rect(0.0, 0.0, 100.0, 100.0), "");
        f.frame = parent.map(ItemId);
        f
    };
    // 2 is below 1 in z-order; nesting 2 in 1 also raises it above 1.
    let items = vec![frame(2, None), frame(1, None)];
    let cmd = update_command(&items, vec![frame(2, Some(1))]).unwrap();
    let mut board = Board::from_items(items.clone()).unwrap();
    board.apply(cmd).unwrap();
    let order: Vec<u64> = board.items().iter().map(|i| i.id.0).collect();
    assert_eq!(order, vec![1, 2]);
    // 1 can't then join 2 (its own member), nor can a frame join itself.
    let nested = board.items().to_vec();
    for bad in [frame(1, Some(2)), frame(2, Some(2))] {
        assert_eq!(
            update_command(&nested, vec![bad]).unwrap_err().code,
            ErrorCode::InvalidArgument
        );
    }
}

#[test]
fn check_command_maps_board_errors() {
    let items = sample_items();
    let ok = Command::Move {
        ids: vec![ItemId(1)],
        delta: v(1.0, 1.0),
    };
    assert!(check_command(&items, &ok).is_ok());

    let unknown = Command::Remove(vec![ItemId(99)]);
    assert_eq!(
        check_command(&items, &unknown).unwrap_err().code,
        ErrorCode::NotFound
    );

    // A note can't become an image.
    let mut changed = items[0].clone();
    changed.id = ItemId(2);
    assert_eq!(
        check_command(&items, &Command::Replace(vec![changed]))
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );

    // Invalid font size.
    let mut note = items[1].clone();
    note.as_note_mut().unwrap().font_size = 1000.0;
    assert_eq!(
        check_command(&items, &Command::Replace(vec![note]))
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
}

#[test]
fn absolute_paths_only() {
    assert!(absolute("/a/b.shref".into(), "path").is_ok());
    assert_eq!(
        absolute("b.shref".into(), "path").unwrap_err().code,
        ErrorCode::InvalidArgument
    );
}

#[test]
fn only_changing_requests_commit_note_edits() {
    assert!(commits_note_edit(&Request::Undo));
    assert!(commits_note_edit(&Request::Save { path: None }));
    assert!(!commits_note_edit(&Request::Info));
    assert!(!commits_note_edit(&Request::Screenshot {
        ids: vec![],
        max_size: None
    }));
}

// ---- line reading ----

fn read_all(input: &[u8], max: usize) -> Vec<Line> {
    // A tiny buffer exercises lines that span several reads.
    let mut r = BufReader::with_capacity(3, Cursor::new(input.to_vec()));
    let mut out = Vec::new();
    while let Some(line) = read_line_capped(&mut r, max).unwrap() {
        out.push(line);
    }
    out
}

#[test]
fn reads_lines_across_buffer_boundaries() {
    assert_eq!(
        read_all(b"hello\nworld\nlast", 100),
        [
            Line::Text("hello".into()),
            Line::Text("world".into()),
            Line::Text("last".into())
        ]
    );
    assert_eq!(read_all(b"", 100), []);
    assert_eq!(read_all(b"\n", 100), [Line::Text(String::new())]);
}

#[test]
fn oversized_lines_are_skipped_and_reading_continues() {
    assert_eq!(
        read_all(b"0123456789\nok\n", 5),
        [Line::TooLong, Line::Text("ok".into())]
    );
    assert_eq!(read_all(b"12345\n", 5), [Line::Text("12345".into())]);
}

#[test]
fn invalid_utf8_is_reported() {
    assert_eq!(
        read_all(b"\xff\xfe\nok\n", 100),
        [Line::NotUtf8, Line::Text("ok".into())]
    );
}

// ---- socket ----

#[test]
fn claim_socket_binds_private_and_replaces_stale_sockets() {
    let dir = temp_dir();
    let path = dir.join("s.sock");

    let Claim::Bound(first) = claim_socket(&path).unwrap() else {
        panic!("expected to bind a fresh path");
    };
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    // Someone listens: leave it alone.
    assert!(matches!(claim_socket(&path).unwrap(), Claim::Taken));

    // The listener is gone but its file remains: stale, replace it.
    drop(first);
    assert!(path.exists());
    assert!(matches!(claim_socket(&path).unwrap(), Claim::Bound(_)));

    // Never delete a regular file.
    let file = dir.join("not-a-socket");
    std::fs::write(&file, b"keep me").unwrap();
    assert!(claim_socket(&file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"keep me");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn owned_socket_is_removed_only_if_unchanged() {
    let dir = temp_dir();
    let path = dir.join("s.sock");
    let Claim::Bound(_l) = claim_socket(&path).unwrap() else {
        panic!()
    };
    let owned = OwnedSocket::of(&path).unwrap();
    // Replaced by another server meanwhile: keep it.
    std::fs::remove_file(&path).unwrap();
    let _other = UnixListener::bind(&path).unwrap();
    owned.remove();
    assert!(path.exists());
    OwnedSocket::of(&path).unwrap().remove();
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Serve on a temp socket with a fake dispatcher; returns the socket path.
fn fake_server(max_line: usize) -> (PathBuf, PathBuf) {
    let dir = temp_dir();
    let path = dir.join("s.sock");
    let Claim::Bound(listener) = claim_socket(&path).unwrap() else {
        panic!()
    };
    let dispatch: Dispatch = Arc::new(|req: Request| match req {
        Request::Ping => Outcome::Result(Response::Pong {
            protocol: PROTOCOL_VERSION,
            app_version: "test".into(),
        }),
        Request::GetItems { ids } => Outcome::Error(IpcError::new(
            ErrorCode::NotFound,
            format!("no element {}", ids.first().map_or(0, |i| i.0)),
        )),
        _ => Outcome::Result(Response::Done),
    });
    std::thread::spawn(move || accept_loop(listener, dispatch, max_line));
    (dir, path)
}

#[test]
fn client_roundtrip_over_a_real_socket() {
    let (dir, path) = fake_server(MAX_LINE_BYTES);
    let mut client = Client::connect(&path).unwrap();
    assert!(matches!(
        client.call(Request::Ping).unwrap(),
        Response::Pong { .. }
    ));
    match client.call(Request::GetItems {
        ids: vec![ItemId(9)],
    }) {
        Err(shaddowref_ipc::ClientError::Remote(e)) => {
            assert_eq!(e.code, ErrorCode::NotFound);
            assert_eq!(e.message, "no element 9");
        }
        other => panic!("unexpected {other:?}"),
    }
    // A second client works concurrently.
    let mut other = Client::connect(&path).unwrap();
    assert_eq!(other.call(Request::Undo).unwrap(), Response::Done);
    assert_eq!(client.call(Request::Redo).unwrap(), Response::Done);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_lines_get_errors_and_the_connection_survives() {
    let (dir, path) = fake_server(64);
    let stream = UnixStream::connect(&path).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let long = format!(
        "{{\"id\":5,\"method\":\"ping\",\"x\":\"{}\"}}",
        "a".repeat(100)
    );
    let input = format!(
        "not json\n\n{{\"id\":3,\"method\":\"nope\"}}\n{long}\n{{\"id\":7,\"method\":\"ping\"}}\n{{\"id\":8,\"method\":\"undo\"}}\n"
    );
    writer.write_all(input.as_bytes()).unwrap();
    let mut replies = Vec::new();
    for _ in 0..5 {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let env: ResponseEnvelope = serde_json::from_str(&line).unwrap();
        replies.push(env);
    }
    let code = |r: &ResponseEnvelope| match &r.outcome {
        Outcome::Error(e) => Some(e.code),
        Outcome::Result(_) => None,
    };
    // Garbage: id 0. Unknown method: its id. Too long: id 0. Then normal replies, in order.
    assert_eq!(
        (replies[0].id, code(&replies[0])),
        (0, Some(ErrorCode::InvalidRequest))
    );
    assert_eq!(
        (replies[1].id, code(&replies[1])),
        (3, Some(ErrorCode::InvalidRequest))
    );
    assert_eq!(
        (replies[2].id, code(&replies[2])),
        (0, Some(ErrorCode::InvalidRequest))
    );
    assert_eq!((replies[3].id, code(&replies[3])), (7, None));
    assert_eq!((replies[4].id, code(&replies[4])), (8, None));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn client_disconnect_mid_request_is_harmless() {
    let (dir, path) = fake_server(MAX_LINE_BYTES);
    {
        let mut s = UnixStream::connect(&path).unwrap();
        s.write_all(b"{\"id\":1,\"method\":\"ping\"}\n{\"id\":2,")
            .unwrap();
    } // dropped with a partial line
    let mut client = Client::connect(&path).unwrap();
    assert!(matches!(
        client.call(Request::Ping).unwrap(),
        Response::Pong { .. }
    ));
    let _ = std::fs::remove_dir_all(&dir);
}
