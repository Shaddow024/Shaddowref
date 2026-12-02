//! The IPC server (M5): lets scripts and the MCP bridge control the running app over
//! `$XDG_RUNTIME_DIR/shaddowref.sock` (protocol: `shaddowref_ipc`).
//!
//! Threading:
//! - A background thread binds the socket and accepts connections; each connection gets its
//!   own thread that reads request lines (capped at [`MAX_LINE_BYTES`]) and writes replies.
//! - Parsed requests go to the GTK main loop over an `async_channel`, together with a reply
//!   sender. One `glib::spawn_future_local` loop executes them **one at a time, in order**
//!   (slow parts such as downloads, decoding, saving and PNG encoding are awaited on worker
//!   threads, so the UI never blocks).
//! - Every board change goes through `CanvasWidget::apply_command`, so it's one undo step.

use crate::canvas::CanvasWidget;
use crate::{document, features, import, window};
use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use shaddowref_core::board::{
    Board, BoardError, Command, ElementType, Item, ItemId, ItemKind, NoteData,
};
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_ipc::{
    BoardInfo, ErrorCode, ImageSource, IpcError, Outcome, PROTOCOL_VERSION, Request, Response,
    ResponseEnvelope, parse_request, response_line,
};
use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Longest accepted request line (base64 images make big requests).
pub const MAX_LINE_BYTES: usize = 64 * 1024 * 1024;
/// Margin around the elements of a frame created with `around` (world units).
const FRAME_AROUND_MARGIN: f64 = 32.0;
/// Default width of a note added over IPC (world units).
const DEFAULT_NOTE_WIDTH: f64 = 280.0;
/// Default / largest `max_size` of a screenshot (pixels).
const SCREENSHOT_DEFAULT_PX: u32 = 1600;
const SCREENSHOT_MAX_PX: u32 = 4096;
/// A client that doesn't read its replies can't hold a connection thread forever.
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);

/// One request waiting for the main loop.
struct Job {
    request: Request,
    reply: mpsc::Sender<Outcome>,
}

/// The socket this process bound: removed on shutdown if it's still ours.
#[derive(Debug, Clone, PartialEq)]
struct OwnedSocket {
    path: PathBuf,
    dev: u64,
    ino: u64,
}

impl OwnedSocket {
    fn of(path: &Path) -> io::Result<OwnedSocket> {
        let m = std::fs::symlink_metadata(path)?;
        Ok(OwnedSocket {
            path: path.to_owned(),
            dev: m.dev(),
            ino: m.ino(),
        })
    }

    /// Remove the socket file unless something else has replaced it meanwhile.
    fn remove(&self) {
        match OwnedSocket::of(&self.path) {
            Ok(now) if now == *self => match std::fs::remove_file(&self.path) {
                Ok(()) => tracing::debug!("removed {}", self.path.display()),
                Err(e) => tracing::warn!("could not remove {}: {e}", self.path.display()),
            },
            Ok(_) => tracing::debug!("{} was replaced; leaving it", self.path.display()),
            Err(_) => {}
        }
    }
}

static STARTED: AtomicBool = AtomicBool::new(false);

