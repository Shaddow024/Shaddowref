# Shaddowref hotkeys

Default bindings. Key names are XKB keysym names (case-insensitive); combos are written as `modifier+key`.
They will become configurable via a `[keys]` table in `~/.config/shaddowref/config.toml`.

> Keep this file in sync with `DEFAULT_BINDINGS` in `crates/shaddowref-core/src/keymap.rs`.
> A unit test fails if a default binding is missing here.

## Step modifiers

Scalable actions (marked ⇕ below) get three step sizes from a single binding:

| Modifier | Step | Pan | Zoom |
|---|---|---|---|
| *(none)* | normal | 15% of window | 1 wheel notch (`zoom_speed`) |
| `Shift` | fine | 3% of window | ¼ notch |
| `Ctrl` | coarse | 50% of window | 4 notches |

An explicit binding for a modified combo (e.g. `ctrl+h`) takes precedence over this rule.

## Navigation

| Keys | Action | Action id |
|---|---|---|
| `h` | ⇕ Pan left | `pan-left` |
| `j` | ⇕ Pan down | `pan-down` |
| `k` | ⇕ Pan up | `pan-up` |
| `l` | ⇕ Pan right | `pan-right` |
| `i`, `plus`, `equal`, `KP_Add` | ⇕ Zoom in | `zoom-in` |
| `o`, `minus`, `KP_Subtract` | ⇕ Zoom out | `zoom-out` |
| `1`, `KP_1` | Zoom to 100% | `zoom-reset` |
| `f`, `Home` | Frame all images | `frame-all` |

## Space menu (Helix-style)

Tap `Space` to open the menu in the bottom-right corner, then press a key. `Escape`, an unbound key,
a click, or `Space` again closes it. Holding `Space` and pressing the key works as a chord without the menu.

| Keys | Action | Action id |
|---|---|---|
| `space a` | Add images via file dialog | `import-images` |
| `space m` | Add a text note at the pointer | `add-note` |
| `space p` | Paste image(s) from clipboard at the pointer | `paste` |
| `space f` | Frame all images | `frame-all` |
| `space d` | Delete selected images | `delete-selection` |
| `space n` | New (empty) board | `new-board` |
| `space o` | Open a `.shref` board | `open-board` |
| `space shift+o` | Open a recent board (arrows/Enter or `1`–`9`, `Escape` closes) | `open-recent` |
| `space s` | Save board (asks for a file the first time) | `save-board` |
| `space shift+s` | Save board as… | `save-board-as` |
| `space x` | Flip selection horizontally | `flip-horizontal` |
| `space y` | Flip selection vertically | `flip-vertical` |
| `space l` | Arrange images neatly (selection, or all) | `arrange` |
| `space e` | Export the board as PNG | `export-png` |
| `space t` | Toggle click-through (see below) | `toggle-click-through` |

## Click-through

Click-through turns Shaddowref into a see-through overlay for tracing: the background disappears, the images
are drawn at `canvas.click_through_opacity` (default 50%), and **all mouse input passes to the window below**.
A hint in the top-left corner shows that the mode is on.

**On niri this only makes sense for a floating window on top of another window.** Tiled windows never
overlap, so there's nothing underneath to click. Make Shaddowref floating (`Mod+V` toggles floating by
default, or use the window rule in `data/niri-example.kdl`), put it over the app you're tracing in, then:

- `space t` (while Shaddowref has keyboard focus) turns it on and off.
- `shaddowref --click-through` toggles it in the running instance from anywhere. You'll need this to turn
  it off, because you can't click the window to focus it any more. Bind it to a key in niri (see
  `data/niri-example.kdl`). It exits with status 1 if Shaddowref isn't running.

## Selection & editing

| Keys | Action | Action id |
|---|---|---|
| `u`, `ctrl+z` | Undo | `undo` |
| `shift+u`, `ctrl+shift+z`, `ctrl+y` | Redo | `redo` |
| `Delete`, `BackSpace` | Delete selected images (also `space d`) | `delete-selection` |
| `percent`, `ctrl+a` | Select all | `select-all` |
| `Escape` | Clear selection | `clear-selection` |
| `Page_Up` | Bring selection to front | `bring-to-front` |
| `Page_Down` | Send selection to back | `send-to-back` |
| `shift+f` | Frame selection (or all, if nothing is selected) | `frame-selection` |

