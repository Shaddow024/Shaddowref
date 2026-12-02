//! The MCP server: one tool per IPC request, each forwarded to the running app.

use crate::args::*;
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData as McpError, ServerHandler, tool, tool_handler, tool_router};
use shaddowref_core::geometry::Rect;
use shaddowref_ipc::{Client, ClientError, Request, Response};
use std::path::PathBuf;

pub const INSTRUCTIONS: &str = "\
Controls a running Shaddowref, a PureRef-style reference-image board (an infinite canvas).

Board model: the board holds elements, each with a numeric `id`, a `type` (image, note, frame \
or arrow) and a `position` = the top-left corner of its bounding box in world coordinates \
(x right, y down; 1 world unit = 1 image pixel at 100% zoom). Elements are listed bottom to top \
(later ones are drawn on top). Frames are titled rectangles that group elements visually; \
arrows point from one world point to another.

Every change you make goes through the app's undo history, exactly like a manual edit, so the \
user can undo it (and so can you, with `undo`).

Suggested workflow: call `board_info` and `list_elements` to see what is there, `screenshot` to \
actually look at the board, then add or arrange elements (`add_image`, `add_note`, `add_frame`, \
`move_elements`, `arrange`, …) and take another screenshot to check the result. Use \
`view` to show the user what you changed. Save only when asked (`save_board`).";

/// Forwards tool calls to the Shaddowref IPC socket.
#[derive(Debug, Clone)]
pub struct ShaddowrefServer {
    /// Fixed socket path (tests); `None` = resolve `$XDG_RUNTIME_DIR/shaddowref.sock` per call.
    socket: Option<PathBuf>,
    tool_router: ToolRouter<Self>,
}

impl Default for ShaddowrefServer {
    fn default() -> Self {
        Self::new(None)
    }
}

/// A fresh connection: to `socket` if given, else to the default socket.
fn connect(socket: Option<PathBuf>) -> Result<Client, ClientError> {
    match socket {
        Some(path) => Client::connect(&path),
        None => Client::connect_default(),
    }
}

/// Run one request on a fresh connection (blocking).
pub fn call_blocking(socket: Option<PathBuf>, request: Request) -> Result<Response, ClientError> {
    connect(socket)?.call(request)
}

/// Text for a failed call, written for the model.
pub fn error_text(err: &ClientError) -> String {
    match err {
        ClientError::NotRunning(path) => format!(
            "Shaddowref isn't running — start it first (no socket at {}). The app also needs \
             `[ipc] enabled = true` in ~/.config/shaddowref/config.toml.",
            path.display()
        ),
        ClientError::NoRuntimeDir => {
            "XDG_RUNTIME_DIR isn't set, so the Shaddowref socket can't be found.".into()
        }
        ClientError::Remote(e) => {
            let code = serde_json::to_value(e.code)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("{:?}", e.code));
            format!("Shaddowref returned an error ({code}): {}", e.message)
        }
        other => format!("Talking to Shaddowref failed: {other}"),
    }
}

fn pretty(resp: &Response) -> String {
    serde_json::to_string_pretty(resp).unwrap_or_else(|e| format!("unprintable response: {e}"))
}

/// Turn an IPC outcome into a tool result. `bounds` is the world rectangle a screenshot shows.
pub fn render(result: Result<Response, ClientError>, bounds: Option<Rect>) -> CallToolResult {
    match result {
        Ok(Response::Png {
            width,
            height,
            base64,
            world,
        }) => {
            let mut text = format!("Screenshot: {width}×{height} px PNG.");
            // Prefer the exact rectangle the app reports (it includes margins); fall back to
            // the elements' bounds for older app versions.
            if let Some(b) = world.or(bounds) {
                text.push_str(&format!(
                    " It shows the world rectangle x {:.0}..{:.0}, y {:.0}..{:.0} \
                     (about {:.3} px per world unit).",
                    b.min.x,
                    b.max.x,
                    b.min.y,
                    b.max.y,
                    if b.width() > 0.0 {
                        f64::from(width) / b.width()
                    } else {
                        1.0
                    }
                ));
            }
            CallToolResult::success(vec![
                ContentBlock::image(base64, "image/png"),
                ContentBlock::text(text),
            ])
        }
        Ok(resp) => CallToolResult::success(vec![ContentBlock::text(pretty(&resp))]),
        Err(e) => CallToolResult::error(vec![ContentBlock::text(error_text(&e))]),
    }
}

fn invalid(msg: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(format!(
        "Invalid arguments: {msg}"
    ))])
}

/// World bounds of what a screenshot of `ids` (all if empty) shows. Best effort.
fn screenshot_bounds(client: &mut Client, ids: &[shaddowref_core::board::ItemId]) -> Option<Rect> {
    if ids.is_empty() {
        match client.call(Request::Info).ok()? {
            Response::Info { info } => info.bounds,
            _ => None,
        }
    } else {
        match client.call(Request::GetItems { ids: ids.to_vec() }).ok()? {
            Response::Items { items } => {
                items.iter().map(|i| i.bounds()).reduce(|a, b| a.union(&b))
            }
            _ => None,
        }
    }
}

impl ShaddowrefServer {
    pub fn new(socket: Option<PathBuf>) -> Self {
        Self {
            socket,
            tool_router: Self::tool_router(),
        }
    }

    /// Send `request` on a worker thread and render the outcome.
    pub async fn run(&self, request: Request) -> CallToolResult {
        let socket = self.socket.clone();
        match tokio::task::spawn_blocking(move || call_blocking(socket, request)).await {
            Ok(result) => render(result, None),
            Err(e) => {
                CallToolResult::error(vec![ContentBlock::text(format!("internal error: {e}"))])
            }
        }
    }

