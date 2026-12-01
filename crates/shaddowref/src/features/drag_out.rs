//! Drag an image out of the canvas into other programs: Alt + left-drag on an image.
//!
//! The canvas's own drag gesture (`canvas::input`) ignores Alt-presses on images, so this
//! `gtk::DragSource` gets the press. What the drop target receives:
//!
//! - An unmodified image: a file (`text/uri-list`, and the Flatpak file-transfer portal via
//!   `gdk::FileList`) with the original bytes, those bytes as `image/<type>`, and the texture.
//!   The file is `$XDG_RUNTIME_DIR/shaddowref-drag/<blake3>.<ext>`. It is written on a worker
//!   thread as soon as Alt is pressed on the image; if that hasn't finished when the drag
//!   starts, small files (≤ `SYNC_WRITE_MAX` bytes, a quick copy to tmpfs) are written right
//!   away and larger ones are offered as bytes/texture only (no file) for this drag. Without
//!   `$XDG_RUNTIME_DIR` no file is offered at all (never litter real disk). The files are left there: they're deduplicated by hash, some targets (e.g. browser uploads)
//!   read the file lazily after the drop, and `$XDG_RUNTIME_DIR` is cleared at logout.
//! - A cropped/rotated/flipped/grayscale image: only the rendered texture (GDK serializes it
//!   to `image/png` etc. on demand, off the UI thread). No file: writing one would mean
//!   encoding a PNG on the UI thread before the drag could start. Targets that only take
//!   files (file managers) refuse such a drop.
//!
//! Drops back onto our own canvas are ignored by `import::dnd`.

use crate::canvas::CanvasWidget;
use crate::canvas::render::draw_item;
use gtk::{gdk, gio, graphene, gsk, prelude::*};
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

/// Largest original written synchronously when a drag starts before the background write is done.
const SYNC_WRITE_MAX: usize = 4 * 1024 * 1024;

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
    let w = canvas.downgrade();
    source.connect_begin(move |g, seq| {
        let pressed = g
            .current_event_state()
            .contains(gdk::ModifierType::ALT_MASK);
        alt.set(pressed);
        // Start writing the drag file now, off the UI thread, so it's usually ready by `prepare`.
        if pressed
            && let Some(canvas) = w.upgrade()
            && let Some((x, y)) = g.point(seq)
            && let Some(item) = image_at(&canvas, Vec2::new(x, y))
            && let Some(asset) = transfer::original_asset(&item)
            && let Some(bytes) = canvas.asset_bytes(asset)
            && let Some((dir, path)) = drag_path(asset, &bytes)
        {
            gio::spawn_blocking(move || {
                if let Err(e) = write_once(&dir, &path, &bytes) {
                    tracing::warn!("drag out: could not write {}: {e}", path.display());
                }
            });
        }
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

/// Where the drag file for `asset` goes: `$XDG_RUNTIME_DIR/shaddowref-drag/<hash>.<ext>`.
/// `None` without a runtime dir.
fn drag_path(asset: &AssetId, bytes: &[u8]) -> Option<(PathBuf, PathBuf)> {
    let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("shaddowref-drag");
    let path = dir.join(format!("{asset}.{}", sniff_extension(bytes)));
    Some((dir, path))
}

/// The drag file for `asset`, if it's ready (or small enough to write right now).
fn original_file(canvas: &CanvasWidget, asset: &AssetId) -> Option<PathBuf> {
    let bytes = canvas.asset_bytes(asset)?;
    let (dir, path) = drag_path(asset, &bytes)?;
    if is_complete(&path, &bytes) {
        return Some(path);
    }
    if bytes.len() > SYNC_WRITE_MAX {
        tracing::debug!("drag out: file not written yet, offering the bytes only");
        return None;
    }
    match write_once(&dir, &path, &bytes) {
        Ok(()) => Some(path),
        Err(e) => {
            tracing::warn!("drag out: could not write {}: {e}", path.display());
            None
        }
    }
}

fn is_complete(path: &Path, bytes: &[u8]) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
}

/// Write `bytes` to `path` via a temp file + rename, unless a file of that size is there
/// (the name is the content hash).
fn write_once(dir: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if is_complete(path, bytes) {
        return Ok(());
    }
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".{}-{n}.tmp", std::process::id()));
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
