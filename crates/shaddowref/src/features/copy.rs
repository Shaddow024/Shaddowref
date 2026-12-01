//! Copy the selection to the clipboard (`space y`, `ctrl+c`), and the content shared with
//! dragging an image out of the canvas (`features::drag_out`).
//!
//! - One unmodified image: its original bytes under their real MIME type (e.g. `image/jpeg`)
//!   plus the decoded texture, so browsers get the original file and image editors can take
//!   whatever format GDK converts the texture to.
//! - Anything else (several elements, notes/frames/arrows, a cropped/rotated/… image): a
//!   rendered texture, like PNG export. GDK serializes a texture to `image/png` (and other
//!   formats) lazily, on its own worker thread, when a program actually pastes it, so the
//!   UI thread never encodes a PNG.
//!
//! Pasting back into Shaddowref works through the normal import path. Note that it reads
//! `image/png` first, so a copied JPEG comes back as a PNG (a new asset).

use crate::canvas::CanvasWidget;
use gtk::{gdk, glib, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::{AssetId, Item};
use shaddowref_core::format::sniff_extension;
use shaddowref_core::transfer::{self, Transfer};

/// Largest side (pixels) of a rendered copy. Smaller than PNG export's limit: the
/// clipboard holds the whole texture in memory.
const MAX_COPY_PX: f64 = 8192.0;

pub fn run(canvas: &CanvasWidget) {
    // A selected frame brings its members, like moving it does.
    let selection =
        shaddowref_core::shapes::drag_targets(&canvas.imp_board_snapshot(), &canvas.selection()).0;
    let items: Vec<Item> = canvas
        .items()
        .into_iter()
        .filter(|i| selection.contains(&i.id))
        .collect();
    let refs: Vec<&Item> = items.iter().collect();
    let provider = match transfer::plan(&refs) {
        Transfer::Nothing => {
            tracing::info!("copy: nothing is selected");
            return;
        }
        Transfer::Original(asset) => original_content(canvas, &asset),
        Transfer::Render => match render(canvas, &items) {
            Ok(texture) => Some(gdk::ContentProvider::for_value(&texture.to_value())),
            Err(e) => {
                tracing::warn!("copy: could not render the selection: {e:#}");
                None
            }
        },
    };
    match provider {
        Some(p) => match canvas.clipboard().set_content(Some(&p)) {
            Ok(()) => tracing::info!("copied {} element(s) to the clipboard", items.len()),
            Err(e) => tracing::warn!("copy: setting the clipboard failed: {e}"),
        },
        None => tracing::warn!("copy: the image data is not available"),
    }
}

/// Render `items`: a lone (modified) image on its own at its source resolution, anything
/// else like PNG export (with margin and background).
pub fn render(canvas: &CanvasWidget, items: &[Item]) -> anyhow::Result<gdk::Texture> {
    let (texture, _) = match items {
        [item] if item.as_image().is_some() => {
            super::export::render_image(canvas, item, MAX_COPY_PX)?
        }
        _ => super::export::render(canvas, items, MAX_COPY_PX)?,
    };
    Ok(texture)
}

/// The original bytes of `asset` as `(mime, bytes)`, if known and of a recognised type.
pub fn original_bytes(
    canvas: &CanvasWidget,
    asset: &AssetId,
) -> Option<(&'static str, glib::Bytes)> {
    let bytes = canvas.asset_bytes(asset)?;
    let mime = transfer::image_mime(sniff_extension(&bytes))?;
    Some((mime, glib::Bytes::from_owned(bytes)))
}

/// Original bytes (under their MIME type) plus the texture of an unmodified image.
fn original_content(canvas: &CanvasWidget, asset: &AssetId) -> Option<gdk::ContentProvider> {
    let texture = canvas.textures().get(asset).cloned();
    let original = original_bytes(canvas, asset);
    let mut parts = Vec::new();
    // First, so its MIME type wins over the same type serialized from the texture.
    if let Some((mime, bytes)) = original {
        parts.push(gdk::ContentProvider::for_bytes(mime, &bytes));
    }
    if let Some(texture) = texture {
        parts.push(gdk::ContentProvider::for_value(&texture.to_value()));
    }
    (!parts.is_empty()).then(|| gdk::ContentProvider::new_union(&parts))
}