/// Start the server for `app` (primary instance only; call once the main window exists).
/// Does nothing if IPC is disabled in the config or the server is already running.
pub fn start(app: &gtk::Application, canvas: &CanvasWidget) {
    if !canvas.config().ipc.enabled {
        tracing::info!("IPC server disabled in the config");
        return;
    }
    let Some(path) = shaddowref_ipc::default_socket_path() else {
        tracing::warn!(
            "no usable socket path (XDG_RUNTIME_DIR, or an absolute {}); not starting the IPC server",
            shaddowref_ipc::SOCKET_ENV
        );
        return;
    };
    // The socket gives full control over the board: only serve from a private directory.
    if let Some(dir) = path.parent()
        && let Err(e) = private_dir(dir)
    {
        tracing::warn!("not starting the IPC server: {e}");
        return;
    }
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }

    let (tx, rx) = async_channel::unbounded::<Job>();
    let weak = app.downgrade();
    glib::spawn_future_local(async move {
        while let Ok(job) = rx.recv().await {
            let Some(app) = weak.upgrade() else { break };
            let outcome = match execute(&app, job.request).await {
                Ok(r) => Outcome::Result(r),
                Err(e) => Outcome::Error(e),
            };
            // The client may have gone away; that's fine.
            let _ = job.reply.send(outcome);
        }
    });

    let owned: Arc<Mutex<Option<OwnedSocket>>> = Arc::default();
    let owned_for_shutdown = owned.clone();
    app.connect_shutdown(move |_| {
        if let Ok(guard) = owned_for_shutdown.lock()
            && let Some(sock) = guard.as_ref()
        {
            sock.remove();
        }
    });

    let spawned = std::thread::Builder::new()
        .name("ipc-accept".into())
        .spawn(move || {
            let listener = match claim_socket(&path) {
                Ok(Claim::Bound(l)) => l,
                Ok(Claim::Taken) => {
                    tracing::warn!(
                        "another process serves {}; not starting the IPC server",
                        path.display()
                    );
                    return;
                }
                Err(e) => {
                    tracing::error!("IPC server: could not bind {}: {e}", path.display());
                    return;
                }
            };
            match OwnedSocket::of(&path) {
                Ok(sock) => {
                    if let Ok(mut guard) = owned.lock() {
                        *guard = Some(sock);
                    }
                }
                Err(e) => tracing::warn!("IPC server: {}: {e}", path.display()),
            }
            tracing::info!("IPC server listening on {}", path.display());
            let dispatch = move |request: Request| dispatch_to_main(&tx, request);
            accept_loop(listener, Arc::new(dispatch), MAX_LINE_BYTES);
        });
    if let Err(e) = spawned {
        tracing::error!("IPC server: could not start its thread: {e}");
    }
}

/// Send a request to the main loop and wait for its outcome (connection thread).
fn dispatch_to_main(tx: &async_channel::Sender<Job>, request: Request) -> Outcome {
    let (reply, outcome) = mpsc::channel();
    if tx.send_blocking(Job { request, reply }).is_err() {
        return Outcome::Error(failed("the app is shutting down"));
    }
    outcome
        .recv()
        .unwrap_or_else(|_| Outcome::Error(failed("the app is shutting down")))
}

// ---- transport (GTK-free) ----

enum Claim {
    Bound(UnixListener),
    /// A live server already answers on the path.
    Taken,
}

/// Bind `path` (mode 0600). A leftover socket nobody answers on is replaced; a live one is
/// left alone. Anything that isn't a socket is never deleted.
fn claim_socket(path: &Path) -> io::Result<Claim> {
    let listener = match UnixListener::bind(path) {
        Ok(l) => l,
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
            if UnixStream::connect(path).is_ok() {
                return Ok(Claim::Taken);
            }
            let is_socket = std::fs::symlink_metadata(path)?.file_type().is_socket();
            if !is_socket {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "path exists and is not a socket",
                ));
            }
            tracing::info!("removing stale socket {}", path.display());
            std::fs::remove_file(path)?;
            UnixListener::bind(path)?
        }
        Err(e) => return Err(e),
    };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(Claim::Bound(listener))
}

type Dispatch = Arc<dyn Fn(Request) -> Outcome + Send + Sync>;

