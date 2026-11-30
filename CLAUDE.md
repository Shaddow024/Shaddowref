# Shaddowref

A PureRef-style reference-image board: an infinite, chromeless canvas you drop images onto, arrange, and save.
Rust + GTK4 (gtk4-rs). Built for the **niri** Wayland compositor. Spelled "Shaddowref" (double d) on purpose.
App-id: `io.github.shaddowref`.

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
  shaddowref-mcp/    (later) rmcp stdio MCP server that bridges to the IPC socket
data/                .desktop, icon, niri-example.kdl, default config
```

### Invariants (don't break these)

1. **Every board change is a serializable `Command`** (`serde`) applied through one `apply(Command)` path.
   Mouse tools, undo/redo, IPC, and MCP all go through it. Never mutate the `Board` directly from UI code.
2. **`shaddowref-core` stays GTK-free** so it can be unit-tested and shared with the MCP bridge.
3. **The UI thread never blocks.** Decode, download, and file I/O run via `gio::spawn_blocking`, with results sent back over `async-channel`/`glib::spawn_future_local`.
4. Data flow: input → tool state machine → `Command` → `history.apply()` → `Board` → `queue_draw()`.

### Key technical choices

- Rendering: a custom widget subclass. `snapshot()` builds GSK texture nodes with transforms, using trilinear filtering (`append_scaled_texture`). No raw GL.
- Decoding: the `image` crate (png/jpeg/webp/gif/avif) on worker threads → `gdk::MemoryTexture`. Don't rely on gdk-pixbuf loaders.
- Downloads: `ureq` (blocking, on a worker thread). No tokio in the GTK app.
- File format `.shref`: a zip with `board.json` and `images/<blake3>.<ext>`. Originals are stored uncompressed and deduped by hash.
- Config: `$XDG_CONFIG_HOME/shaddowref/config.toml` (TOML, `#[serde(default)]` on everything). A missing file means defaults. **Never write to the user's config.** An invalid config logs a warning and falls back to defaults. Live-reloads via `gio::FileMonitor`.
- Hotkeys: `shaddowref_core::keymap` maps key combos (`"shift+h"`) to `Action`s. The defaults live in `DEFAULT_BINDINGS`.
  **`hotkeys.md` is the user-facing list.** Update it whenever a binding or mouse gesture changes; a unit test checks that every default binding appears there.
  New keyboard features should be an `Action` plus a binding, never a hard-coded key match. Pan/zoom-like actions should be
  `is_scalable()` so Shift (fine) and Ctrl (coarse) work automatically. (A `[keys]` config table is planned.)
- Logging: `tracing`. Control it with `RUST_LOG=shaddowref=debug`.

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
  For test runs always use `SHADDOWREF_NON_UNIQUE=1` to get a separate process. To screenshot it on niri:
  `niri msg action screenshot-window --id <id> --write-to-disk false && wl-paste --type image/png > shot.png`
  (get the id from `niri msg --json windows`). Note that this overwrites the user's clipboard.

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
- [ ] M3 editing: hit-test, selection, rubber band, move/scale, z-order, delete, undo/redo
- [ ] M4 persistence: `.shref` save/load, autosave, open from CLI
- [ ] M5 IPC: socket server + `shaddowref-ipc`
- [ ] M6 MCP bridge: `shaddowref-mcp`
- [ ] M7 v2: rotate/flip/crop, grayscale, auto-arrange, notes, click-through mode, export PNG
- [ ] M8 packaging: .desktop, icon, niri snippet, optional Flatpak
