use super::input::Drag;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, prelude::*};
use gtk4 as gtk;
use shaddowref_core::board::{AssetId, Board, Item, ItemId};
use shaddowref_core::camera::Camera;
use shaddowref_core::config::{Color, Config};
use shaddowref_core::edit::{Corner, Preview};
use shaddowref_core::format::AssetBytes;
use shaddowref_core::geometry::{Rect, Vec2};
use shaddowref_core::history::{History, Revision};
use shaddowref_core::keymap::Keymap;
use shaddowref_core::leader::Leader;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;

/// Width of the highlight border shown while a drag hovers (pixels).
const DROP_BORDER_WIDTH: f32 = 3.0;
/// Side length of selection corner handles (pixels).
pub const HANDLE_SIZE: f64 = 9.0;
/// Extra margin when culling items outside the view (pixels).
const CULL_SLACK_PX: f64 = 48.0;
use crate::theme::accent;

fn grect(r: &Rect) -> graphene::Rect {
    graphene::Rect::new(
        r.min.x as f32,
        r.min.y as f32,
        r.width() as f32,
        r.height() as f32,
    )
}

fn outline(snapshot: &gtk::Snapshot, r: &Rect, width: f32, color: gdk::RGBA) {
    outline_rounded(snapshot, r, 0.0, width, color);
}

fn outline_rounded(snapshot: &gtk::Snapshot, r: &Rect, radius: f32, width: f32, color: gdk::RGBA) {
    snapshot.append_border(
        &gsk::RoundedRect::from_rect(grect(r), radius),
        &[width; 4],
        &[color; 4],
    );
}

/// Corner radius of the rubber-band selection box (pixels).
const RUBBER_RADIUS: f32 = 4.0;
/// Edge-handle bars of a lone selected frame: length and thickness (pixels).
const EDGE_HANDLE_LEN: f64 = 18.0;
const EDGE_HANDLE_THICK: f64 = 4.0;

/// Small accent bars at the middle of each edge of `r` (screen), marking a lone selected
/// frame's edge resize handles. Left out on edges too short to hold them next to the
/// corner handles.
fn draw_edge_handles(snapshot: &gtk::Snapshot, r: &Rect) {
    use shaddowref_core::edit::ResizeHandle;
    for h in ResizeHandle::EDGES {
        let horizontal = matches!(h, ResizeHandle::Top | ResizeHandle::Bottom);
        let edge_len = if horizontal { r.width() } else { r.height() };
        if edge_len < EDGE_HANDLE_LEN + 3.0 * HANDLE_SIZE {
            continue;
        }
        let size = if horizontal {
            Vec2::new(EDGE_HANDLE_LEN, EDGE_HANDLE_THICK)
        } else {
            Vec2::new(EDGE_HANDLE_THICK, EDGE_HANDLE_LEN)
        };
        let bar = Rect::from_origin_size(h.of(r) - size / 2.0, size);
        let rounded = gsk::RoundedRect::from_rect(grect(&bar), (EDGE_HANDLE_THICK / 2.0) as f32);
        snapshot.push_rounded_clip(&rounded);
        snapshot.append_color(&accent(1.0), &grect(&bar));
        snapshot.pop();
    }
}