/// Accept connections forever, one thread each.
fn accept_loop(listener: UnixListener, dispatch: Dispatch, max_line: usize) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let dispatch = dispatch.clone();
                let spawned = std::thread::Builder::new()
                    .name("ipc-conn".into())
                    .spawn(move || serve_connection(stream, &*dispatch, max_line));
                if let Err(e) = spawned {
                    tracing::warn!("IPC server: could not start a connection thread: {e}");
                }
            }
            Err(e) => {
                tracing::warn!("IPC server: accept failed: {e}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// One request line, as read from a client.
#[derive(Debug, PartialEq)]
enum Line {
    Text(String),
    TooLong,
    NotUtf8,
}

/// Read up to the next `\n` (or EOF). A line longer than `max` bytes is consumed but
/// reported as [`Line::TooLong`] without being kept in memory. `None` at EOF.
fn read_line_capped<R: BufRead>(r: &mut R, max: usize) -> io::Result<Option<Line>> {
    let mut buf = Vec::new();
    let mut too_long = false;
    let mut read_any = false;
    loop {
        let chunk = match r.fill_buf() {
            Ok(c) => c,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if chunk.is_empty() {
            if !read_any {
                return Ok(None);
            }
            break;
        }
        read_any = true;
        let newline = chunk.iter().position(|&b| b == b'\n');
        let part = &chunk[..newline.unwrap_or(chunk.len())];
        if !too_long {
            if buf.len() + part.len() > max {
                too_long = true;
                buf = Vec::new();
            } else {
                buf.extend_from_slice(part);
            }
        }
        let consumed = newline.map_or(chunk.len(), |i| i + 1);
        r.consume(consumed);
        if newline.is_some() {
            break;
        }
    }
    if too_long {
        return Ok(Some(Line::TooLong));
    }
    Ok(Some(match String::from_utf8(buf) {
        Ok(s) => Line::Text(s),
        Err(_) => Line::NotUtf8,
    }))
}

/// Answer requests on one connection until the client disconnects.
fn serve_connection(
    stream: UnixStream,
    dispatch: &(dyn Fn(Request) -> Outcome + Send + Sync),
    max_line: usize,
) {
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let read_half = match stream.try_clone() {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("IPC server: {e}");
            return;
        }
    };
    let mut reader = BufReader::new(read_half);
    let mut writer = stream;
    let invalid = |message: String| ResponseEnvelope {
        id: 0,
        outcome: Outcome::Error(IpcError::new(ErrorCode::InvalidRequest, message)),
    };
    loop {
        let line = match read_line_capped(&mut reader, max_line) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(e) => {
                tracing::debug!("IPC connection read error: {e}");
                break;
            }
        };
        let response = match line {
            Line::TooLong => invalid(format!("request longer than {max_line} bytes")),
            Line::NotUtf8 => invalid("request is not valid UTF-8".into()),
            Line::Text(t) if t.trim().is_empty() => continue,
            Line::Text(t) => match parse_request(&t) {
                Ok(env) => {
                    tracing::debug!(id = env.id, request = ?short(&env.request), "IPC request");
                    ResponseEnvelope {
                        id: env.id,
                        outcome: dispatch(env.request),
                    }
                }
                Err(resp) => resp,
            },
        };
        if let Err(e) = writer.write_all(response_line(&response).as_bytes()) {
            tracing::debug!("IPC connection write error: {e}");
            break;
        }
    }
}

/// The request's method name for logs (without potentially huge params).
fn short(request: &Request) -> String {
    serde_json::to_value(request)
        .ok()
        .and_then(|v| v.get("method").and_then(|m| m.as_str()).map(str::to_owned))
        .unwrap_or_default()
}

// ---- errors and pure helpers ----

fn ipc_err(code: ErrorCode, message: impl Into<String>) -> IpcError {
    IpcError::new(code, message)
}

fn failed(message: impl Into<String>) -> IpcError {
    ipc_err(ErrorCode::Failed, message)
}

fn invalid(message: impl Into<String>) -> IpcError {
    ipc_err(ErrorCode::InvalidArgument, message)
}

fn board_error(e: BoardError) -> IpcError {
    match e {
        BoardError::UnknownId(id) => ipc_err(ErrorCode::NotFound, format!("no element {}", id.0)),
        other => invalid(other.to_string()),
    }
}

/// Counts per element type, bounds, selection, file and dirty state.
fn board_info(
    items: &[Item],
    selection: Vec<ItemId>,
    file: Option<PathBuf>,
    dirty: bool,
) -> BoardInfo {
    let count = |t: ElementType| items.iter().filter(|i| i.element_type() == t).count();
    BoardInfo {
        file,
        dirty,
        images: count(ElementType::Image),
        notes: count(ElementType::Note),
        frames: count(ElementType::Frame),
        arrows: count(ElementType::Arrow),
        bounds: items.iter().map(Item::bounds).reduce(|a, b| a.union(&b)),
        selection,
    }
}

/// The items with these ids, in the order asked for. Unknown ids are `not_found`.
fn find_items(items: &[Item], ids: &[ItemId]) -> Result<Vec<Item>, IpcError> {
    ids.iter()
        .map(|&id| {
            items
                .iter()
                .find(|i| i.id == id)
                .cloned()
                .ok_or_else(|| ipc_err(ErrorCode::NotFound, format!("no element {}", id.0)))
        })
        .collect()
}

/// The items with these ids in board (z) order, or all items if `ids` is empty.
fn targets(items: &[Item], ids: &[ItemId]) -> Result<Vec<Item>, IpcError> {
    if ids.is_empty() {
        return Ok(items.to_vec());
    }
    find_items(items, ids)?;
    Ok(items
        .iter()
        .filter(|i| ids.contains(&i.id))
        .cloned()
        .collect())
}

/// `ids` without duplicates (first occurrence kept), all of which must exist.
fn existing_ids(items: &[Item], ids: &[ItemId]) -> Result<Vec<ItemId>, IpcError> {
    find_items(items, ids)?;
    let mut seen = HashSet::new();
    Ok(ids.iter().copied().filter(|id| seen.insert(*id)).collect())
}

/// Whether `cmd` would apply to a board with `items`, without changing anything.
fn check_command(items: &[Item], cmd: &Command) -> Result<(), IpcError> {
    let mut board = Board::from_items(items.to_vec()).map_err(board_error)?;
    board.apply(cmd.clone()).map(|_| ()).map_err(board_error)
}

/// `update_items` as one command: replace the items, then (if memberships changed) put
/// every frame above its parent frame again. Fails like the replace would (e.g. a frame put
/// inside itself or one of its descendants).
fn update_command(items: &[Item], changed: Vec<Item>) -> Result<Command, IpcError> {
    let mut board = Board::from_items(items.to_vec()).map_err(board_error)?;
    let replace = Command::Replace(changed);
    board.apply(replace.clone()).map_err(board_error)?;
    Ok(
        match shaddowref_core::frames::order_frames_above_parents(&board) {
            Some(order) => Command::Batch(vec![replace, Command::Reorder(order)]),
            None => replace,
        },
    )
}

fn check_point(p: Vec2, what: &str) -> Result<Vec2, IpcError> {
    if p.x.is_finite() && p.y.is_finite() {
        Ok(p)
    } else {
        Err(invalid(format!("{what} must be finite")))
    }
}

/// The rectangle of a new frame: around `around` (plus a margin) if given, else `rect`.
fn frame_rect(items: &[Item], around: &[ItemId], rect: Option<Rect>) -> Result<Rect, IpcError> {
    if !around.is_empty() {
        let bounds = find_items(items, around)?
            .iter()
            .map(Item::bounds)
            .reduce(|a, b| a.union(&b))
            .ok_or_else(|| invalid("`around` is empty"))?;
        let m = Vec2::new(FRAME_AROUND_MARGIN, FRAME_AROUND_MARGIN);
        return Ok(Rect {
            min: bounds.min - m,
            max: bounds.max + m,
        });
    }
    let rect = rect.ok_or_else(|| invalid("add_frame needs `rect` or `around`"))?;
    let finite = [rect.min.x, rect.min.y, rect.max.x, rect.max.y]
        .iter()
        .all(|v| v.is_finite());
    if !finite || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Err(invalid("`rect` must be finite with min < max"));
    }
    Ok(rect)
}

