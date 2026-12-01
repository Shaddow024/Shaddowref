//! The info bar at the top of the window. TODO: implement (file name, dirty star,
//! selection info, help button).

use crate::canvas::CanvasWidget;
use gtk::prelude::*;
use gtk4 as gtk;

pub fn build(_canvas: &CanvasWidget) -> gtk::Widget {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.add_css_class("info-bar");
    bar.upcast()
}
