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
    // One grid, so the key column lines up across both groups.
    let (files, board): (Vec<_>, Vec<_>) = entries.iter().partition(|(_, a)| a.is_file_action());
    let grid = gtk::Grid::builder()
        .column_spacing(14)
        .row_spacing(3)
        .build();
    let mut row = 0;
    for (combo, action) in &board {
        add_row(&grid, row, combo, *action);
        row += 1;
    }
    if !files.is_empty() && !board.is_empty() {
        let sep = gtk::Separator::new(gtk::Orientation::Horizontal);
        sep.set_margin_top(4);
        sep.set_margin_bottom(4);
        grid.attach(&sep, 0, row, 2, 1);
        row += 1;
    }
    for (combo, action) in &files {
        add_row(&grid, row, combo, *action);
        row += 1;
    }
    panel.append(&grid);
    panel.upcast()
}

fn add_row(grid: &gtk::Grid, row: i32, combo: &KeyCombo, action: Action) {
    let key = gtk::Label::new(Some(&combo.to_string()));
    key.add_css_class("key");
    key.set_xalign(0.0);
    let desc = gtk::Label::new(Some(action.description()));
    desc.set_xalign(0.0);
    grid.attach(&key, 0, row, 1, 1);
    grid.attach(&desc, 1, row, 1, 1);
}
