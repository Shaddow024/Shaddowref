//! Drawing board elements. Shared by the canvas and PNG export.
//! [`draw_item`] dispatches on the element type; add new kinds there.

use gtk::{gdk, graphene, gsk, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::{AssetId, Item, ItemKind};
use shaddowref_core::camera::Camera;
use std::collections::HashMap;

/// Rec. 709 luma as a GSK colour matrix (rows = input channel contributions to r, g, b, a).
fn grayscale_matrix() -> graphene::Matrix {
    graphene::Matrix::from_float([
        0.2126, 0.2126, 0.2126, 0.0, //
        0.7152, 0.7152, 0.7152, 0.0, //
        0.0722, 0.0722, 0.0722, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ])
}

/// Draw any element through `camera`. `depth` is a frame's nesting depth
/// (`shaddowref_core::frames::frame_depth`; it picks the box shade), ignored for other kinds.
pub fn draw_item(
    snapshot: &gtk::Snapshot,
    item: &Item,
    textures: &HashMap<AssetId, gdk::Texture>,
    camera: &Camera,
    filter: gsk::ScalingFilter,
    depth: usize,
) {
    match &item.kind {
        ItemKind::Image(img) => {
            draw_image(snapshot, item, textures.get(&img.asset), camera, filter)
        }
        ItemKind::Note(_) => crate::features::notes::draw(snapshot, item, camera),
        ItemKind::Frame(_) => crate::features::frames::draw(snapshot, item, camera, depth),
        ItemKind::Arrow(_) => crate::features::arrows::draw(snapshot, item, camera),
    }
}

/// Draw an image item (in world space) through `camera`. `texture` = `None` draws a grey
/// stand-in. Does nothing for other kinds of items.
pub fn draw_image(
    snapshot: &gtk::Snapshot,
    item: &Item,
    texture: Option<&gdk::Texture>,
    camera: &Camera,
    filter: gsk::ScalingFilter,
) {
    let Some(img) = item.as_image() else {
        return;
    };
    let zoom = camera.zoom();
    let center = camera.world_to_screen(item.bounds().center());
    let local = img.local_size() * zoom; // cropped, unrotated size on screen
    let look = img.look;
    let (lw, lh) = (local.x as f32, local.y as f32);

    snapshot.save();
    // Points in local space: move to the center, flip, rotate, then place on screen.
    snapshot.translate(&graphene::Point::new(center.x as f32, center.y as f32));
    snapshot.rotate(f32::from(look.quarter_turns) * 90.0);
    snapshot.scale(
        if look.flip_h { -1.0 } else { 1.0 },
        if look.flip_v { -1.0 } else { 1.0 },
    );
    snapshot.translate(&graphene::Point::new(-lw / 2.0, -lh / 2.0));

    if look.grayscale {
        snapshot.push_color_matrix(&grayscale_matrix(), &graphene::Vec4::zero());
    }
    let visible = graphene::Rect::new(0.0, 0.0, lw, lh);
    match texture {
        Some(tex) => {
            // Draw the whole texture so that the crop region lands exactly on `visible`.
            let crop = look.crop_or_full();
            let full_w = local.x / crop.width();
            let full_h = local.y / crop.height();
            let full = graphene::Rect::new(
                (-crop.min.x * full_w) as f32,
                (-crop.min.y * full_h) as f32,
                full_w as f32,
                full_h as f32,
            );
            snapshot.push_clip(&visible);
            snapshot.append_scaled_texture(tex, filter, &full);
            snapshot.pop();
        }
        None => snapshot.append_color(&gdk::RGBA::new(0.3, 0.3, 0.3, 1.0), &visible),
    }
    if look.grayscale {
        snapshot.pop();
    }
    snapshot.restore();
}
