//! Control protocol for a running Shaddowref.
//!
//! **Transport:** a Unix socket at `$XDG_RUNTIME_DIR/shaddowref.sock` (user-only permissions),
//! one JSON object per line in each direction.
//!
//! **Request:** `{"id": 1, "method": "add_note", "params": {"text": "hi"}}`
//! (`params` may be omitted for methods without parameters).
//!
//! **Response:** `{"id": 1, "result": {"type": "added", "ids": [7]}}` or
//! `{"id": 1, "error": {"code": "not_found", "message": "…"}}`.
//!
//! Every change goes through the app's undo history, exactly like a mouse/keyboard edit.

use serde::{Deserialize, Serialize};
use shaddowref_core::board::{Item, ItemId};
use shaddowref_core::geometry::{Rect, Vec2};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

/// Bumped on incompatible protocol changes.
pub const PROTOCOL_VERSION: u32 = 1;
pub const SOCKET_NAME: &str = "shaddowref.sock";

/// `$XDG_RUNTIME_DIR/shaddowref.sock`. `None` without a (absolute) runtime dir: the socket
/// must live in a private, per-user directory.
pub fn socket_path(xdg_runtime_dir: Option<&OsStr>) -> Option<PathBuf> {
    let dir = PathBuf::from(xdg_runtime_dir?);
    dir.is_absolute().then(|| dir.join(SOCKET_NAME))
}

/// Environment variable overriding the socket path (absolute). Used by test runs so they
/// never talk to the user's own instance.
pub const SOCKET_ENV: &str = "SHADDOWREF_SOCKET";

/// The socket path: `override_path` (from [`SOCKET_ENV`]) if set — it must be absolute,
/// otherwise `None` (never silently fall back to the real socket) — else [`socket_path`].
pub fn resolve_socket_path(
    override_path: Option<&OsStr>,
    xdg_runtime_dir: Option<&OsStr>,
) -> Option<PathBuf> {
    match override_path {
        Some(p) => Some(PathBuf::from(p)).filter(|p| p.is_absolute()),
        None => socket_path(xdg_runtime_dir),
    }
}

/// The socket path for this process's environment ([`SOCKET_ENV`], else `$XDG_RUNTIME_DIR`).
pub fn default_socket_path() -> Option<PathBuf> {
    resolve_socket_path(
        std::env::var_os(SOCKET_ENV).as_deref(),
        std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
    )
}

