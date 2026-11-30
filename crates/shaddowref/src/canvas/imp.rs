use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::{AssetId, Board};
use shaddowref_core::camera::Camera;
use shaddowref_core::config::{Color, Config};
use shaddowref_core::geometry::Vec2;
use shaddowref_core::keymap::Keymap;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// Width of the highlight border shown while a drag hovers (pixels).
const DROP_BORDER_WIDTH: f32 = 3.0;

#[derive(Default)]
pub struct CanvasWidget {
    pub board: RefCell<Board>,
    pub camera: RefCell<Camera>,
    pub textures: RefCell<HashMap<AssetId, gdk::Texture>>,
    pub config: RefCell<Config>,
    pub keymap: RefCell<Keymap>,
    /// Last pointer position over the widget, in widget coordinates.
    pub pointer: Cell<Option<Vec2>>,
    pub space_held: Cell<bool>,
    /// Drag offset already applied during the current pan gesture.
    pub drag_applied: Cell<Vec2>,
    /// Scale already applied during the current pinch gesture.
    pub pinch_applied: Cell<f64>,
    /// `frame_all` was requested before the widget had a size.
    pub pending_frame: Cell<bool>,
    /// A drag is hovering over the canvas.
    pub drop_hover: Cell<bool>,
    pub keep_alive: RefCell<Vec<glib::Object>>,
}

#[glib::object_subclass]
impl ObjectSubclass for CanvasWidget {
    const NAME: &'static str = "ShaddowrefCanvas";
    type Type = super::CanvasWidget;
    type ParentType = gtk::Widget;

    fn class_init(klass: &mut Self::Class) {
        klass.set_css_name("canvas");
    }
}

impl ObjectImpl for CanvasWidget {
    fn constructed(&self) {
        self.parent_constructed();
        let obj = self.obj();
        obj.set_focusable(true);
        obj.set_focus_on_click(true);
        obj.set_hexpand(true);
        obj.set_vexpand(true);
        obj.set_overflow(gtk::Overflow::Hidden);
        super::input::install(&obj);
        crate::import::dnd::install(&obj);
    }
}

fn rgba(c: Color) -> gdk::RGBA {
    gdk::RGBA::new(
        c.r as f32 / 255.0,
        c.g as f32 / 255.0,
        c.b as f32 / 255.0,
        c.a as f32 / 255.0,
    )
}

impl WidgetImpl for CanvasWidget {
    fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
        self.parent_size_allocate(width, height, baseline);
        if self.pending_frame.get() && width > 0 && height > 0 {
            self.obj().frame_all();
        }
    }

    fn snapshot(&self, snapshot: &gtk::Snapshot) {
        let obj = self.obj();
        let viewport = obj.viewport();
        let config = self.config.borrow();

        snapshot.append_color(
            &rgba(config.canvas.background),
            &graphene::Rect::new(0.0, 0.0, viewport.x as f32, viewport.y as f32),
        );

        let filter = if config.canvas.smooth_scaling {
            gsk::ScalingFilter::Trilinear
        } else {
            gsk::ScalingFilter::Nearest
        };
        let camera = self.camera.borrow();
        let visible = camera.visible_world_rect(viewport);
        let textures = self.textures.borrow();

        for item in self.board.borrow().items() {
            let bounds = item.bounds();
            if !bounds.intersects(&visible) {
                continue;
            }
            let tl = camera.world_to_screen(bounds.min);
            let size: Vec2 = camera.world_to_screen(bounds.max) - tl;
            let rect = graphene::Rect::new(tl.x as f32, tl.y as f32, size.x as f32, size.y as f32);
            match textures.get(&item.asset) {
                Some(tex) => snapshot.append_scaled_texture(tex, filter, &rect),
                // Not decoded yet / missing: draw a neutral placeholder.
                None => snapshot.append_color(&gdk::RGBA::new(0.3, 0.3, 0.3, 1.0), &rect),
            }
        }

        if self.drop_hover.get() {
            let bounds = graphene::Rect::new(0.0, 0.0, viewport.x as f32, viewport.y as f32);
            let accent = gdk::RGBA::new(0.35, 0.6, 1.0, 0.8);
            snapshot.append_border(
                &gsk::RoundedRect::from_rect(bounds, 0.0),
                &[DROP_BORDER_WIDTH; 4],
                &[accent; 4],
            );
        }
    }
}
