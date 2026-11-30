//! Bytes → RGBA pixels. Pure Rust, runs on worker threads.

use image::imageops::FilterType;

pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    /// Straight (non-premultiplied) RGBA8, tightly packed.
    pub rgba: Vec<u8>,
}

/// Decode any supported format. Images larger than `max_dim` on either side are
/// downscaled to fit, keeping the aspect ratio.
pub fn decode(bytes: &[u8], max_dim: u32) -> anyhow::Result<DecodedImage> {
    let mut img = image::load_from_memory(bytes)?;
    let max_dim = max_dim.max(1);
    if img.width() > max_dim || img.height() > max_dim {
        img = img.resize(max_dim, max_dim, FilterType::Triangle);
    }
    let rgba = img.into_rgba8();
    Ok(DecodedImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Decode many images in parallel (blocking; call from a worker thread).
/// Images that fail to decode are logged and left out.
pub fn decode_all<K: Clone + Send + Sync + std::fmt::Display>(
    inputs: &[(K, &[u8])],
    max_dim: u32,
) -> Vec<(K, DecodedImage)> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = inputs.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = inputs
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    part.iter()
                        .filter_map(|(k, bytes)| match decode(bytes, max_dim) {
                            Ok(d) => Some((k.clone(), d)),
                            Err(e) => {
                                tracing::warn!("could not decode image {k}: {e:#}");
                                None
                            }
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Rgba, RgbaImage};
    use std::io::Cursor;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, Rgba([10, 20, 30, 128]));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn decodes_png_to_straight_rgba() {
        let d = decode(&png(3, 2), 100).unwrap();
        assert_eq!((d.width, d.height), (3, 2));
        assert_eq!(d.rgba.len(), 3 * 2 * 4);
        assert_eq!(&d.rgba[..4], &[10, 20, 30, 128]);
    }

    #[test]
    fn downscales_oversized_images_keeping_aspect() {
        let d = decode(&png(400, 100), 200).unwrap();
        assert_eq!((d.width, d.height), (200, 50));
    }

    #[test]
    fn decode_all_keeps_good_images_and_skips_bad_ones() {
        let a = png(2, 2);
        let b = png(3, 1);
        let inputs: Vec<(String, &[u8])> =
            vec![("a".into(), &a), ("bad".into(), b"nope"), ("b".into(), &b)];
        let mut out = decode_all(&inputs, 100);
        out.sort_by(|x, y| x.0.cmp(&y.0));
        let keys: Vec<&str> = out.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, vec!["a", "b"]);
        assert_eq!((out[1].1.width, out[1].1.height), (3, 1));
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode(b"definitely not an image", 100).is_err());
    }
}
