# App icon

Put the icon here; `install.sh` (and the PKGBUILD) pick it up automatically:

| File | Installed as | Notes |
|---|---|---|
| `io.github.Shaddow024.Shaddowref.svg` | `share/icons/hicolor/scalable/apps/` | Required. Square SVG (e.g. 128×128 viewBox). |
| `io.github.Shaddow024.Shaddowref-symbolic.svg` | `share/icons/hicolor/symbolic/apps/` | Optional. 16×16 monochrome. |

The file name must match the app id exactly, since the `.desktop` file and the window use it as the icon name.
Until the icon exists, launchers show a generic icon.
