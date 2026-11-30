//! "Open recent" picker: a small keyboard-driven list of recent boards.
//! Arrows + Enter, or `1`–`9` to pick directly; Escape closes it.

use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use std::path::PathBuf;
use std::rc::Rc;

pub fn show(parent: &gtk::Window, boards: Vec<PathBuf>, on_pick: impl Fn(PathBuf) + 'static) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .decorated(false)
        .resizable(false)
        .title("Open recent")
        .default_width(520)
        .build();
    window.add_css_class("recent-picker");

    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.add_css_class("leader-menu");
    let title = gtk::Label::new(Some("Open recent"));
    title.add_css_class("title");
    title.set_xalign(0.0);
    content.append(&title);

    if boards.is_empty() {
        let empty = gtk::Label::new(Some("No recent boards yet."));
        empty.set_xalign(0.0);
        content.append(&empty);
    }

    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Browse);
    for (i, path) in boards.iter().enumerate() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let key = gtk::Label::new(Some(&if i < 9 {
            (i + 1).to_string()
        } else {
            " ".into()
        }));
        key.add_css_class("key");
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name_label = gtk::Label::new(Some(&name));
        name_label.set_xalign(0.0);
        let dir = gtk::Label::new(
            path.parent()
                .map(|d| d.to_string_lossy().into_owned())
                .as_deref(),
        );
        dir.add_css_class("dim-label");
        dir.set_xalign(0.0);
        dir.set_hexpand(true);
        dir.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        row.append(&key);
        row.append(&name_label);
        row.append(&dir);
        list.append(&row);
    }
    content.append(&list);
    window.set_child(Some(&content));

    let boards = Rc::new(boards);
    let on_pick = Rc::new(on_pick);
    let pick = {
        let window = window.downgrade();
        let boards = boards.clone();
        move |index: usize| {
            if let Some(w) = window.upgrade() {
                w.close();
            }
            if let Some(path) = boards.get(index) {
                on_pick(path.clone());
            }
        }
    };
    let pick = Rc::new(pick);

    {
        let pick = pick.clone();
        list.connect_row_activated(move |_, row| pick(row.index() as usize));
    }

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let window = window.downgrade();
        let pick = pick.clone();
        let count = boards.len();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(w) = window.upgrade() {
                    w.close();
                }
                return glib::Propagation::Stop;
            }
            if let Some(digit) = key.to_unicode().and_then(|c| c.to_digit(10))
                && (1..=9).contains(&digit)
                && (digit as usize) <= count
            {
                pick(digit as usize - 1);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    window.add_controller(keys);

    window.present();
    if let Some(first) = list.row_at_index(0) {
        list.select_row(Some(&first));
        first.grab_focus();
    }
}
