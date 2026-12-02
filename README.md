# Shaddowref

A PureRef-style reference board for Wayland: an infinite, chromeless canvas you drop images onto,
arrange, annotate and save. Written in Rust + GTK4, built for the [niri](https://github.com/YaLTeR/niri)
compositor (it runs on other Wayland compositors too).

> Work in progress. There are no prebuilt packages yet: install from source (see below).

## Features

- **Infinite canvas**: pan and zoom at the cursor with mouse, touchpad or Vim-style keys.
- **Import from anywhere**: drag and drop from file managers and browsers (including Flatpak browsers
  like Firefox/Zen), paste with `Ctrl+V`, the file dialog, or the command line. Images from URLs are downloaded.
  Supports PNG, JPEG, WebP, GIF, BMP and TIFF.
- **Editing**: select, rubber-band select, move, scale, duplicate (`Ctrl+D`), change the stacking order, delete,
  with full undo/redo. Dragging to the window edge scrolls the view; `Esc` or a right-click cancels a drag.
- **Image adjustments**: rotate in 90° steps, flip, crop, grayscale. None of them change the original image.
- **Text notes** with font, size, bold, italic and underline.
- **Frames** that group elements (Blender-style: members move with the frame, and the frame grows to fit them).
  Frames nest, with alternating dark and lighter shades, and resize freely by their corners and edges
  (never smaller than their contents). Plus **arrows**.
- **Auto-arrange** the selection, all images, or the contents of a frame.
- **Export** the board as PNG.
- **Copy and drag out**: `Ctrl+C` copies the selection (a single image as its original file),
  and `Alt`+drag takes an image out of the board into a browser, image editor or file manager.
- **Board files** (`.shref`) hold the original images, so a board is a single portable file.
  Unsaved work is autosaved to a recovery file and offered for restore on the next start.
- **Scripting and AI access** through a local control socket and an MCP server.

## Installing

Requirements: Rust (stable) and GTK 4.20 or newer with development files (Arch / CachyOS: `sudo pacman -S rust gtk4`).

**Arch / CachyOS** (a `shaddowref-git` package, so pacman can remove it cleanly):

```sh
cd packaging/arch && makepkg -si
```

The PKGBUILD builds the latest commit from GitHub, not your local checkout.

**Any distribution**, with the install script:

```sh
./install.sh                          # build and install into ~/.local (no root needed)
sudo PREFIX=/usr/local ./install.sh   # or system-wide
./install.sh --uninstall              # remove it again (use the same PREFIX)
```

Either way you get the `shaddowref` and `shaddowref-mcp` binaries, a launcher entry, file associations for
`.shref` boards and images, and the docs in `share/doc/shaddowref/`. For a user install, `~/.local/bin` must be on your `PATH`.

To just build: `cargo build --release` produces `target/release/shaddowref` and `target/release/shaddowref-mcp`.

## Usage

```sh
shaddowref                      # empty board (offers to restore unsaved work, if any)
shaddowref board.shref          # open a board
shaddowref a.png b.jpg          # open images
```

Shaddowref is single-instance: running it again while it's open adds the given images to the open window.

### Getting started

| | |
|---|---|
| Add images | Drag them in, `Ctrl+V`, or `Space` `i` |
| Pan | Middle-drag, `Space`+drag, two-finger scroll, or `h` `j` `k` `l` |
| Zoom | Mouse wheel, pinch, or `i` / `o` (`1` = 100%) |
| See everything | `v` (`Shift+v` fits the selection) |
| Select | Click, `Shift`+click, or drag on empty canvas |
| Move / scale | Drag an element / drag a corner handle |
| Copy / drag out | `Ctrl+C` / `Alt`+drag an image into another app |
| Undo / redo | `u` / `Shift+u` (or `Ctrl+Z` / `Ctrl+Shift+Z`) |
| Save | `Ctrl+S` |
| All hotkeys | `?` or `F1` |

Tap `Space` to open a command menu (Helix-style) in the bottom-right corner: add images (`i`), notes (`t`),
frames (`f`), arrange (`a`), copy (`y`), toggle the grid (`g`), and below a separator the file actions
(new, open, save, export …). Holding Shift makes keyboard pan/zoom finer,
and holding Ctrl makes it coarser.

The full list of key bindings and mouse gestures is in **[hotkeys.md](hotkeys.md)**.

## niri setup

Shaddowref has no window-management features of its own (always-on-top, opacity and so on). Use niri window rules
instead. The app id is `io.github.Shaddow024.Shaddowref`. An example is in [`data/niri-example.kdl`](data/niri-example.kdl):

```kdl
window-rule {
    match app-id="^io\\.github\\.Shaddow024\\.Shaddowref$"
    open-floating true
    default-column-width { fixed 1000; }
    default-window-height { fixed 700; }
    // opacity 0.95
}
```

## Configuration

Settings are read from `~/.config/shaddowref/config.toml` (`$XDG_CONFIG_HOME`). The file is optional: every key
has a default, and changes are applied live while the app runs. An invalid file is ignored with a warning.
Shaddowref never writes to it. Print the defaults with:

```sh
shaddowref --print-default-config > ~/.config/shaddowref/config.toml
```

```toml
[canvas]
background = "#171717"        # "#rrggbb" or "#rrggbbaa"
zoom_speed = 1.15             # zoom per wheel step (> 1.0, <= 4.0)
smooth_scaling = true         # false = nearest neighbour (pixel art)
grid_style = "dots"           # "dots", "lines" or "none" (space g toggles)
grid_size = 50.0              # world units between grid points (4-1000); Ctrl-drag snaps to it

[theme]
accent = "#5fb3ae"            # the one highlight colour (selection, handles, keys, toggles)

[import]
download_timeout_secs = 15
max_image_dimension = 16384   # larger images are downscaled on import
# default_folder = "~/Pictures"   # where the image picker starts

[boards]
# default_folder = "~/Boards"     # where open/save dialogs start

[autosave]
enabled = true
interval_secs = 60

[ipc]
enabled = true                # control socket for scripting and the MCP server
```

Key bindings can't be changed from the config yet. A `[keys]` table is planned.

## Files

| Path | What |
|---|---|
| `~/.config/shaddowref/config.toml` | Your configuration (read-only for the app) |
| `~/.local/state/shaddowref/state.toml` | Things the app remembers: recent boards, last folders |
| `~/.local/state/shaddowref/recovery.shref` | Autosave of unsaved work. Autosave never touches your own board files. |
| `$XDG_RUNTIME_DIR/shaddowref.sock` | Control socket (only while running, if `[ipc] enabled`) |

A `.shref` board is a zip archive containing `board.json` and the original images (`images/<hash>.<ext>`,
stored uncompressed and deduplicated).

## Scripting

With `[ipc] enabled = true`, the running app accepts JSON requests on its socket. From the shell:

```sh
shaddowref --ipc '{"method":"info"}'
shaddowref --ipc '{"method":"add_note","params":{"text":"hello"}}'
shaddowref --ipc '{"method":"list_items"}'
shaddowref --ipc '{"method":"add_image","params":{"source":{"path":"/home/me/forest.jpg"},"name":"Forest.jpg"}}'
```

Available methods: `ping`, `info`, `list_items`, `get_items`, `add_image`, `add_note`, `add_frame`, `add_arrow`,
`update_items`, `move_items`, `delete_items`, `get_selection`, `set_selection`, `view`, `arrange`, `undo`,
`redo`, `save`, `open`, `export_png`, `screenshot`. Paths in requests must be absolute. Every change is
undoable in the app like a manual edit.

Set `SHADDOWREF_SOCKET=/path/to/socket` to use a different socket path.

## MCP server (AI assistants)

`shaddowref-mcp` lets MCP clients such as Claude Code look at and edit the board in the running app:

```sh
cargo build --release -p shaddowref-mcp
claude mcp add shaddowref -- "$PWD/target/release/shaddowref-mcp"
```

See [docs/mcp.md](docs/mcp.md) for the available tools and other clients.

## Troubleshooting

- **A drop from some app doesn't work**: run with `RUST_LOG=shaddowref=debug shaddowref` and drop again.
  The log lists every format the source offered, which helps with reporting the problem.
- **Logging** in general is controlled with `RUST_LOG` (e.g. `RUST_LOG=shaddowref=debug`).

## Development

Architecture, conventions and the milestone list are in [CLAUDE.md](CLAUDE.md).

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```
