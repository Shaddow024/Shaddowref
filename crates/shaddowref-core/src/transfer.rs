//! What to hand to other programs when copying (`ctrl+c`) or dragging elements out.
//!
//! An unmodified image is passed on as its original file bytes, so nothing is lost or
//! re-encoded. Anything else (several elements, notes/frames/arrows, an image with a
//! changed [`Look`](crate::board::Look)) has to be rendered first.

use crate::board::{AssetId, Item, ItemKind};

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
