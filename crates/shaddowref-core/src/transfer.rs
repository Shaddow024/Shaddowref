//! What to hand to other programs when copying (`ctrl+c`) or dragging elements out.
//!
//! An unmodified image is passed on as its original file bytes, so nothing is lost or
//! re-encoded. Anything else (several elements, notes/frames/arrows, an image with a
//! changed [`Look`](crate::board::Look)) has to be rendered first.

use crate::board::{AssetId, Item, ItemKind};
use crate::image_name::drag_file_name;

/// How to transfer a set of elements.
#[derive(Debug, Clone, PartialEq)]
pub enum Transfer {
    /// Nothing to transfer.
    Nothing,
    /// One unmodified image: pass on its original bytes.
    Original(AssetId),
    /// Render the elements to an image.
    Render,
}

/// Decide how to transfer `items` (e.g. the selection).
pub fn plan(items: &[&Item]) -> Transfer {
    match items {
        [] => Transfer::Nothing,
        [item] => original_asset(item).map_or(Transfer::Render, |a| Transfer::Original(a.clone())),
        _ => Transfer::Render,
    }
}

/// The asset of an image shown exactly as imported (no crop, rotation, flip or grayscale).
/// Its scale doesn't matter: the original has the full resolution anyway.
pub fn original_asset(item: &Item) -> Option<&AssetId> {
    match &item.kind {
        ItemKind::Image(img) if img.look == Default::default() => Some(&img.asset),
        _ => None,
    }
}

/// MIME type for an image file extension as returned by
/// [`sniff_extension`](crate::format::sniff_extension); `None` for unknown data.
pub fn image_mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tiff" => "image/tiff",
        _ => return None,
    })
}

/// The file an image becomes when it is dragged out as a file: `<drag dir>/<key>/<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DragFile {
    /// Directory name: the asset hash for an unmodified image; for an edited one a hash of
    /// the asset and its look, so different looks of the same image don't collide.
    pub key: String,
    /// File name (see [`drag_file_name`]).
    pub name: String,
    /// Whether the file is a rendered PNG of a changed look rather than the original bytes.
    pub edited: bool,
}

/// The drag file for image `item`. `original_ext` is the sniffed extension of its original
/// bytes ([`sniff_extension`](crate::format::sniff_extension)); an unmodified image needs it
/// (`None` → no file), an edited one is always a PNG. `None` for anything but an image.
pub fn drag_file(item: &Item, original_ext: Option<&str>) -> Option<DragFile> {
    let ItemKind::Image(img) = &item.kind else {
        return None;
    };
    let hash = img.asset.as_str();
    let name = img.name.as_deref();
    if img.look == Default::default() {
        let ext = original_ext?;
        return Some(DragFile {
            key: hash.to_owned(),
            name: drag_file_name(name, hash, ext, false),
            edited: false,
        });
    }
    let look = serde_json::to_string(&img.look).unwrap_or_else(|_| format!("{:?}", img.look));
    let key = blake3::hash(format!("{hash}\n{look}").as_bytes())
        .to_hex()
        .to_string();
    Some(DragFile {
        key,
        name: drag_file_name(name, hash, "png", true),
        edited: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{ItemId, Look};
    use crate::geometry::{Rect, Vec2};

    fn image(id: u64, look: Look) -> Item {
        let mut item = Item::image(
            ItemId(id),
            AssetId::from_bytes(&id.to_le_bytes()),
            Vec2::ZERO,
            Vec2::new(10.0, 10.0),
        );
        if let Some(img) = item.as_image_mut() {
            img.look = look;
            img.scale = 0.5;
        }
        item
    }

    #[test]
    fn nothing_selected_transfers_nothing() {
        assert_eq!(plan(&[]), Transfer::Nothing);
    }

    #[test]
    fn single_unmodified_image_transfers_original() {
        let item = image(1, Look::default());
        let asset = item.asset().cloned().unwrap();
        assert_eq!(plan(&[&item]), Transfer::Original(asset));
    }

    #[test]
    fn modified_image_is_rendered() {
        let looks = [
            Look {
                quarter_turns: 1,
                ..Look::default()
            },
            Look {
                flip_h: true,
                ..Look::default()
            },
            Look {
                flip_v: true,
                ..Look::default()
            },
            Look {
                grayscale: true,
                ..Look::default()
            },
            Look {
                crop: Some(Rect::from_origin_size(Vec2::ZERO, Vec2::new(0.5, 0.5))),
                ..Look::default()
            },
        ];
        for look in looks {
            let item = image(1, look);
            assert_eq!(plan(&[&item]), Transfer::Render, "{look:?}");
            assert_eq!(original_asset(&item), None);
        }
    }

    #[test]
    fn several_items_are_rendered() {
        let (a, b) = (image(1, Look::default()), image(2, Look::default()));
        assert_eq!(plan(&[&a, &b]), Transfer::Render);
    }

    #[test]
    fn other_kinds_are_rendered() {
        let note = Item::note(ItemId(1), Vec2::ZERO, "hi", Vec2::new(100.0, 40.0));
        assert_eq!(plan(&[&note]), Transfer::Render);
        assert_eq!(original_asset(&note), None);
    }

    #[test]
    fn unmodified_image_drags_its_original_file() {
        let mut item = image(1, Look::default());
        let hash = item.asset().unwrap().as_str().to_owned();
        let file = drag_file(&item, Some("jpg")).unwrap();
        assert_eq!(file.key, hash);
        assert_eq!(file.name, format!("{hash}.jpg"));
        assert!(!file.edited);
        item.as_image_mut().unwrap().name = Some("forest.jpeg".into());
        assert_eq!(drag_file(&item, Some("jpg")).unwrap().name, "forest.jpeg");
        // Without knowing the original's format there is no file.
        assert_eq!(drag_file(&item, None), None);
    }

    #[test]
    fn edited_image_drags_a_png_keyed_by_its_look() {
        let turned = Look {
            quarter_turns: 1,
            ..Look::default()
        };
        let gray = Look {
            grayscale: true,
            ..Look::default()
        };
        let mut a = image(1, turned);
        a.as_image_mut().unwrap().name = Some("forest.jpg".into());
        let hash = a.asset().unwrap().as_str().to_owned();
        let fa = drag_file(&a, None).unwrap();
        assert!(fa.edited);
        assert_eq!(fa.name, "forest (edited).png");
        assert_ne!(fa.key, hash);
        // Same image and look → same key; another look → another key.
        assert_eq!(
            drag_file(&image(1, turned), Some("jpg")).unwrap().key,
            fa.key
        );
        assert_ne!(drag_file(&image(1, gray), None).unwrap().key, fa.key);
        // The same look on another image → another key.
        assert_ne!(drag_file(&image(2, turned), None).unwrap().key, fa.key);
    }

    #[test]
    fn only_images_have_drag_files() {
        let note = Item::note(ItemId(1), Vec2::ZERO, "hi", Vec2::new(100.0, 40.0));
        assert_eq!(drag_file(&note, Some("png")), None);
    }

    #[test]
    fn mime_types_for_sniffed_extensions() {
        assert_eq!(image_mime("png"), Some("image/png"));
        assert_eq!(image_mime("jpg"), Some("image/jpeg"));
        assert_eq!(image_mime("webp"), Some("image/webp"));
        assert_eq!(image_mime("gif"), Some("image/gif"));
        assert_eq!(image_mime("bmp"), Some("image/bmp"));
        assert_eq!(image_mime("tiff"), Some("image/tiff"));
        assert_eq!(image_mime("bin"), None);
    }
}
