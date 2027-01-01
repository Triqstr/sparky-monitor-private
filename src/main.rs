mod browser;
mod history;
mod monitor;
mod placement;
mod sensors;
mod settings;
mod update;
mod widget;

use std::cell::RefCell;

use gtk4::Application;
use gtk4::prelude::*;

fn main() {
    let app = Application::builder()
        .application_id("org.triqstr.sparky-monitor")
        .build();

    // Opening the app again shows the widget that is already running.
    let running = RefCell::new(None);
    app.connect_activate(move |app| {
        let mut running = running.borrow_mut();
        match running.as_ref() {
            Some(state) => widget::show_window(state),
            None => *running = Some(widget::create_widget(app)),
        }
    });

    app.run();

    // The old app must let go of its name before the new one starts.
    drop(app);
    update::restart_if_requested();
}
