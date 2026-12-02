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
| `v`, `Home` | View all: fit everything in the window | `view-all` |

## Space menu (Helix-style)

Tap `Space` to open the menu in the bottom-right corner, then press a key. `Escape`, an unbound key,
a click, or `Space` again closes it. Holding `Space` and pressing the key works as a chord without the menu.

| Keys | Action | Action id |
|---|---|---|
| `space i` | Add images via file dialog | `import-images` |
| `space p` | Paste image(s) from clipboard at the pointer | `paste` |
| `space t` | Add a text note at the pointer | `add-note` |
| `space f` | Add a frame (around the selection, if any) | `add-frame` |
| `space y` | Copy the selection to the clipboard (also `ctrl+c`) | `copy` |
| `space d` | Delete selected elements | `delete-selection` |
| `space a` | Arrange neatly (selection, a frame's members, or all) | `arrange` |
| `space h` | Flip horizontal | `flip-horizontal` |
| `space v` | Flip vertical | `flip-vertical` |
| `space g` | Toggle the background grid | `toggle-grid` |

The menu groups related entries (add, edit, image, view) with separators between them.
The file actions come last:

| Keys | Action | Action id |
|---|---|---|
| `space n` | New (empty) board | `new-board` |
| `space o` | Open a `.shref` board | `open-board` |
| `space shift+o` | Open a recent board (arrows/Enter or `1`–`9`, `Escape` closes) | `open-recent` |
| `space s` | Save board (asks for a file the first time) | `save-board` |
| `space shift+s` | Save board as… | `save-board-as` |
| `space e` | Export the board as PNG | `export-png` |

## Selection & editing

| Keys | Action | Action id |
|---|---|---|
| `u`, `ctrl+z` | Undo | `undo` |
| `shift+u`, `ctrl+shift+z`, `ctrl+y` | Redo | `redo` |
| `Delete`, `BackSpace` | Delete selected images (also `space d`) | `delete-selection` |
| `ctrl+d` | Duplicate the selection (a frame brings its members) | `duplicate` |
| `percent`, `ctrl+a` | Select all | `select-all` |
| `Escape` | Clear selection | `clear-selection` |
| `Page_Up` | Bring selection to front | `bring-to-front` |
| `Page_Down` | Send selection to back | `send-to-back` |
| `shift+v` | View selection: fit it in the window (or everything, if nothing is selected). Without images in it (notes, frames), it doesn't zoom in past 100% | `view-selection` |

Every board change (add, move, scale, delete, reorder) is one undo step; a whole drag is a single step.

Duplicating (`ctrl+d`) selects the copies, offset down-right by one grid step (a coarser grid multiple when
zoomed out, so they're always visibly apart). A copied frame brings its members (nested frames included), and their copies belong to the
new frame. A copied element whose frame wasn't copied stays in that frame, which grows to fit. Copies go on top
of everything (copied frames right above their originals, so frames stay at the back). Copied images keep their
file name; their "added" time is the time of the copy.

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
| `ctrl+b` | Toggle bold on the selected notes / frame titles | `toggle-bold` |
| `ctrl+u` | Toggle underline on the selected notes / frame titles | `toggle-underline` |
| `ctrl+shift+i` | Toggle italic on the selected notes / frame titles (`ctrl+i` stays coarse zoom-in) | `toggle-italic` |

While editing a note, `Enter` inserts a new line; `Escape`, `ctrl+Return` or a click outside finishes.
Double-clicking a note also edits it. A new note that is left empty disappears.

Resizing a note with its corner handles changes its text box (the text re-wraps). Font, size, **B**old,
*I*talic and <u>U</u>nderline are set in the info bar while notes or frames are selected.

## Frames & arrows

| Keys | Action | Action id |
|---|---|---|
| `space f` | Frame around the selection, or a new empty frame at the pointer; its title is edited right away | `add-frame` |
| `a` | Arrow tool: drag from start to end to draw an arrow (`Escape` cancels) | `arrow-tool` |

Frames look like text boxes with a header band holding the title, and are drawn behind everything else.
They work like frames in Blender's node editor: elements are **members** of a frame.

- Dragging elements onto a frame highlights it; dropping adds them to it, and the frame grows to fit.
- Dragging members out of their frame keeps them in it (the frame grows) — press **`f` while dragging** to
  toggle: take them out of their frame, or don't add them to the highlighted one.
- Dragging a frame moves its members along. `space a` with only frames selected arranges each frame's
  members inside it and fits the frame; arranging everything leaves framed elements alone.
- `space f` with a selection makes those elements the members of the new frame.
- **Frames nest**: drop a frame on another frame (or `space f` around frames) and it becomes a member,
  drawn above its parent. Moving a frame moves everything inside it, nested frames included, and a growing
  frame grows its parents too. If the selection all belongs to one frame, `space f` nests the new frame
  inside that one. A frame can't go inside itself or one of its own nested frames.
- Like Blender, nested frames alternate shades: top-level frames are really dark, the next level a bit
  lighter, the one inside that dark again, and so on.
- Deleting a frame keeps its members; they move up to the frame it was in (if any).
- **Resize a frame freely**: select just the frame and drag one of its corners or edges (the small bars
  mark the edge middles). Width and height change separately, the members stay where they are, and the
  frame can't shrink below what's inside it (or below its header). `Ctrl` snaps the dragged sides to the grid.
  A selection with more than one element scales uniformly with the corner handles, as before.

Click a frame's border or header to select it (clicking inside reaches its members). `Return` or double-clicking the header edits the title. The title's font, size,
bold, italic and underline are set in the info bar (or with the shortcuts above), just like a note's text.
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
| `ctrl+c` | Copy the selection to the clipboard (one image: the original file; otherwise a PNG of the selection) | `copy` |

Drag-and-drop works from file managers and browsers (also Flatpak-sandboxed ones); images land centered on the drop point.
A grey placeholder shows where images will appear while they load or download.

Keyboard zoom is anchored at the mouse pointer if it is over the canvas, otherwise at the window center.

While dragging (and in the arrow and crop tools) the right side of the info bar shows which keys do what,
Blender-style, e.g. `Esc` Cancel · `Ctrl` Snap · `Shift` Keep order · `F` Join frame.

## Mouse & touchpad (not rebindable yet)

| Input | Action |
|---|---|
| Left-click image | Select it (click inside a multi-selection to select just that one) |
| `Shift` + left-click | Toggle image in selection (a `Shift`-drag never deselects) |
| Left-drag on image | Move the selection and bring it to the front (`f` while dragging: frame in/out) |
| `Shift` + left-drag on image (or Shift at release) | Move without changing the stacking order |
| `Ctrl` while moving | Snap the selection's top-left corner to the grid (`grid_size`, works with the grid hidden) |
| Left-drag on empty canvas | Rubber-band select (`Shift` adds to the selection) |
| Left-drag a corner handle | Scale the selection around the opposite corner |
| Left-drag a corner or edge of a lone selected frame | Resize the frame freely (width and height separately; it can't shrink below its contents, `Ctrl` snaps the dragged sides to the grid) |
| `Escape` or right-click while dragging | Cancel the move / scale / resize / rubber band / arrow (nothing changes; also while drawing with the arrow tool, which stays active) |
| Dragging near the window edge (or past it) | Scroll the view that way, faster the closer to the edge, while moving, scaling, resizing a frame, rubber-band selecting or drawing arrows |
| `Alt` + left-drag on image | Drag the image out to another program (the original file; a cropped/rotated/… image as a rendered picture) |
| Mouse wheel | Zoom at cursor |
| Middle-drag | Pan |
| `Space` + left-drag | Pan (does not open the space menu) |
| Touchpad two-finger scroll | Pan |
| Touchpad pinch, or `Ctrl` + two-finger scroll | Zoom at cursor |
