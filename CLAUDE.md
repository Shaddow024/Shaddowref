# Shaddowref

A PureRef-style reference-image board: an infinite, chromeless canvas you drop images onto, arrange, and save.
Rust + GTK4 (gtk4-rs). Built for the **niri** Wayland compositor. Spelled "Shaddowref" (double d) on purpose.
App-id: `io.github.Shaddow024.Shaddowref`.

## Scope rules

- **No window management features.** No always-on-top, frameless dragging, or window pinning. niri window rules handle that (see `data/niri-example.kdl`).
- **No libadwaita.** Use plain GTK4. Build toasts and dialogs from `gtk::Overlay`/`gtk::Revealer`/`gtk::AlertDialog`.
- Wayland first. Don't add X11-specific code paths.

## Architecture (Cargo workspace)

```
crates/
  shaddowref-core/   pure Rust, NO gtk deps: model, Command, history, camera math, .shref format, config types
  shaddowref-ipc/    socket protocol types + client (JSON-RPC over $XDG_RUNTIME_DIR/shaddowref.sock)
  shaddowref/        the GTK app: canvas widget, import (DnD/clipboard/fetch/decode), persistence I/O, IPC server
  shaddowref-mcp/    rmcp stdio MCP server that bridges to the IPC socket (tokio is fine here)
data/                .desktop, metainfo, MIME type (.shref), icons/ (app icon goes here), niri-example.kdl
packaging/arch/      PKGBUILD (shaddowref-git); install.sh at the root installs everything (PREFIX/DESTDIR)
```

### Invariants (don't break these)

1. **Every board change is a serializable `Command`** (`serde`) applied through one `apply(Command)` path.
   `Board::apply` returns the inverse command; `History` (undo/redo) is built on that. In the UI, go through
   `CanvasWidget::apply_command` so every change is undoable. Mouse tools, undo/redo, IPC, and MCP all go through it.
   Never mutate the `Board` directly from UI code. While a drag is in progress, show an `edit::Preview` and apply a
   single command when it ends.
2. **`shaddowref-core` stays GTK-free** so it can be unit-tested and shared with the MCP bridge.
3. **The UI thread never blocks.** Decode, download, and file I/O run via `gio::spawn_blocking`, with results sent back over `async-channel`/`glib::spawn_future_local`.
4. Data flow: input → tool state machine → `Command` → `history.apply()` → `Board` → `queue_draw()`.

### Key technical choices

- Rendering: a custom widget subclass. `snapshot()` builds GSK texture nodes with transforms, using trilinear filtering (`append_scaled_texture`). No raw GL.
- Decoding: the `image` crate (png/jpeg/webp/gif/bmp/tiff) on worker threads → `gdk::MemoryTexture`. Don't rely on gdk-pixbuf loaders.
- Downloads: `ureq` (blocking, on a worker thread). No tokio in the GTK app.
- File format `.shref`: a zip with `board.json` and `images/<blake3>.<ext>`. Originals are stored uncompressed and deduped by hash.
- Config: `$XDG_CONFIG_HOME/shaddowref/config.toml` (TOML, `#[serde(default)]` on everything). A missing file means defaults. **Never write to the user's config.** An invalid config logs a warning and falls back to defaults. Live-reloads via `gio::FileMonitor`.
- Hotkeys: `shaddowref_core::keymap` maps key combos (`"shift+h"`) to `Action`s. The defaults live in `DEFAULT_BINDINGS`.
  **`hotkeys.md` is the user-facing list.** Update it whenever a binding or mouse gesture changes; a unit test checks that every default binding appears there.
  New keyboard features should be an `Action` plus a binding, never a hard-coded key match. Pan/zoom-like actions should be
  `is_scalable()` so Shift (fine) and Ctrl (coarse) work automatically. (A `[keys]` config table is planned.)
- Theme: one accent colour, `[theme] accent` in the config. The palette (fixed neutral greys + accent-derived
  colours) and the colour math live in `shaddowref_core::theme::Palette`. `src/theme.rs` prepends its `@define-color`
  lines to `style.css` (which uses only `@accent`, `@surface`, ... never literal colours), reloads the provider only when
  the accent changes, and gives canvas overlays `theme::accent(alpha)`. Per-item colours (arrows, frames) are board data.
- UI state (not config): `shaddowref_core::state::UiState` in `$XDG_STATE_HOME/shaddowref/state.toml`, written by the app
  (e.g. the last image-picker folder). Config stays read-only; things the app *remembers* go here.