#[derive(Default)]
pub struct CanvasWidget {
    pub board: RefCell<Board>,
    pub history: RefCell<History>,
    /// Selected items, in selection order.
    pub selection: RefCell<Vec<ItemId>>,
    /// Current primary-button drag (tool state).
    pub drag: RefCell<Drag>,
    /// Uncommitted transform shown while dragging, applied to `drag_ids`.
    pub preview: Cell<Option<Preview>>,
    /// Items a move/scale drag operates on, captured when the drag starts (so a selection
    /// change mid-drag, e.g. an import finishing, cannot retarget it).
    pub drag_ids: RefCell<Vec<ItemId>>,
    /// Draw `drag_ids` above everything during the drag (they will be raised on release).
    pub preview_on_top: Cell<bool>,
    /// Move drag: the dragged non-frame elements (they may join or leave frames).
    pub drag_members: RefCell<Vec<ItemId>>,
    /// Move drag: the frame under the pointer (excluding dragged frames).
    pub drop_frame: Cell<Option<ItemId>>,
    /// Move drag: F was pressed (odd number of times) — flips joining/leaving frames.
    pub frame_toggle: Cell<bool>,
    /// Move drag: top-left of the dragged items' bounds at the start (for Ctrl-snapping).
    pub move_origin: Cell<Option<Vec2>>,
    /// Move drag: the world point under the pointer at the press. The move delta is the
    /// world point under the pointer now minus this, so panning mid-drag (edge auto-scroll,
    /// wheel zoom) keeps the elements under the pointer.
    pub move_press: Cell<Option<Vec2>>,
    /// Any drag: the last pointer position (screen pixels, may be outside the widget).
    pub drag_pointer: Cell<Vec2>,
    /// Any drag: Ctrl is held (snap a move to the grid).
    pub drag_snap: Cell<bool>,
    /// Edge auto-scroll tick (`input::edge_scroll_tick`), while it runs.
    pub edge_tick: RefCell<Option<gtk::TickCallbackId>>,
    /// Frame-clock time (µs) of the last edge auto-scroll tick.
    pub edge_last: Cell<Option<i64>>,
    /// `space g` flipped the grid's visibility (runtime only; see `features::grid`).
    pub grid_toggled: Cell<bool>,
    /// Rubber-band rectangle in world coordinates while selecting.
    pub rubber: Cell<Option<Rect>>,
    /// Interactive crop mode (`features::crop`). Read it through `CanvasWidget::crop_session`,
    /// which drops a session whose image changed.
    pub crop: RefCell<Option<crate::features::crop::CropSession>>,
    pub camera: RefCell<Camera>,
    pub textures: RefCell<HashMap<AssetId, gdk::Texture>>,
    /// Original bytes of every image ever added this session (needed to save boards; kept for undo).
    pub assets: RefCell<HashMap<AssetId, AssetBytes>>,
    /// File the board was last opened from / saved to.
    pub file_path: RefCell<Option<PathBuf>>,
    /// Dirty regardless of history (e.g. restored from a recovery autosave).
    pub force_dirty: Cell<bool>,
    /// Revision last written to the recovery file.
    pub autosaved: Cell<Option<Revision>>,
    /// The user already confirmed closing with unsaved changes.
    pub close_confirmed: Cell<bool>,
    /// Bumped whenever the whole document is replaced (open/new/restore). Async work
    /// (saves, autosaves, imports) captures it and is ignored if the document changed.
    pub generation: Cell<u64>,
    /// A file operation (save/open/new/close prompt) is in progress; others are ignored.
    pub busy: Cell<bool>,
    /// A user save is being written (autosave waits).
    pub saving: Cell<bool>,
    /// This process wrote or restored the recovery file, so it may overwrite/delete it.
    pub owns_recovery: Cell<bool>,
    /// Called after anything the info bar shows may have changed (see `connect_state_changed`).
    pub state_listeners: RefCell<Vec<Box<dyn Fn()>>>,
    pub config: RefCell<Config>,
    pub keymap: RefCell<Keymap>,
    /// Last pointer position over the widget, in widget coordinates.
    pub pointer: Cell<Option<Vec2>>,
    pub leader: Cell<Leader>,
    /// The space-menu panel (child widget, bottom-right).
    pub menu: RefCell<Option<gtk::Widget>>,
    /// The in-place note editor (child widget), while a note is being edited.
    pub note_editor: RefCell<Option<crate::features::notes::Editor>>,
    /// The in-place frame title editor (child widget), while a frame title is being edited.
    pub frame_title_editor: RefCell<Option<crate::features::frames::TitleEditor>>,
    /// Arrow tool (`features::arrows`): the next primary drag draws an arrow.
    pub arrow_tool: Cell<bool>,
    /// An uncommitted shape shown while dragging (see `CanvasWidget::set_sketch`).
    pub sketch: RefCell<Option<Item>>,
    /// Grey boxes marking where in-flight imports will land (world rects). Transient UI state.
    pub placeholders: RefCell<Vec<(u64, Rect)>>,
    pub next_placeholder: Cell<u64>,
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
        crate::features::drag_out::install(&obj);

