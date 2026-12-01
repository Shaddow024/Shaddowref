//! Drag an image out of the canvas into other programs: Alt + left-drag on an image.
//!
//! The canvas's own drag gesture (`canvas::input`) ignores Alt-presses on images, so this
//! `gtk::DragSource` gets the press. What the drop target receives:
//!
//! - An unmodified image: a file (`text/uri-list`, and the Flatpak file-transfer portal via
//!   `gdk::FileList`) with the original bytes, those bytes as `image/<type>`, and the texture.
//!   The file is `$XDG_RUNTIME_DIR/shaddowref-drag/<blake3>.<ext>`, written synchronously
//!   when the drag starts (the content must exist before the drag does). That's a copy of
//!   bytes already in memory to tmpfs, and it's skipped if the file already exists. The
//!   files are left there: they're deduplicated by hash, some targets (e.g. browser uploads)
//!   read the file lazily after the drop, and `$XDG_RUNTIME_DIR` is cleared at logout.
//! - A cropped/rotated/flipped/grayscale image: only the rendered texture (GDK serializes it
//!   to `image/png` etc. on demand, off the UI thread). No file: writing one would mean
//!   encoding a PNG on the UI thread before the drag could start. Targets that only take
//!   files (file managers) refuse such a drop.
//!
//! Drops back onto our own canvas are ignored by `import::dnd`.

use crate::canvas::CanvasWidget;
use crate::canvas::render::draw_item;
use gtk::{gdk, gio, glib, graphene, gsk, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::{AssetId, Item};
use shaddowref_core::camera::Camera;
use shaddowref_core::format::sniff_extension;
use shaddowref_core::geometry::Vec2;
use shaddowref_core::transfer;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Longest side of the drag icon (pixels).
const ICON_PX: f64 = 160.0;

/// The image at screen point `p`, if the topmost element there is an image.
pub fn image_at(canvas: &CanvasWidget, p: Vec2) -> Option<Item> {
    let world = canvas.screen_to_world(p);
    let id = canvas
        .imp_board_snapshot()
        .hit_test(world, canvas.hit_tolerance())?;
    canvas.item(id).filter(|it| it.as_image().is_some())
}

pub fn install(canvas: &CanvasWidget) {
    let source = gtk::DragSource::new();
    source.set_button(gdk::BUTTON_PRIMARY);
    source.set_actions(gdk::DragAction::COPY);

    // Alt has to be held at the press; `prepare` runs later, once the pointer has moved.
    let alt_at_press = Rc::new(Cell::new(false));
    let alt = alt_at_press.clone();
    source.connect_begin(move |g, _| {
        alt.set(
            g.current_event_state()
                .contains(gdk::ModifierType::ALT_MASK),
        );
    });

    let w = canvas.downgrade();
    source.connect_prepare(move |source, x, y| {
        let canvas = w.upgrade()?;
        if !alt_at_press.get() {
            return None;
        }
        let item = image_at(&canvas, Vec2::new(x, y))?;
        let content = content_for(&canvas, &item)?;
        if let Some((icon, hot)) = drag_icon(&canvas, &item, Vec2::new(x, y)) {
            source.set_icon(Some(&icon), hot.0, hot.1);
        }
        Some(content)
    });

    canvas.add_controller(source);
}

/// What the drop target gets for `item` (see the module docs).
fn content_for(canvas: &CanvasWidget, item: &Item) -> Option<gdk::ContentProvider> {
    let Some(asset) = transfer::original_asset(item) else {
        return match super::copy::render(canvas, std::slice::from_ref(item)) {
            Ok(texture) => Some(gdk::ContentProvider::for_value(&texture.to_value())),
            Err(e) => {
                tracing::warn!("drag out: could not render the image: {e:#}");
                None
            }
        };
    };
    let mut parts = Vec::new();
    if let Some(file) = original_file(canvas, asset) {
        let files = gdk::FileList::from_array(&[gio::File::for_path(file)]);
        parts.push(gdk::ContentProvider::for_value(&files.to_value()));
    }
    if let Some((mime, bytes)) = super::copy::original_bytes(canvas, asset) {
        parts.push(gdk::ContentProvider::for_bytes(mime, &bytes));
    }
    if let Some(texture) = canvas.textures().get(asset) {
        parts.push(gdk::ContentProvider::for_value(&texture.to_value()));
    }
    (!parts.is_empty()).then(|| gdk::ContentProvider::new_union(&parts))
}

/// Write the original bytes of `asset` to the drag directory (unless already there).
fn original_file(canvas: &CanvasWidget, asset: &AssetId) -> Option<PathBuf> {
    let bytes = canvas.asset_bytes(asset)?;
    let dir = glib::user_runtime_dir().join("shaddowref-drag");
    let path = dir.join(format!("{asset}.{}", sniff_extension(&bytes)));
    match write_once(&dir, &path, &bytes) {
        Ok(()) => Some(path),
        Err(e) => {
            tracing::warn!("drag out: could not write {}: {e}", path.display());
            None
        }
    }
}

/// Write `bytes` to `path` via a temp file + rename, unless a file of that size is there
/// (the name is the content hash).
fn write_once(dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64) {
        return Ok(());
    }
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let tmp = dir.join(format!(".{}.tmp", std::process::id()));
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// A small picture of `item` (with its look) and the hotspot under the pointer `p`.
fn drag_icon(canvas: &CanvasWidget, item: &Item, p: Vec2) -> Option<(gdk::Paintable, (i32, i32))> {
    let bounds = item.bounds();
    let longest = bounds.width().max(bounds.height());
    if !(longest.is_finite() && longest > 0.0) {
        return None;
    }
    let camera = Camera::new(bounds.min, ICON_PX / longest);
    let size = bounds.size() * camera.zoom();
    let snapshot = gtk::Snapshot::new();
    draw_item(
        &snapshot,
        item,
        &canvas.textures(),
        &camera,
        gsk::ScalingFilter::Trilinear,
    );
    let paintable =
        snapshot.to_paintable(Some(&graphene::Size::new(size.x as f32, size.y as f32)))?;
    let hot = camera.world_to_screen(canvas.screen_to_world(p));
    let clamp = |v: f64, max: f64| v.clamp(0.0, max).round() as i32;
    Some((paintable, (clamp(hot.x, size.x), clamp(hot.y, size.y))))
}