- Elements: `board::Item { id, position, kind: ItemKind }`. Kinds so far are `Image(ImageData)` and `Note(NoteData)`; frames and arrows
  are planned as new variants. Add a kind by extending `ItemKind` plus its `is_valid`/`display_size`/`resized_about`/`can_be_replaced_by`,
  `render::draw_item`, `summary::summarize`, and the info bar. `.shref` format v2 tags items with `"type"`, and v1 files are migrated on read.
  Frames are Blender-style: membership is explicit (`Item::frame`), frames grow to fit their members, and moving
  a frame moves its members. The pure rules are in `shaddowref_core::frames` (fitting, `commit_move` for drag
  drops with `Membership` Keep/Join/Leave, `arrange_in_frame`, migration by containment for older boards).
  Frames nest (`Item::frame` may name a frame; `Board::apply` rejects membership loops): `descendants`/`frame_depth`,
  subtree drags, upward refit (`grow_to_fit`), frames above parents (`order_frames_above_parents`), `remove`
  hands members to the parent; box shade alternates by depth (`box_shade`). Nested boards are saved as `.shref` v4.
  Text styles (font, size, bold, italic, underline) are shared by notes and frame titles: see `board::TextStyle`,
  `Item::text_style()`/`with_text_style()`, `features/text_style.rs`, and the info-bar `text_controls.rs`.
  The info-bar hint during drags/tools comes from `CanvasWidget::hint()` (shown at the right of the bar).
  Background grid: `features/grid.rs` (one `push_repeat` cell; `space g` runtime toggle), pure math (adaptive step,
  Ctrl-move snapping) in `shaddowref_core::grid`; config `[canvas] grid_style`/`grid_size`. Not drawn in PNG export.
  Notes live in `features/notes.rs` (Pango rendering, in-place `TextView` editor; height re-fitted to the text), with pure rules in
  `shaddowref_core::notes`. The info bar (`features/info_bar.rs`, `text_controls.rs`) refreshes on `CanvasWidget::connect_state_changed`.
  The help overlay (`features/help.rs`) is generated from the keymap.
- Image looks: `board::Look` (quarter turns, flips, crop in normalized source coords, grayscale). The math lives in
  `shaddowref_core::crop`, and drawing in `canvas/render.rs::draw_image` (also used by PNG export). Keep them in sync:
  flip first, then rotate around the center. Self-contained features live in `crates/shaddowref/src/features/`.
- Persistence: `shaddowref_core::format` reads and writes `.shref` files (zip: `board.json` + `images/<blake3>.<ext>`).
  `History::revision()` / `mark_saved_at()` track dirtiness, and saves snapshot the revision when they start.
  The app keeps the original bytes of every image in `CanvasWidget.assets` (needed for saving).
  Autosave only ever writes the recovery file `$XDG_STATE_HOME/shaddowref/recovery.shref`, never the user's file.
  It is offered for restore on a plain start.
- IPC (`ipc_server.rs`, protocol in `shaddowref-ipc`): JSON lines over `$XDG_RUNTIME_DIR/shaddowref.sock` (mode 0600),
  started by the primary instance if `[ipc] enabled`. A socket another process answers on is left alone; a stale one is
  replaced; ours is removed on shutdown. An accept thread plus one thread per connection forward requests over
  `async-channel` to a main-loop future that runs them one at a time, in order, through `apply_command` (undoable).
  Dialog-free helpers it uses: `document::save_to`/`load_into`, `import::load_source`, `features::export::render`/`write_png`,
  `features::arrange::plan`. Paths in requests must be absolute.
  Scripting: `shaddowref --ipc '{"method":"info"}'` (a request without `id`; prints the result as JSON).
- Logging: `tracing`. Control it with `RUST_LOG=shaddowref=debug`.

### MCP server (`shaddowref-mcp`)

A separate binary that speaks MCP over stdio (rmcp + tokio) and forwards each tool call to the
running app's IPC socket, one fresh `shaddowref_ipc::Client` per call inside `spawn_blocking`.
Tools map 1:1 to IPC `Request`s; the arg→`Request` mapping and validation are pure functions in
`args.rs` (unit-tested), and `server/tests.rs` runs tools end-to-end against a fake socket.
Adding an IPC request means adding a tool there too. User docs: `docs/mcp.md`.
Register: `cargo build --release -p shaddowref-mcp && claude mcp add shaddowref -- $PWD/target/release/shaddowref-mcp`
(the app must run with `[ipc] enabled = true`).

### Drag-and-drop (the tricky part)

