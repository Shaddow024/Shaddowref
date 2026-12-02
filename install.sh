#!/usr/bin/env bash
# Install (or uninstall) Shaddowref.
#
#   ./install.sh                      # build and install into ~/.local
#   PREFIX=/usr/local sudo ./install.sh
#   ./install.sh --uninstall          # remove what the same PREFIX installed
#
# Options:
#   --no-build    install the existing target/release binaries (used by the PKGBUILD)
#   --uninstall   remove the installed files instead
#
# Environment:
#   PREFIX        install prefix (default: ~/.local, or /usr/local when run as root)
#   DESTDIR       staging root for packaging; skips the desktop/MIME/icon cache updates
set -euo pipefail

APP_ID=io.github.Shaddow024.Shaddowref
cd "$(dirname "$0")"

if [[ $EUID -eq 0 ]]; then default_prefix=/usr/local; else default_prefix="$HOME/.local"; fi
PREFIX=${PREFIX:-$default_prefix}
DESTDIR=${DESTDIR:-}
build=1
action=install

for arg in "$@"; do
    case $arg in
        --no-build) build=0 ;;
        --uninstall) action=uninstall ;;
        -h | --help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "install.sh: unknown option: $arg" >&2; exit 2 ;;
    esac
done

root="$DESTDIR$PREFIX"
share="$root/share"
icon_src="data/icons/$APP_ID.svg"
symbolic_src="data/icons/$APP_ID-symbolic.svg"

# Every installed file as "source destination".
files=(
    "target/release/shaddowref $root/bin/shaddowref"
    "target/release/shaddowref-mcp $root/bin/shaddowref-mcp"
    "data/$APP_ID.desktop $share/applications/$APP_ID.desktop"
    "data/$APP_ID.metainfo.xml $share/metainfo/$APP_ID.metainfo.xml"
    "data/$APP_ID.mime.xml $share/mime/packages/$APP_ID.xml"
    "README.md $share/doc/shaddowref/README.md"
    "hotkeys.md $share/doc/shaddowref/hotkeys.md"
    "docs/mcp.md $share/doc/shaddowref/mcp.md"
    "data/niri-example.kdl $share/doc/shaddowref/niri-example.kdl"
)
icons=(
    "$icon_src $share/icons/hicolor/scalable/apps/$APP_ID.svg"
    "$symbolic_src $share/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
)

refresh_caches() {
    [[ -n $DESTDIR ]] && return 0
    command -v update-desktop-database >/dev/null && update-desktop-database -q "$share/applications" || true
    command -v update-mime-database >/dev/null && update-mime-database "$share/mime" || true
    # -t: a user prefix (~/.local) usually has no hicolor index.theme; refresh the cache
    # anyway, or a stale one can hide the new icon.
    if command -v gtk4-update-icon-cache >/dev/null && [[ -d $share/icons/hicolor ]]; then
        gtk4-update-icon-cache -q -t -f "$share/icons/hicolor" || true
    fi
}

if [[ $action == uninstall ]]; then
    for entry in "${files[@]}" "${icons[@]}"; do
        dest=${entry#* }
        [[ -e $dest ]] && rm -v -- "$dest"
    done
    rmdir --ignore-fail-on-non-empty "$share/doc/shaddowref" 2>/dev/null || true
    refresh_caches
    echo "Shaddowref removed from $root"
    exit 0
fi

if [[ $build -eq 1 ]]; then
    cargo build --release --locked -p shaddowref -p shaddowref-mcp
fi

for entry in "${files[@]}"; do
    src=${entry%% *} dest=${entry#* }
    [[ -f $src ]] || { echo "install.sh: missing $src (build first, or drop --no-build)" >&2; exit 1; }
    mode=644
    [[ $dest == */bin/* ]] && mode=755
    install -Dm"$mode" -- "$src" "$dest"
done

for entry in "${icons[@]}"; do
    src=${entry%% *} dest=${entry#* }
    if [[ -f $src ]]; then
        install -Dm644 -- "$src" "$dest"
    elif [[ $src == "$icon_src" ]]; then
        echo "install.sh: note: no $src yet; the app will show a generic icon" >&2
    fi
done

refresh_caches
echo "Shaddowref installed into $root"
if [[ -z $DESTDIR && ":$PATH:" != *":$root/bin:"* ]]; then
    echo "note: $root/bin is not on your PATH"
fi
