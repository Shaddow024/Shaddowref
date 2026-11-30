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
| `space p` | Paste image(s) from clipboard at the pointer | `paste` |
| `space f` | Frame all images | `frame-all` |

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
| Mouse wheel | Zoom at cursor |
| Middle-drag | Pan |
| `Space` + left-drag | Pan (does not open the space menu) |
| Touchpad two-finger scroll | Pan |
| Touchpad pinch, or `Ctrl` + two-finger scroll | Zoom at cursor |
