//! The Helix-style space-menu panel: a list of leader keys and what they do.

use gtk::prelude::*;
use gtk4 as gtk;
use shaddowref_core::keymap::{Action, KeyCombo};

pub fn build(entries: &[(KeyCombo, Action)]) -> gtk::Widget {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
    panel.add_css_class("leader-menu");
    // Clicks go through to the canvas (which closes the menu).
    panel.set_can_target(false);
    panel.set_visible(false);

    let title = gtk::Label::new(Some("Space"));
    title.add_css_class("title");
    title.set_xalign(0.0);
    panel.append(&title);

    // Board actions first, then a separator and the file actions (new, open, save, export …).
    let (files, board): (Vec<_>, Vec<_>) = entries.iter().partition(|(_, a)| a.is_file_action());
    panel.append(&rows(&board));
    if !files.is_empty() {
        let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
        sep.set_margin_top(6);
        sep.set_margin_bottom(6);
        panel.append(&sep);
        panel.append(&rows(&files));
    }
    panel.upcast()
}

fn rows(entries: &[&(KeyCombo, Action)]) -> gtk::Grid {
    let grid = gtk::Grid::builder()
        .column_spacing(14)
        .row_spacing(3)
        .build();
    for (row, (combo, action)) in entries.iter().enumerate() {
        let key = gtk::Label::new(Some(&combo.to_string()));
        key.add_css_class("key");
        key.set_xalign(0.0);
        let desc = gtk::Label::new(Some(action.description()));
        desc.set_xalign(0.0);
        grid.attach(&key, 0, row as i32, 1, 1);
        grid.attach(&desc, 1, row as i32, 1, 1);
    }
    grid
}