/// A new note's data (height not fitted yet). Validates font size and width.
fn note_data(text: &str, font_size: Option<f64>, width: Option<f64>) -> Result<NoteData, IpcError> {
    let text = text.trim_end();
    if text.trim().is_empty() {
        return Err(invalid("note text is empty"));
    }
    let font_size = font_size.unwrap_or(NoteData::DEFAULT_FONT_SIZE);
    if !(NoteData::MIN_FONT_SIZE..=NoteData::MAX_FONT_SIZE).contains(&font_size) {
        return Err(invalid(format!(
            "font_size must be between {} and {}",
            NoteData::MIN_FONT_SIZE,
            NoteData::MAX_FONT_SIZE
        )));
    }
    let width = width.unwrap_or(DEFAULT_NOTE_WIDTH);
    if !(width.is_finite() && width > 0.0) {
        return Err(invalid("width must be a positive number"));
    }
    Ok(NoteData {
        text: text.to_owned(),
        size: Vec2::new(width, font_size),
        font_size,
        bold: false,
        underline: false,
        italic: false,
        font: None,
    })
}

/// Longest side of a screenshot in pixels: default 1600, at most 4096.
fn screenshot_max_px(max_size: Option<u32>) -> Result<u32, IpcError> {
    match max_size {
        Some(0) => Err(invalid("max_size must be at least 1")),
        Some(n) => Ok(n.min(SCREENSHOT_MAX_PX)),
        None => Ok(SCREENSHOT_DEFAULT_PX),
    }
}

fn absolute(path: PathBuf, what: &str) -> Result<PathBuf, IpcError> {
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(invalid(format!(
            "{what} must be an absolute path: {}",
            path.display()
        )))
    }
}