Every board change (add, move, scale, delete, reorder) is one undo step; a whole drag is a single step.

## Image adjustments

| Keys | Action | Action id |
|---|---|---|
| `r` | Rotate selection 90° clockwise | `rotate-clockwise` |
| `shift+r` | Rotate selection 90° counter-clockwise | `rotate-counter-clockwise` |
| `g` | Toggle grayscale on the selection | `toggle-grayscale` |
| `c` | Crop the selected image (drag the crop frame; `Enter` applies, `Escape` cancels) | `crop-image` |
| `shift+c` | Reset the crop of the selection | `reset-crop` |

Each adjustment is one undo step and is saved in the board file.

In crop mode the whole image is shown dimmed around the crop frame: drag a corner or edge handle to resize the
frame, drag inside it to move it. `Enter` (or clicking outside the image) applies, `Escape` cancels. Only navigation
(pan/zoom/frame), undo/redo and save work while cropping.

## Notes

| Keys | Action | Action id |
|---|---|---|
| `Return`, `KP_Enter` (or double-click) | Edit the selected note (`Escape` or a click outside finishes) | `edit-note` |
| `ctrl+b` | Toggle bold on the selected notes | `toggle-bold` |
| `ctrl+u` | Toggle underline on the selected notes | `toggle-underline` |

While editing a note, `Enter` inserts a new line; `Escape`, `ctrl+Return` or a click outside finishes.
Double-clicking a note also edits it. A new note that is left empty disappears.

Resizing a note with its corner handles changes its text box (the text re-wraps); the font size is set in the
info bar (spin button), together with **B** (bold) and <u>U</u> (underline) toggles.

## Frames & arrows

| Keys | Action | Action id |
|---|---|---|
| `b` | Frame around the selection, or a new empty frame at the pointer | `add-frame` |
| `a` | Arrow tool: drag from start to end to draw an arrow (`Escape` cancels) | `arrow-tool` |

Frames are drawn behind everything else. Click a frame's border or title to select it (clicking inside reaches
its contents); dragging a frame moves everything fully inside it. `Return` on a selected frame edits its title.
A selected arrow shows handles on both ends; drag them to move the ends.

## Help

| Keys | Action | Action id |
|---|---|---|
| `question`, `F1` (or the `?` button in the info bar) | Show all hotkeys | `show-help` |

## Info bar

The slim bar above the canvas shows the board's file name (`*` = unsaved changes) and what is selected:
the element count plus chips for image state (flipped, grayscale, cropped, rotated; a dashed chip with
"(some)" means only part of the selection has it). With notes selected it holds the note text controls.
The `?` button on the right opens the hotkey overview (same as `?`/`F1`); `Escape`, `?`, `F1` or a click closes it.

## Files

| Keys | Action | Action id |
|---|---|---|
| `ctrl+s` | Save board | `save-board` |
| `ctrl+shift+s` | Save board as… | `save-board-as` |

Boards are `.shref` files (a zip with `board.json` and the original images). Unsaved changes are
autosaved to `~/.local/state/shaddowref/recovery.shref` and offered for restore on the next start.

## Import

| Keys | Action | Action id |
|---|---|---|
| `ctrl+v` | Paste image(s) from clipboard at the pointer | `paste` |

Drag-and-drop works from file managers and browsers (also Flatpak-sandboxed ones); images land centered on the drop point.
A grey placeholder shows where images will appear while they load or download.

Keyboard zoom is anchored at the mouse pointer if it is over the canvas, otherwise at the window center.

## Mouse & touchpad (not rebindable yet)

| Input | Action |
|---|---|
| Left-click image | Select it (click inside a multi-selection to select just that one) |
| `Shift` + left-click | Toggle image in selection (a `Shift`-drag never deselects) |
| Left-drag on image | Move the selection and bring it to the front |
| `Shift` + left-drag on image | Move without changing the stacking order |
| Left-drag on empty canvas | Rubber-band select (`Shift` adds to the selection) |
| Left-drag a corner handle | Scale the selection around the opposite corner |
| Mouse wheel | Zoom at cursor |
| Middle-drag | Pan |
| `Space` + left-drag | Pan (does not open the space menu) |
| Touchpad two-finger scroll | Pan |
| Touchpad pinch, or `Ctrl` + two-finger scroll | Zoom at cursor |
