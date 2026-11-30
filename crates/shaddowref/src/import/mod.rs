//! Getting images onto the board. M1: files from the command line.
//! M2 adds drag-and-drop, clipboard and URL fetching.

pub mod decode;

use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use gtk4 as gtk;
use shaddowref_core::board::AssetId;

/// A decoded image ready to become a texture. Built on a worker thread.
pub struct LoadedImage {
    pub asset: AssetId,
    pub decoded: decode::DecodedImage,
}

impl LoadedImage {
    pub fn texture(&self) -> gdk::Texture {
        let d = &self.decoded;
        gdk::MemoryTexture::new(
            d.width as i32,
            d.height as i32,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from(&d.rgba),
            d.width as usize * 4,
        )
        .upcast()
    }
}

fn read_and_decode(file: &gio::File, max_dim: u32) -> anyhow::Result<LoadedImage> {
    let (bytes, _etag) = file.load_contents(gio::Cancellable::NONE)?;
    let asset = AssetId::from_bytes(&bytes);
    let decoded = decode::decode(&bytes, max_dim)?;
    Ok(LoadedImage { asset, decoded })
}

/// Decode `files` in the background and add them to the canvas in order, then frame everything.
pub fn load_files(canvas: &CanvasWidget, files: Vec<gio::File>) {
    let max_dim = canvas.config().import.max_image_dimension;
    let canvas = canvas.clone();
    glib::spawn_future_local(async move {
        // Start every decode at once; collect in order so placement stays deterministic.
        let handles: Vec<_> = files
            .into_iter()
            .map(|f| {
                let name = f.parse_name().to_string();
                (
                    name,
                    gio::spawn_blocking(move || read_and_decode(&f, max_dim)),
                )
            })
            .collect();
        let mut added = 0;
        for (name, handle) in handles {
            match handle.await {
                Ok(Ok(img)) => {
                    canvas.add_image(&img);
                    added += 1;
                }
                Ok(Err(e)) => tracing::warn!("could not load {name}: {e:#}"),
                Err(_) => tracing::error!("decoder panicked on {name}"),
            }
        }
        if added > 0 {
            canvas.frame_all();
        }
    });
}