/// Requests that change the board (or save it): a note being edited is committed first.
fn commits_note_edit(request: &Request) -> bool {
    matches!(
        request,
        Request::AddImage { .. }
            | Request::AddNote { .. }
            | Request::AddFrame { .. }
            | Request::AddArrow { .. }
            | Request::UpdateItems { .. }
            | Request::MoveItems { .. }
            | Request::DeleteItems { .. }
            | Request::Arrange { .. }
            | Request::Undo
            | Request::Redo
            | Request::Save { .. }
            | Request::Open { .. }
    )
}

// ---- execution (main thread) ----

/// Apply `cmd` as one undo step, or explain why it can't be applied.
fn apply_checked(canvas: &CanvasWidget, cmd: Command) -> Result<(), IpcError> {
    check_command(&canvas.items(), &cmd)?;
    canvas.apply_command(cmd);
    Ok(())
}

fn view_center(canvas: &CanvasWidget) -> Vec2 {
    canvas.screen_to_world(canvas.viewport() / 2.0)
}

fn pong() -> Response {
    Response::Pong {
        protocol: PROTOCOL_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

/// `dir` must be owned by us and not accessible to anyone else (like a proper
/// `$XDG_RUNTIME_DIR`, mode 0700).
fn private_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // SAFETY: getuid has no preconditions and can't fail.
    let uid = unsafe { libc_getuid() };
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(format!(
            "{} is not a private directory (must be owned by uid {uid} with mode 0700)",
            dir.display()
        ));
    }
    Ok(())
}

unsafe extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}

/// Where `export_png` may write: a `.png` path that isn't the open board and doesn't
/// replace an existing non-PNG file.
fn export_target(mut path: PathBuf, board: Option<&Path>) -> Result<PathBuf, IpcError> {
    let is_png = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if !is_png {
        let mut name = path
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        name.push(".png");
        path.set_file_name(name);
    }
    if board.is_some_and(|b| b == path) {
        return Err(invalid("refusing to export over the open board file"));
    }
    if path.exists() && !starts_with_png_signature(&path) {
        return Err(invalid(format!(
            "{} exists and isn't a PNG; refusing to overwrite it",
            path.display()
        )));
    }
    Ok(path)
}

/// Whether the file at `path` starts with the PNG signature (reads 8 bytes).
fn starts_with_png_signature(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok_and(|()| head == *b"\x89PNG\r\n\x1a\n")
}