        let menu = super::leader_menu::build(self.keymap.borrow().leader_entries());
        menu.set_parent(&*obj);
        self.menu.replace(Some(menu));
    }

    fn dispose(&self) {
        if let Some(menu) = self.menu.take() {
            menu.unparent();
        }
        if let Some(editor) = self.note_editor.take() {
            editor.close();
        }
        if let Some(editor) = self.frame_title_editor.take() {
            editor.close();
        }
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
        // Pin the space menu to the bottom-right corner at its natural size.
        if let Some(menu) = self.menu.borrow().as_ref()
            && menu.should_layout()
        {
            let (_, nat_w, _, _) = menu.measure(gtk::Orientation::Horizontal, -1);
            let w = nat_w.min(width);
            let (_, nat_h, _, _) = menu.measure(gtk::Orientation::Vertical, w);
            let h = nat_h.min(height);
            menu.size_allocate(&gtk::Allocation::new(width - w, height - h, w, h), -1);
        }
        crate::features::notes::allocate_editor(&self.obj());
        crate::features::frames::allocate_editor(&self.obj());
        if self.pending_frame.get() && width > 0 && height > 0 {
            self.obj().frame_all();
        }
    }

    fn snapshot(&self, snapshot: &gtk::Snapshot) {
        let obj = self.obj();
        let viewport = obj.viewport();
        // Crop mode: its image is drawn last (uncropped, with the crop overlay) and the
        // selection is hidden.
        let crop = obj.crop_session();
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
        crate::features::grid::draw(
            snapshot,
            &config.canvas,
            self.grid_toggled.get(),
            &camera,
            viewport,
        );
        let visible = camera.visible_world_rect(viewport);
        let textures = self.textures.borrow();

        let selection = self.selection.borrow();
        let preview = self.preview.get();
        let drag_ids = self.drag_ids.borrow();
        // How an item is shown right now: with the drag preview if the drag targets it.
        // Notes being resized show their re-fitted height, as they will be committed.
        let previewed = |p: Preview, item: &Item| -> Item {
            let it = p.apply_to(item);
            if matches!(p, Preview::Scale { .. }) {
                crate::features::notes::fitted(&it)
            } else {
                it
            }
        };
        let to_screen = |r: Rect| -> Rect {
            Rect::from_origin_size(camera.world_to_screen(r.min), r.size() * camera.zoom())
        };

        // The note being edited (its editor widget shows the text).
        let editing = crate::features::notes::editing_item(&obj);
        let board = self.board.borrow();
        // Draw order: normally z-order; while a raising drag is in progress, its items last.
        let on_top = self.preview_on_top.get() && preview.is_some();
        let draw_order = board
            .items()
            .iter()
            .filter(|i| !on_top || !drag_ids.contains(&i.id))
            .chain(
                board
                    .items()
                    .iter()
                    .filter(|i| on_top && drag_ids.contains(&i.id)),
            );
        // Nesting depth of each frame (alternating box shades).
        let depths = shaddowref_core::frames::frame_depths(&board);
        let depth_of = |id| depths.get(&id).copied().unwrap_or(0);
        // An uncommitted shape (arrow being drawn, endpoint being dragged).
        let sketch = self.sketch.borrow();
        // The frame whose title is being edited (its entry shows the title).
        let title_editing = crate::features::frames::editing_id(&obj);
        // Cull with some slack: arrowheads and frame titles reach a bit outside the bounds.
        let slack = Vec2::new(CULL_SLACK_PX, CULL_SLACK_PX) / camera.zoom();
        let visible = Rect {
            min: visible.min - slack,
            max: visible.max + slack,
        };
        let shown_item = |item: &Item| -> Item {
            if let Some(s) = sketch.as_ref().filter(|s| s.id == item.id) {
                return s.clone();
            }
            match preview {
                Some(p) if drag_ids.contains(&item.id) => previewed(p, item),
                _ => item.clone(),
            }
        };
        for item in draw_order {
            if crop.as_ref().is_some_and(|s| s.id == item.id) {
                continue;
            }
            if editing.as_ref().is_some_and(|e| e.id == item.id) {
                continue; // drawn on top below
            }
            let mut shown_item = shown_item(item);
            if !shown_item.bounds().intersects(&visible) {
                continue;
            }
            if title_editing == Some(item.id)
                && let Some(f) = shown_item.as_frame_mut()
            {
                f.title.clear();
            }
            if crop.is_none() && selection.contains(&item.id) && item.as_arrow().is_some() {
                crate::features::arrows::draw_highlight(snapshot, &shown_item, &camera);
            }
            let depth = depth_of(item.id);
            super::render::draw_item(snapshot, &shown_item, &textures, &camera, filter, depth);
        }
        if let Some(s) = sketch.as_ref().filter(|s| board.item(s.id).is_none()) {
            super::render::draw_item(snapshot, s, &textures, &camera, filter, 0);
        }

        if let Some(item) = &editing {
            crate::features::notes::draw_editing(snapshot, item, &camera);
        }

        if let Some(session) = &crop {
            crate::features::crop::draw(
                snapshot,
                session,
                session.full.asset().and_then(|a| textures.get(a)),
                &camera,
                filter,
            );
        }

        // Selection: per-item outlines (arrows are highlighted along their line above), then
        // the group box with corner handles, or endpoint handles for a lone arrow.
        let selected_items: Vec<Item> = board
            .items()
            .iter()
            .filter(|i| crop.is_none() && selection.contains(&i.id))
            .map(&shown_item)
            .collect();
        for it in selected_items.iter().filter(|i| i.as_arrow().is_none()) {
            let r = to_screen(it.bounds());
            // Frames are rounded boxes: their outline follows the corners.
            let radius = if it.as_frame().is_some() {
                crate::features::frames::screen_radius(&r, camera.zoom())
            } else {
                0.0
            };
            outline_rounded(snapshot, &r, radius, 1.5, accent(1.0));
        }
        let group = selected_items
            .iter()
            .map(|i| to_screen(i.bounds()))
            .reduce(|a, b| a.union(&b));
        match (&selected_items[..], group) {
            _ if self.rubber.get().is_some() => {}
            ([arrow], _) if arrow.as_arrow().is_some() => {
                crate::features::arrows::draw_handles(snapshot, arrow, &camera);
            }
            (_, Some(group)) => {
                if selected_items.len() > 1 {
                    outline(snapshot, &group, 1.0, accent(0.6));
                }
                // A lone frame resizes freely: small accent bars mark its edge handles too.
                if let [frame] = &selected_items[..]
                    && frame.as_frame().is_some()
                {
                    draw_edge_handles(snapshot, &group);
                }
                for c in Corner::ALL {
                    let center = c.of(&group);
                    let h = Vec2::new(HANDLE_SIZE, HANDLE_SIZE);
                    let r = Rect::from_origin_size(center - h / 2.0, h);
                    snapshot.append_color(&gdk::RGBA::WHITE, &grect(&r));
                    outline(snapshot, &r, 1.0, accent(1.0));
                }
            }
            _ => {}
        }

        // Moving elements: highlight the frame they'll be in after the drop.
        let moving = matches!(*self.drag.borrow(), Drag::Move { moved: true, .. });
        if moving && let Some(f) = obj.drag_target_frame().and_then(|id| board.item(id)) {
            let r = to_screen(f.bounds());
            let radius = crate::features::frames::screen_radius(&r, camera.zoom());
            let rounded = gsk::RoundedRect::from_rect(grect(&r), radius);
            snapshot.push_rounded_clip(&rounded);
            snapshot.append_color(&accent(0.08), &grect(&r));
            snapshot.pop();
            snapshot.append_border(&rounded, &[3.0; 4], &[accent(0.95); 4]);
        }

        if let Some(r) = self.rubber.get() {
            let r = to_screen(r);
            let radius = RUBBER_RADIUS.min((r.width().min(r.height()) / 2.0) as f32);
            let rounded = gsk::RoundedRect::from_rect(grect(&r), radius);
            snapshot.push_rounded_clip(&rounded);
            snapshot.append_color(&accent(0.12), &grect(&r));
            snapshot.pop();
            outline_rounded(snapshot, &r, radius, 1.0, accent(0.9));
        }

        let placeholder_fill = gdk::RGBA::new(0.35, 0.35, 0.35, 0.85);
        let placeholder_edge = gdk::RGBA::new(0.55, 0.55, 0.55, 0.9);
        for (_, r) in self.placeholders.borrow().iter() {
            let tl = camera.world_to_screen(r.min);
            let size = camera.world_to_screen(r.max) - tl;
            let rect = graphene::Rect::new(tl.x as f32, tl.y as f32, size.x as f32, size.y as f32);
            let rounded = gsk::RoundedRect::from_rect(rect, 6.0);
            snapshot.push_rounded_clip(&rounded);
            snapshot.append_color(&placeholder_fill, &rect);
            snapshot.pop();
            snapshot.append_border(&rounded, &[1.5; 4], &[placeholder_edge; 4]);
        }

        if self.drop_hover.get() {
            let bounds = graphene::Rect::new(0.0, 0.0, viewport.x as f32, viewport.y as f32);
            snapshot.append_border(
                &gsk::RoundedRect::from_rect(bounds, 0.0),
                &[DROP_BORDER_WIDTH; 4],
                &[accent(0.8); 4],
            );
        }

        if let Some(view) = crate::features::notes::editor_view(&obj) {
            obj.snapshot_child(&view, snapshot);
        }
        if let Some(entry) = crate::features::frames::editor_widget(&obj) {
            obj.snapshot_child(&entry, snapshot);
        }

        if let Some(menu) = self.menu.borrow().as_ref() {
            obj.snapshot_child(menu, snapshot);
        }
    }
}
