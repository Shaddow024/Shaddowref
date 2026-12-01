//! Export the board as a PNG (Space e).
//!
//! Exports the selection if anything is selected, otherwise every image. Rendering is at
//! 1 px per world unit, cropped to the content plus a margin, on the canvas background
//! colour; huge boards are scaled down uniformly to fit [`MAX_PX`].

use crate::canvas::CanvasWidget;
use crate::canvas::render::draw_image;
use anyhow::{Context, anyhow};
use gtk::{gdk, gio, glib, graphene, gsk, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::ImageItem;
use shaddowref_core::camera::Camera;
use shaddowref_core::config::Color;
use shaddowref_core::export::{ExportFrame, export_frame};
use std::path::PathBuf;

/// Empty space around the content (world units = pixels at native scale).
const MARGIN: f64 = 20.0;
/// Largest allowed side of the output image (pixels).
const MAX_PX: f64 = 16384.0;

pub fn run(canvas: &CanvasWidget) {
    if export_items(canvas).is_empty() {
        tracing::info!("export: the board is empty, nothing to export");
        show_message(canvas, "Nothing to export", "The board has no images.");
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
fn export_items(canvas: &CanvasWidget) -> Vec<ImageItem> {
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
    let content = items
        .iter()
        .map(ImageItem::bounds)
        .reduce(|a, b| a.union(&b))
        .ok_or_else(|| anyhow!("the board is empty"))?;
    let frame = export_frame(content, MARGIN, MAX_PX);
    // The renderer's camera can't zoom out further than MIN_ZOOM; below that the PNG would be cut off.
    if frame.scale < shaddowref_core::camera::MIN_ZOOM {
        anyhow::bail!(
            "the board is too large to export (it would need to be scaled below {}%)",
            shaddowref_core::camera::MIN_ZOOM * 100.0
        );
    }
    if frame.downscaled() {
        tracing::info!(
            "export: content is too large, scaling down to {:.1}% ({}x{} px)",
            frame.scale * 100.0,
            frame.width,
            frame.height
        );
    }

    // GPU rendering has to happen on the UI thread; PNG encoding and writing don't.
    let texture = render_texture(canvas, &items, &frame)?;
    let target = path.clone();
    gio::spawn_blocking(move || std::fs::write(&target, texture.save_to_png_bytes()))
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
    Ok(())
}

fn render_texture(
    canvas: &CanvasWidget,
    items: &[ImageItem],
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
    for item in items {
        draw_image(&snapshot, item, textures.get(&item.asset), &camera, filter);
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