async fn execute(app: &gtk::Application, request: Request) -> Result<Response, IpcError> {
    // Ping works even without a window.
    if let Request::Ping = request {
        return Ok(pong());
    }
    let canvas = window::existing_canvas(app).ok_or_else(|| failed("no board window is open"))?;
    if commits_note_edit(&request) {
        features::finish_all_editing(&canvas);
    }
    match request {
        Request::Ping => Ok(pong()),
        Request::Info => Ok(Response::Info {
            info: board_info(
                &canvas.items(),
                canvas.selection(),
                canvas.file_path(),
                canvas.is_dirty(),
            ),
        }),
        Request::ListItems => Ok(Response::Items {
            items: canvas.items(),
        }),
        Request::GetItems { ids } => Ok(Response::Items {
            items: find_items(&canvas.items(), &ids)?,
        }),
        Request::AddImage { source, at, name } => add_image(&canvas, source, at, name).await,
        Request::AddNote {
            text,
            at,
            font_size,
            width,
        } => {
            let data = note_data(&text, font_size, width)?;
            let at = check_point(at.unwrap_or_else(|| view_center(&canvas)), "at")?;
            let id = canvas.alloc_item_id();
            let item = features::notes::fitted(&Item {
                id,
                position: at,
                frame: None,
                kind: ItemKind::Note(data),
            });
            apply_checked(&canvas, Command::AddItem(item))?;
            Ok(Response::Added { ids: vec![id] })
        }
        Request::AddFrame {
            rect,
            around,
            title,
        } => {
            let id = canvas.alloc_item_id();
            let cmd = if around.is_empty() {
                let rect = frame_rect(&canvas.items(), &around, rect)?;
                // Frames sit behind everything.
                Command::Insert(vec![(0, Item::frame(id, rect, title))])
            } else {
                // Fitted around the elements, which become its members.
                find_items(&canvas.items(), &around)?;
                let board = canvas.imp_board_snapshot();
                shaddowref_core::frames::create_around(&board, id, &around, &title)
                    .ok_or_else(|| invalid("`around` has no elements a frame can hold"))?
            };
            apply_checked(&canvas, cmd)?;
            Ok(Response::Added { ids: vec![id] })
        }
        Request::AddArrow { from, to } => {
            let from = check_point(from, "from")?;
            let to = check_point(to, "to")?;
            if from == to {
                return Err(invalid("an arrow needs two different points"));
            }
            let id = canvas.alloc_item_id();
            apply_checked(&canvas, Command::AddItem(Item::arrow(id, from, to)))?;
            Ok(Response::Added { ids: vec![id] })
        }
        Request::UpdateItems { items } => {
            // Validate as sent (e.g. an out-of-range font size is an error), then re-fit note
            // heights to their text like any note edit.
            check_command(&canvas.items(), &Command::Replace(items.clone()))?;
            let changed: Vec<Item> = items
                .iter()
                .map(features::notes::fitted)
                .filter(|new| canvas.item(new.id).as_ref() != Some(new))
                .collect();
            if !changed.is_empty() {
                apply_checked(&canvas, update_command(&canvas.items(), changed)?)?;
            }
            Ok(Response::Done)
        }
        Request::MoveItems { ids, delta } => {
            let delta = check_point(delta, "delta")?;
            let ids = existing_ids(&canvas.items(), &ids)?;
            if !ids.is_empty() && delta != Vec2::ZERO {
                // Like dragging: frames carry what's inside them; frames grow to fit.
                let board = canvas.imp_board_snapshot();
                let (moving, _) = shaddowref_core::shapes::drag_targets(&board, &ids);
                let members = shaddowref_core::frames::drag_roots(&board, &ids);
                let cmd = shaddowref_core::frames::commit_move(
                    &board,
                    &moving,
                    &members,
                    delta,
                    shaddowref_core::frames::Membership::Keep,
                    false,
                );
                if let Some(cmd) = cmd {
                    apply_checked(&canvas, cmd)?;
                }
            }
            Ok(Response::Done)
        }
        Request::DeleteItems { ids } => {
            let ids = existing_ids(&canvas.items(), &ids)?;
            if !ids.is_empty() {
                // Members of a deleted frame move up to its parent frame.
                let cmd = shaddowref_core::frames::remove(&canvas.imp_board_snapshot(), &ids);
                apply_checked(&canvas, cmd)?;
            }
            Ok(Response::Done)
        }
        Request::GetSelection => Ok(Response::Selection {
            ids: canvas.selection(),
        }),
        Request::SetSelection { ids } => {
            canvas.set_selection(existing_ids(&canvas.items(), &ids)?);
            Ok(Response::Done)
        }
        Request::View { ids } => {
            if ids.is_empty() {
                canvas.frame_all();
            } else {
                // The canvas frames its selection; borrow it for a moment.
                let ids = existing_ids(&canvas.items(), &ids)?;
                let selection = canvas.selection();
                canvas.set_selection(ids);
                canvas.frame_selection();
                canvas.set_selection(selection);
            }
            Ok(Response::Done)
        }
        Request::Arrange { ids } => {
            let all = canvas.items();
            let chosen = targets(&all, &ids)?;
            let aspect = features::arrange::view_aspect(&canvas);
            // Only frames given: arrange inside them.
            if let Some(cmd) =
                features::arrange::plan_frames(&canvas.imp_board_snapshot(), &ids, aspect)
            {
                if let Some(cmd) = cmd {
                    apply_checked(&canvas, cmd)?;
                }
                return Ok(Response::Done);
            }
            let targets =
                shaddowref_core::layout::arrange_candidates(&all, &chosen, ids.is_empty());
            let aspect = features::arrange::view_aspect(&canvas);
            if let Some(geoms) = features::arrange::plan(&targets, aspect) {
                apply_checked(&canvas, Command::SetGeometry(geoms))?;
            }
            Ok(Response::Done)
        }
        Request::Undo => {
            canvas.undo();
            Ok(Response::Done)
        }
        Request::Redo => {
            canvas.redo();
            Ok(Response::Done)
        }
        Request::Save { path } => {
            let path = match path {
                Some(p) => document::with_board_extension(absolute(p, "path")?),
                None => canvas
                    .file_path()
                    .ok_or_else(|| invalid("the board has no file yet; pass `path`"))?,
            };
            let _busy = canvas.try_busy().ok_or_else(busy)?;
            document::save_to(&canvas, path.clone())
                .await
                .map_err(|e| failed(format!("could not save {}: {e:#}", path.display())))?;
            Ok(Response::Saved { path })
        }
        Request::Open {
            path,
            discard_unsaved,
        } => {
            let path = absolute(path, "path")?;
            let _busy = canvas.try_busy().ok_or_else(busy)?;
            if canvas.is_dirty() && !discard_unsaved {
                return Err(ipc_err(
                    ErrorCode::UnsavedChanges,
                    "the board has unsaved changes (save first, or pass discard_unsaved: true)",
                ));
            }
            document::load_into(&canvas, path.clone(), false)
                .await
                .map_err(|e| failed(format!("could not open {}: {e:#}", path.display())))?;
            Ok(Response::Done)
        }
        Request::ExportPng { path, ids } => {
            let path = export_target(absolute(path, "path")?, canvas.file_path().as_deref())?;
            let items = targets(&canvas.items(), &ids)?;
            if items.is_empty() {
                return Err(invalid("the board is empty, nothing to export"));
            }
            features::export::write_png(&canvas, &items, path)
                .await
                .map_err(|e| failed(format!("{e:#}")))?;
            Ok(Response::Done)
        }
        Request::Screenshot { ids, max_size } => {
            let max_px = screenshot_max_px(max_size)?;
            let items = targets(&canvas.items(), &ids)?;
            if items.is_empty() {
                return Err(invalid("the board is empty, nothing to render"));
            }
            let (texture, frame) = features::export::render(&canvas, &items, f64::from(max_px))
                .map_err(|e| failed(format!("{e:#}")))?;
            let (width, height) = (texture.width() as u32, texture.height() as u32);
            let base64 = gio::spawn_blocking(move || {
                use base64::Engine as _;
                base64::engine::general_purpose::STANDARD.encode(texture.save_to_png_bytes())
            })
            .await
            .map_err(|_| failed("the encoder thread panicked"))?;
            Ok(Response::Png {
                width,
                height,
                base64,
                world: Some(frame.world),
            })
        }
    }
}

