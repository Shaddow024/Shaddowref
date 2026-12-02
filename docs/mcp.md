# Shaddowref MCP server

`shaddowref-mcp` is an [MCP](https://modelcontextprotocol.io) server that lets AI assistants
(Claude Code, Claude Desktop, other MCP clients) look at and edit your board in a **running**
Shaddowref. It talks MCP over stdio and forwards each tool call to the app's control socket
(`$XDG_RUNTIME_DIR/shaddowref.sock`).

Every change an assistant makes goes through the app's undo history, like a manual edit, so
Ctrl+Z undoes it.

## Requirements

- Shaddowref is running.
- Its control socket is enabled in `~/.config/shaddowref/config.toml`:

  ```toml
  [ipc]
  enabled = true
  ```

If the app isn't running, tools answer "Shaddowref isn't running — start it first".

## Build

```sh
cargo build --release -p shaddowref-mcp
# binary: target/release/shaddowref-mcp
```

## Register

**Claude Code:**

```sh
claude mcp add shaddowref -- /path/to/Shaddowref/target/release/shaddowref-mcp
```

(Add `--scope user` to make it available in every project.)

**Generic MCP client config** (Claude Desktop's `claude_desktop_config.json`, `.mcp.json`, …):

```json
{
  "mcpServers": {
    "shaddowref": {
      "command": "/path/to/Shaddowref/target/release/shaddowref-mcp",
      "args": []
    }
  }
}
```

Logs go to stderr; set `RUST_LOG=shaddowref_mcp=debug` (or `rmcp=debug`) for more.

## Board model

- Elements have a numeric `id`, a `type` (`image`, `note`, `frame`, `arrow`) and a `position`:
  the top-left corner of the bounding box in **world coordinates** (x right, y down;
  1 world unit = 1 image pixel at 100% zoom).
- Elements are listed bottom to top; later ones draw on top.
- Images may carry `name` (the file name they were added from, e.g. `forest.jpg`) and
  `added` (when they were added to the board, Unix seconds UTC). Both are absent when unknown.

## Tools

| Tool | What it does |
|------|--------------|
| `board_info` | File, unsaved changes, counts per type, world bounds, selection |
| `list_elements` | All elements as JSON |
| `get_elements(ids)` | Some elements as JSON |
| `add_image(path \| url \| base64, x?, y?, name?)` | Add an image (exactly one source; centered on x/y or the view; `name` overrides the file name taken from `path`/`url`) |
| `add_note(text, x?, y?, font_size?, width?)` | Add a text note (top-left at x/y) |
| `add_frame(title?, around? \| x, y, width, height)` | Add a frame around elements or covering a rectangle |
| `add_arrow(from_x, from_y, to_x, to_y)` | Add an arrow (head at `to`) |
| `update_elements(elements)` | Replace elements with edited JSON (from `list_elements`) |
| `move_elements(ids, dx, dy)` | Move elements (a frame moves everything inside it) |
| `delete_elements(ids)` | Delete elements |
| `get_selection` | Ids selected in the app |
| `select(ids)` | Select elements (empty clears) |
| `view(ids?)` | Fit elements (or everything) into the window |
| `arrange(ids?)` | Auto-arrange elements (or everything) |
| `undo`, `redo` | Undo / redo the last change |
| `save_board(path?)` | Save as `.shref` (to the current file if no path) |
| `open_board(path, discard_unsaved?)` | Open a `.shref` board |
| `export_png(path, ids?)` | Export a PNG at native resolution |
| `screenshot(ids?, max_size?)` | Return a PNG of the board (default ≤ 1600 px) so the assistant can see it |

Paths must be absolute.

## Example prompts

- "Look at my Shaddowref board and tell me what's on it."
- "Add https://example.com/ref.jpg to the board next to the other photos."
- "Put a frame titled *Lighting* around all the night-time images."
- "Add a note under each image describing its color palette."
- "Arrange everything, then take a screenshot and check nothing overlaps."
- "Undo the last thing you did."

## Smoke test without a client

```sh
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"smoke","version":"0"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"board_info","arguments":{}}}' \
  | ./target/release/shaddowref-mcp
```

## Frames

Frames group elements like frames in Blender's node editor: an element's `frame` field (in
`list_elements` output) is the id of the frame it belongs to. `add_frame` with `around` makes those
elements members and fits the frame around them; moving a frame in the app moves its members;
`arrange` with only frame ids arranges each frame's members inside it. To change membership, set
`frame` (or remove it) with `update_elements`. Frames nest: a frame's `frame` can be another frame
(never itself or one of its own nested frames: that's rejected). `add_frame` `around` frames makes
the new frame their parent; `move_elements` on a frame moves everything inside it; deleting a frame
moves its members up to its parent frame.