    async fn run_checked(&self, request: Result<Request, ArgError>) -> CallToolResult {
        match request {
            Ok(r) => self.run(r).await,
            Err(e) => invalid(e),
        }
    }

    pub async fn run_screenshot(&self, request: Request) -> CallToolResult {
        let socket = self.socket.clone();
        let ids = match &request {
            Request::Screenshot { ids, .. } => ids.clone(),
            _ => Vec::new(),
        };
        let work = move || {
            let mut client = connect(socket)?;
            let resp = client.call(request)?;
            let bounds = screenshot_bounds(&mut client, &ids);
            Ok::<_, ClientError>((resp, bounds))
        };
        match tokio::task::spawn_blocking(work).await {
            Ok(Ok((resp, bounds))) => render(Ok(resp), bounds),
            Ok(Err(e)) => render(Err(e), None),
            Err(e) => {
                CallToolResult::error(vec![ContentBlock::text(format!("internal error: {e}"))])
            }
        }
    }
}

#[tool_router]
impl ShaddowrefServer {
    #[tool(
        description = "Board overview: file, unsaved changes, element counts per type, world bounds of all elements, selected ids."
    )]
    async fn board_info(&self) -> Result<CallToolResult, McpError> {
        Ok(self.run(Request::Info).await)
    }

    #[tool(
        description = "List all elements (bottom to top) as JSON: id, type, position (top-left, world coords) and type-specific fields."
    )]
    async fn list_elements(&self) -> Result<CallToolResult, McpError> {
        Ok(self.run(Request::ListItems).await)
    }

    #[tool(description = "Get specific elements by id as JSON.")]
    async fn get_elements(
        &self,
        Parameters(a): Parameters<IdsArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(get_elements(&a)).await)
    }

    #[tool(
        description = "Add an image from exactly one of: absolute local `path`, http(s) `url`, or `base64` file bytes. Centered on (x, y) if given, else on the current view. `name` overrides the remembered file name (default: from `path`/`url`). Returns the new id."
    )]
    async fn add_image(
        &self,
        Parameters(a): Parameters<AddImageArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Add a text note with its top-left at (x, y) (default: near the view). Returns the new id."
    )]
    async fn add_note(
        &self,
        Parameters(a): Parameters<AddNoteArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Add a titled frame, either `around` some elements (with a margin) or covering the rectangle x/y/width/height. Returns the new id."
    )]
    async fn add_frame(
        &self,
        Parameters(a): Parameters<AddFrameArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Add an arrow from (from_x, from_y) to (to_x, to_y) in world coordinates, head at `to`. Returns the new id."
    )]
    async fn add_arrow(
        &self,
        Parameters(a): Parameters<AddArrowArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Replace elements with edited versions: pass full element objects from list_elements/get_elements with fields changed (e.g. note text, frame title, image look, position). Matched by id; type, image asset and size can't change."
    )]
    async fn update_elements(
        &self,
        Parameters(a): Parameters<UpdateElementsArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Move elements by (dx, dy) world units. A frame moves everything inside it."
    )]
    async fn move_elements(
        &self,
        Parameters(a): Parameters<MoveElementsArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Delete elements by id (undoable). Members of a deleted frame move up to its parent frame."
    )]
    async fn delete_elements(
        &self,
        Parameters(a): Parameters<IdsArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(delete_elements(&a)).await)
    }

    #[tool(description = "Get the ids of the elements the user has selected.")]
    async fn get_selection(&self) -> Result<CallToolResult, McpError> {
        Ok(self.run(Request::GetSelection).await)
    }

    #[tool(description = "Select these elements in the app (empty list clears the selection).")]
    async fn select(
        &self,
        Parameters(a): Parameters<OptionalIdsArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run(select(&a)).await)
    }

    #[tool(description = "Zoom/pan the app's view to fit these elements (all if omitted).")]
    async fn view(
        &self,
        Parameters(a): Parameters<OptionalIdsArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run(view(&a)).await)
    }

    #[tool(description = "Auto-arrange these elements (all if omitted) into a tidy packed layout.")]
    async fn arrange(
        &self,
        Parameters(a): Parameters<OptionalIdsArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run(arrange(&a)).await)
    }

    #[tool(description = "Undo the last change on the board.")]
    async fn undo(&self) -> Result<CallToolResult, McpError> {
        Ok(self.run(Request::Undo).await)
    }

    #[tool(description = "Redo the last undone change.")]
    async fn redo(&self) -> Result<CallToolResult, McpError> {
        Ok(self.run(Request::Redo).await)
    }

    #[tool(
        description = "Save the board as .shref to an absolute `path`, or to its current file if omitted."
    )]
    async fn save_board(
        &self,
        Parameters(a): Parameters<SaveBoardArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Open a .shref board (absolute path). Fails with unsaved_changes unless discard_unsaved is true — ask the user first."
    )]
    async fn open_board(
        &self,
        Parameters(a): Parameters<OpenBoardArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Export elements (all if omitted) to a PNG file at native resolution (absolute path)."
    )]
    async fn export_png(
        &self,
        Parameters(a): Parameters<ExportPngArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(self.run_checked(a.to_request()).await)
    }

    #[tool(
        description = "Render elements (all if omitted) to a PNG image and return it so you can look at the board. max_size limits the longer side (default 1600 px)."
    )]
    async fn screenshot(
        &self,
        Parameters(a): Parameters<ScreenshotArgs>,
    ) -> Result<CallToolResult, McpError> {
        Ok(match a.to_request() {
            Ok(r) => self.run_screenshot(r).await,
            Err(e) => invalid(e),
        })
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for ShaddowrefServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("shaddowref", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

#[cfg(test)]
mod tests;