fn busy() -> IpcError {
    ipc_err(
        ErrorCode::Busy,
        "another file operation (save, open, dialog) is in progress",
    )
}

async fn add_image(
    canvas: &CanvasWidget,
    source: ImageSource,
    at: Option<Vec2>,
    name: Option<String>,
) -> Result<Response, IpcError> {
    let at = check_point(at.unwrap_or_else(|| view_center(canvas)), "at")?;
    if let Some(n) = name.as_deref()
        && !shaddowref_core::image_name::is_valid(n)
    {
        return Err(invalid(format!(
            "name must be a file name (not blank, no `/`, no control characters): {n:?}"
        )));
    }
    let source = match source {
        ImageSource::Path(p) => import::Source::Path(p),
        ImageSource::Url(u) => import::Source::Url(u),
        ImageSource::Base64(b) => import::Source::Base64(b),
    };
    let cfg = canvas.config().import;
    let generation = canvas.generation();
    let placeholder = canvas.add_placeholder(at);
    let loaded = import::load_source(source, &cfg).await;
    canvas.remove_placeholder(placeholder);
    let mut img = loaded.map_err(|e| match e {
        import::SourceError::Invalid(m) => invalid(m),
        import::SourceError::NotFound(m) => ipc_err(ErrorCode::NotFound, m),
        import::SourceError::Failed(e) => failed(format!("could not load the image: {e:#}")),
    })?;
    if name.is_some() {
        img.name = name;
    }
    // The canvas allocates the id; the new one is whatever wasn't there before.
    let before: HashSet<ItemId> = canvas.items().iter().map(|i| i.id).collect();
    canvas.add_images_at(std::slice::from_ref(&img), at, generation);
    let ids: Vec<ItemId> = canvas
        .items()
        .iter()
        .map(|i| i.id)
        .filter(|id| !before.contains(id))
        .collect();
    if ids.is_empty() {
        return Err(failed("the board was replaced while the image was loading"));
    }
    Ok(Response::Added { ids })
}

#[cfg(test)]
mod tests;
