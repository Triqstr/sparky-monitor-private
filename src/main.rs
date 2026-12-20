mod monitor;
mod sensors;
mod settings;
mod widget;

use gtk4::Application;
use gtk4::prelude::*;

fn main() {
    let app = Application::builder()
        .application_id("org.triqstr.sparky-monitor")
        .build();

    app.connect_activate(|app| {
        widget::create_widget(app);
    });

    app.run();
}