Flatpak browsers (the user runs Zen, which is Firefox-based) don't provide usable local paths. `import/dnd.rs` uses `gtk::DropTargetAsync`
and tries formats in this order, falling back on failure:
portal files (`application/vnd.portal.filetransfer` → `gdk::FileList`) → readable `file://` URIs → raw `image/*` bytes →
URL from `text/x-moz-url` / `text/uri-list` / `<img src>` in `text/html` / `text/plain` → download.
A DnD inspector debug mode logs every offered mime type. Use it to test new sources instead of guessing.

## Commands

```sh
cargo build                          # build everything
cargo run -p shaddowref              # run the app
cargo run -p shaddowref -- a.png b.jpg   # open images (also adds to an already-running instance)
cargo run -p shaddowref -- --print-default-config
RUST_LOG=shaddowref=debug cargo run -p shaddowref
cargo test --workspace               # tests (most live in shaddowref-core)
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

Environment: Arch/CachyOS, Rust 1.100, GTK 4.24, niri 26.04. gtk4-rs feature: `v4_20` or newer.

## Testing approach

- **TDD for `shaddowref-core`** and other pure logic (decode, format, commands): write failing tests first, then implement.
- The GTK layer (rendering, gestures, DnD) is kept thin and verified by running the app.
  **The app is single-instance:** if the user has it open, launching it again forwards the files to their window.
  For test runs always use `SHADDOWREF_NON_UNIQUE=1` to get a separate process **and**
  `SHADDOWREF_SOCKET=$XDG_RUNTIME_DIR/shaddowref-test.sock` for the test app *and every* `--ipc`/MCP call.
  Without the socket override, IPC commands go to the user's own running instance and edit their board
  (this happened once). A non-unique instance never takes over a socket another process serves.
  Also set `XDG_STATE_HOME=$PWD/target/e2e/state`: test instances otherwise share the user's recovery file
  (they show its restore prompt and could autosave over it).
  `cargo test`/`clippy` don't rebuild the app binary, so run `cargo build` before a visual check.
- Screenshot recipe on niri. Pick the window **by PID**, because the user may have their own instance open:
  ```sh
  (SHADDOWREF_NON_UNIQUE=1 timeout 7 ./target/debug/shaddowref img.png &) ; sleep 3
  PID=$(pgrep -n -f "debug/shaddowref img.png")
  ID=$(niri msg --json windows | python3 -c "import json,sys; print([w['id'] for w in json.load(sys.stdin) if w.get('pid')==$PID][0])")
  niri msg action screenshot-window --id $ID --write-to-disk false && wl-paste --type image/png > shot.png
  ```
  This overwrites the user's clipboard. There is no key-injection tool, so keyboard/pointer behaviour must be tested by the user.
- The user's shell aliases `cp` to `cp -i`; use `command cp -f` in scripts. Never leave a bare `cat` reading stdin.

## Conventions

- Run `cargo fmt` and keep `cargo clippy -D warnings` clean before committing.
- Errors: `anyhow` in the app binary, `thiserror` in library crates. No `unwrap()` on user data or I/O.
- Put unit tests next to the code (`#[cfg(test)]`). Board/command/history/format logic must have tests.
- World coordinates are `f64`. Use the camera transform for every world↔screen conversion; don't convert ad hoc.
- Keep GTK subclass boilerplate in `imp` modules per gtk4-rs convention.

## Workflow

- The user prefers **plan → structure → build**. For anything non-trivial, propose the approach before writing large amounts of code.
- Work milestone by milestone. Each milestone should end runnable. Update the status below when one is done.

## Milestones

- [x] M0 scaffold: workspace, window, empty canvas widget, config loading
- [x] M1 canvas: camera, pan/zoom at cursor, render images, frame-all
- [x] M2 import: DnD inspector, file/portal/browser drops, Ctrl+V, open dialog
- [x] M3 editing: hit-test, selection, rubber band, move/scale, z-order, delete, undo/redo
- [x] M4 persistence: `.shref` save/load, autosave, open from CLI
- [x] M5 IPC: socket server + `shaddowref-ipc`
- [x] M6 MCP bridge: `shaddowref-mcp`
- [x] M7 v2: rotate/flip/crop, grayscale, auto-arrange, export PNG (click-through mode was removed again)
- [x] M7b element system (`Item`/`ItemKind`), text notes, info bar, help overlay
- [x] Frames and arrows (new `ItemKind` variants)
- [x] M8 packaging: .desktop, metainfo, MIME type, install.sh, PKGBUILD, niri snippet, app icon (user-made, `data/icons/`)
- [ ] Flatpak: socket under $XDG_RUNTIME_DIR/app/<id>/, read-only ~/.config/shaddowref, vendored crates
