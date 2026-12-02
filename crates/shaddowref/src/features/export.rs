//! Export the board as a PNG (Space e).
//!
//! Exports the selection if anything is selected, otherwise every image. Rendering is at
//! 1 px per world unit, cropped to the content plus a margin, on the canvas background
//! colour; huge boards are scaled down uniformly to fit [`MAX_PX`].

use crate::canvas::CanvasWidget;
use crate::canvas::render::draw_item;
use anyhow::{Context, anyhow};
use gtk::{gdk, gio, glib, graphene, gsk, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::Item;
use shaddowref_core::camera::Camera;
use shaddowref_core::config::Color;
use shaddowref_core::export::{ExportFrame, export_frame, export_frame_at};
use std::path::PathBuf;

/// Empty space around the content (world units = pixels at native scale).
const MARGIN: f64 = 20.0;
/// Largest allowed side of the output image (pixels).
const MAX_PX: f64 = 16384.0;

pub fn run(canvas: &CanvasWidget) {
    if export_items(canvas).is_empty() {
        tracing::info!("export: the board is empty, nothing to export");
        show_message(canvas, "Nothing to export", "The board is empty.");
        return;
    }
    let canvas = canvas.clone();
    glib::spawn_future_local(async move {
        let Some(path) = pick_path(&canvas).await else {
            return;
        };
        if let Err(e) = export_to(&canvas, path).await {
            tracing::error!("export failed: {e:#}");
            show_message(&canvas, "Could not export PNG", &format!("{e:#}"));
        }
    });
}

/// The selection, or every item if nothing is selected (bottom to top).
fn export_items(canvas: &CanvasWidget) -> Vec<Item> {
    let selection = canvas.selection();
    let items = canvas.items();
    if selection.is_empty() {
        items
    } else {
        items
            .into_iter()
            .filter(|i| selection.contains(&i.id))
            .collect()
    }
}

async fn export_to(canvas: &CanvasWidget, path: PathBuf) -> anyhow::Result<()> {
    // Re-read: the board may have changed while the dialog was open.
    let items = export_items(canvas);
    write_png(canvas, &items, path).await.map(|_| ())
}

/// Render `items` (bottom to top) at native resolution (scaled down to fit [`MAX_PX`] if
/// needed) and write them as a PNG file. Encoding and writing run off the UI thread.
/// Returns the frame that was rendered. Used by the export action and the IPC server.
/// Write via a temp file in the same directory + rename, so a failed write never leaves a
/// truncated file behind (and a symlink at `path` is replaced rather than followed).
fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    let tmp = dir.join(format!(".shaddowref-export-{}.tmp", std::process::id()));
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub async fn write_png(
    canvas: &CanvasWidget,
    items: &[Item],
    path: PathBuf,
) -> anyhow::Result<ExportFrame> {
    let (texture, frame) = render(canvas, items, MAX_PX)?;
    if frame.downscaled() {
        tracing::info!(
            "export: content is too large, scaling down to {:.1}% ({}x{} px)",
            frame.scale * 100.0,
            frame.width,
            frame.height
        );
    }
    let target = path.clone();
    gio::spawn_blocking(move || write_atomic(&target, &texture.save_to_png_bytes()))
        .await
        .map_err(|_| anyhow!("the writer thread panicked"))?
        .with_context(|| format!("writing {}", path.display()))?;
    tracing::info!(
        "exported {} image(s) as {}x{} px to {}",
        items.len(),
        frame.width,
        frame.height,
        path.display()
    );
    Ok(frame)
}

/// Render `items` (bottom to top) cropped to their bounds plus a margin, at 1 px per world
/// unit or scaled down so that neither side exceeds `max_px`. Must run on the UI thread
/// (GPU rendering); encode the texture elsewhere (`save_to_png_bytes`).
pub fn render(
    canvas: &CanvasWidget,
    items: &[Item],
    max_px: f64,
) -> anyhow::Result<(gdk::Texture, ExportFrame)> {
    let content = items
        .iter()
        .map(Item::bounds)
        .reduce(|a, b| a.union(&b))
        .ok_or_else(|| anyhow!("there is nothing to render"))?;
    let frame = export_frame(content, MARGIN, max_px);
    render_frame(canvas, items, frame)
}

/// Render one image item on its own (no margin) with its look applied, at the resolution
/// of its source pixels, scaled down so that neither side exceeds `max_px`. Used to copy or
/// drag out a cropped/rotated/flipped/grayscale image. UI thread only, like [`render`].
pub fn render_image(
    canvas: &CanvasWidget,
    item: &Item,
    max_px: f64,
) -> anyhow::Result<(gdk::Texture, ExportFrame)> {
    let img = item
        .as_image()
        .ok_or_else(|| anyhow!("the element is not an image"))?;
    let native = (1.0 / img.scale).min(shaddowref_core::camera::MAX_ZOOM);
    let frame = export_frame_at(item.bounds(), 0.0, native, max_px);
    render_frame(canvas, std::slice::from_ref(item), frame)
}

fn render_frame(
    canvas: &CanvasWidget,
    items: &[Item],
    frame: ExportFrame,
) -> anyhow::Result<(gdk::Texture, ExportFrame)> {
    // The renderer's camera can't zoom out further than MIN_ZOOM; below that the PNG would be cut off.
    if frame.scale < shaddowref_core::camera::MIN_ZOOM {
        anyhow::bail!(
            "the content is too large to render (it would need to be scaled below {}%)",
            shaddowref_core::camera::MIN_ZOOM * 100.0
        );
    }
    let texture = render_texture(canvas, items, &frame)?;
    Ok((texture, frame))
}

fn render_texture(
    canvas: &CanvasWidget,
    items: &[Item],
    frame: &ExportFrame,
) -> anyhow::Result<gdk::Texture> {
    let config = canvas.config();
    let filter = if config.canvas.smooth_scaling {
        gsk::ScalingFilter::Trilinear
    } else {
        gsk::ScalingFilter::Nearest
    };
    let textures = canvas.textures();
    let camera = Camera::new(frame.world.min, frame.scale);
    let viewport = graphene::Rect::new(0.0, 0.0, frame.width as f32, frame.height as f32);

    let snapshot = gtk::Snapshot::new();
    snapshot.append_color(&rgba(config.canvas.background), &viewport);
    // Frame shades by nesting among the exported elements (a frame exported without its
    // parent is drawn as top-level).
    let depths = shaddowref_core::board::Board::from_items(items.to_vec())
        .map(|b| shaddowref_core::frames::frame_depths(&b))
        .unwrap_or_default();
    for item in items {
        let depth = depths.get(&item.id).copied().unwrap_or(0);
        draw_item(&snapshot, item, &textures, &camera, filter, depth);
    }
    let node = snapshot
        .to_node()
        .ok_or_else(|| anyhow!("nothing was rendered"))?;
    let renderer = canvas
        .native()
        .and_then(|n| n.renderer())
        .ok_or_else(|| anyhow!("the window has no renderer"))?;
    Ok(renderer.render_texture(&node, Some(&viewport)))
}

fn rgba(c: Color) -> gdk::RGBA {
    gdk::RGBA::new(
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        c.a as f32 / 255.0,
    )
}

async fn pick_path(canvas: &CanvasWidget) -> Option<PathBuf> {
    let board = canvas.file_path();
    let stem = board
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "board".to_owned());

    let filter = gtk::FileFilter::new();
    filter.set_name(Some("PNG images"));
    filter.add_suffix("png");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);

    let dialog = gtk::FileDialog::builder()
        .title("Export PNG")
        .modal(true)
        .initial_name(format!("{stem}.png"))
        .filters(&filters)
        .default_filter(&filter)
        .build();
    if let Some(dir) = board.as_ref().and_then(|p| p.parent()) {
        dialog.set_initial_folder(Some(&gio::File::for_path(dir)));
    }
    let file = dialog.save_future(window_of(canvas).as_ref()).await.ok()?;
    let mut path = file.path()?;
    let is_png = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if !is_png {
        let mut name = path.file_name()?.to_os_string();
        name.push(".png");
        path.set_file_name(name);
    }
    Some(path)
}

fn window_of(canvas: &CanvasWidget) -> Option<gtk::Window> {
    canvas.root().and_downcast::<gtk::Window>()
}

fn show_message(canvas: &CanvasWidget, message: &str, detail: &str) {
    gtk::AlertDialog::builder()
        .modal(true)
        .message(message)
        .detail(detail)
        .build()
        .show(window_of(canvas).as_ref());
}