/// Where an image comes from. JSON: `{"path": "/a.png"}`, `{"url": "https://…"}` or
/// `{"base64": "iVBOR…"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageSource {
    Path(PathBuf),
    Url(String),
    Base64(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "method",
    content = "params",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Request {
    /// Check the connection; returns `Pong`.
    Ping,
    /// Board file, dirty state, element counts, bounds, selection; returns `Info`.
    Info,
    /// All elements, bottom to top; returns `Items`.
    ListItems,
    /// Some elements by id; returns `Items` (unknown ids are an error).
    GetItems {
        ids: Vec<ItemId>,
    },
    /// Add an image centered on `at` (world coordinates; default: view center); returns `Added`.
    AddImage {
        source: ImageSource,
        #[serde(default)]
        at: Option<Vec2>,
        /// The image's file name (`ImageData::name`, a single path component). Default: the
        /// file name of `path`/`url`; none for base64.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Add a text note with its top-left at `at`; returns `Added`.
    AddNote {
        text: String,
        #[serde(default)]
        at: Option<Vec2>,
        #[serde(default)]
        font_size: Option<f64>,
        /// Text box width in world units (height fits the text).
        #[serde(default)]
        width: Option<f64>,
    },
    /// Add a frame: around the elements in `around` (with a margin) if given, else covering
    /// `rect`; returns `Added`.
    AddFrame {
        #[serde(default)]
        rect: Option<Rect>,
        #[serde(default)]
        around: Vec<ItemId>,
        #[serde(default)]
        title: String,
    },
    /// Add an arrow between two world points (head at `to`); returns `Added`.
    AddArrow {
        from: Vec2,
        to: Vec2,
    },
    /// Replace elements (matched by id) with new states, e.g. after editing the JSON from
    /// `ListItems`. Type, image asset and size can't change. Returns `Done`.
    UpdateItems {
        items: Vec<Item>,
    },
    MoveItems {
        ids: Vec<ItemId>,
        delta: Vec2,
    },
    DeleteItems {
        ids: Vec<ItemId>,
    },
    /// Returns `Selection`.
    GetSelection,
    SetSelection {
        ids: Vec<ItemId>,
    },
    /// Fit these elements (all if empty) into the window. (Old name: `frame_view`.)
    #[serde(alias = "frame_view")]
    View {
        #[serde(default)]
        ids: Vec<ItemId>,
    },
    /// Auto-arrange these elements (all if empty).
    Arrange {
        #[serde(default)]
        ids: Vec<ItemId>,
    },
    Undo,
    Redo,
    /// Save to `path`, or to the board's current file. Returns `Saved`.
    Save {
        #[serde(default)]
        path: Option<PathBuf>,
    },
    /// Open a board. Fails with `unsaved_changes` if the current board has unsaved changes,
    /// unless `discard_unsaved` is true.
    Open {
        path: PathBuf,
        #[serde(default)]
        discard_unsaved: bool,
    },
    /// Export these elements (all if empty) as a PNG file at native resolution.
    ExportPng {
        path: PathBuf,
        #[serde(default)]
        ids: Vec<ItemId>,
    },
    /// Render these elements (all if empty) to a PNG no larger than `max_size` px on its
    /// longer side (default 1600). Returns `Png`.
    Screenshot {
        #[serde(default)]
        ids: Vec<ItemId>,
        #[serde(default)]
        max_size: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardInfo {
    pub file: Option<PathBuf>,
    pub dirty: bool,
    pub images: usize,
    pub notes: usize,
    pub frames: usize,
    pub arrows: usize,
    /// World bounds of all elements.
    pub bounds: Option<Rect>,
    pub selection: Vec<ItemId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Pong {
        protocol: u32,
        app_version: String,
    },
    Info {
        info: BoardInfo,
    },
    Items {
        items: Vec<Item>,
    },
    Added {
        ids: Vec<ItemId>,
    },
    Selection {
        ids: Vec<ItemId>,
    },
    Saved {
        path: PathBuf,
    },
    /// A PNG image, base64-encoded. `world` is the board rectangle it shows (if known).
    Png {
        width: u32,
        height: u32,
        base64: String,
        #[serde(default)]
        world: Option<Rect>,
    },
    /// Success without data.
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The line wasn't valid JSON or not a known request.
    InvalidRequest,
    InvalidArgument,
    NotFound,
    UnsavedChanges,
    /// Another file operation (save/open dialog, …) is in progress.
    Busy,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Error)]
#[error("{code:?}: {message}")]
pub struct IpcError {
    pub code: ErrorCode,
    pub message: String,
}

impl IpcError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestEnvelope {
    pub id: u64,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Result(Response),
    Error(IpcError),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResponseEnvelope {
    pub id: u64,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// Parse one request line. On failure, returns the error response to send back
/// (with id 0 if the id couldn't be read).
// The error is the reply itself; it's built once per bad line, so its size doesn't matter.
#[allow(clippy::result_large_err)]
pub fn parse_request(line: &str) -> Result<RequestEnvelope, ResponseEnvelope> {
    let invalid = |id: u64, message: String| ResponseEnvelope {
        id,
        outcome: Outcome::Error(IpcError::new(ErrorCode::InvalidRequest, message)),
    };
    let value: serde_json::Value =
        serde_json::from_str(line).map_err(|e| invalid(0, format!("not JSON: {e}")))?;
    let id = value.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
    let first_error = match serde_json::from_value(value.clone()) {
        Ok(env) => return Ok(env),
        Err(e) => e,
    };
    // Be lenient about `params`: omitted for a method whose parameters are all optional,
    // or `{}` for a method without parameters.
    if let Some(obj) = value.as_object() {
        let mut retry = obj.clone();
        match retry.get("params") {
            None => {
                retry.insert("params".into(), serde_json::json!({}));
            }
            Some(p) if p.as_object().is_some_and(|o| o.is_empty()) => {
                retry.remove("params");
            }
            Some(_) => {}
        }
        if let Ok(env) = serde_json::from_value(serde_json::Value::Object(retry)) {
            return Ok(env);
        }
    }
    Err(invalid(id, format!("invalid request: {first_error}")))
}

/// Parse a request given without an `id` (e.g. from the command line), with the same
/// leniency as [`parse_request`].
pub fn parse_request_body(json: &str) -> Result<Request, IpcError> {
    let mut value: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| IpcError::new(ErrorCode::InvalidRequest, format!("not JSON: {e}")))?;
    let Some(obj) = value.as_object_mut() else {
        return Err(IpcError::new(
            ErrorCode::InvalidRequest,
            "expected a JSON object",
        ));
    };
    obj.insert("id".into(), 0.into());
    match parse_request(&value.to_string()) {
        Ok(env) => Ok(env.request),
        Err(ResponseEnvelope {
            outcome: Outcome::Error(e),
            ..
        }) => Err(e),
        Err(_) => Err(IpcError::new(ErrorCode::InvalidRequest, "invalid request")),
    }
}

/// Serialize a response as one line (with trailing newline).
pub fn response_line(resp: &ResponseEnvelope) -> String {
    let mut s = serde_json::to_string(resp).unwrap_or_else(|e| {
        format!(
            r#"{{"id":{},"error":{{"code":"failed","message":"serialization failed: {e}"}}}}"#,
            resp.id
        )
    });
    s.push('\n');
    s
}

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("Shaddowref isn't running (no socket at {0})")]
    NotRunning(PathBuf),
    #[error("no XDG_RUNTIME_DIR, can't locate the Shaddowref socket")]
    NoRuntimeDir,
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("{0}")]
    Remote(IpcError),
}

/// Blocking client for one connection.
pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

impl Client {
    /// Connect to the socket of the running instance (`$XDG_RUNTIME_DIR`).
    pub fn connect_default() -> Result<Client, ClientError> {
        let path = default_socket_path().ok_or(ClientError::NoRuntimeDir)?;
        Client::connect(&path)
    }

    pub fn connect(path: &Path) -> Result<Client, ClientError> {
        let stream = UnixStream::connect(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                ClientError::NotRunning(path.to_owned())
            }
            _ => ClientError::Io(e),
        })?;
        stream.set_read_timeout(Some(Duration::from_secs(120)))?;
        Ok(Client {
            reader: BufReader::new(stream.try_clone()?),
            writer: stream,
            next_id: 1,
        })
    }

    /// Send a request and wait for its response.
    pub fn call(&mut self, request: Request) -> Result<Response, ClientError> {
        let id = self.next_id;
        self.next_id += 1;
        let mut line = serde_json::to_string(&RequestEnvelope { id, request })
            .map_err(|e| ClientError::Protocol(e.to_string()))?;
        line.push('\n');
        self.writer.write_all(line.as_bytes())?;
        loop {
            let mut reply = String::new();
            if self.reader.read_line(&mut reply)? == 0 {
                return Err(ClientError::Protocol("connection closed".into()));
            }
            let env: ResponseEnvelope = serde_json::from_str(&reply)
                .map_err(|e| ClientError::Protocol(format!("bad response: {e}")))?;
            if env.id != id {
                continue; // a stale reply to an earlier, timed-out request
            }
            return match env.outcome {
                Outcome::Result(r) => Ok(r),
                Outcome::Error(e) => Err(ClientError::Remote(e)),
            };
        }
    }

    /// Change the read timeout (default 120 s; screenshots of big boards can take a while).
    pub fn set_timeout(&mut self, timeout: Duration) -> Result<(), ClientError> {
        self.reader.get_ref().set_read_timeout(Some(timeout))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
