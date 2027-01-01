use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gdk4_x11::X11Surface;
use gtk4::gdk::{ModifierType, RGBA};
use gtk4::{gio, glib};
use gtk4::prelude::*;
use gtk4::{
    AboutDialog, Align, Application, ApplicationWindow, Box as GtkBox, CheckButton, ColorButton,
    CssProvider, EventControllerKey, EventControllerMotion, Expander, GestureClick, GestureDrag, Label, ListBox, ListBoxRow,
    Orientation, PolicyType, ScrolledWindow, SelectionMode, SpinButton, Window,
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, MapState,
    StackMode,
};

use crate::browser::{self, Browser, Family};
use crate::history::{History, HistoryView, Sample};
use crate::monitor::{refresh_interval, Monitor};
use crate::placement::{Placement, Position};
use crate::sensors;
use crate::settings::Settings;
use crate::update;


const DONATE_URL: &str = "https://ko-fi.com/futureflow";

const HELP_TEXT: &str = concat!(
    "Ward's System Monitor — Help & Feature Guide\n",
    "\n",
    "OVERVIEW\n",
    "Ward's System Monitor is a small desktop system monitor. The main widget shows live CPU usage, RAM usage, and CPU temperature. It refreshes automatically.\n",
    "\n",
    "MAIN WIDGET\n",
    "• Shows CPU %, RAM, and temperature.\n",
    "• Drag it anywhere on the screen. It opens in the same place next time (X11 only).\n",
    "• Right-click it to open the menu.\n",
    "• Minimize hides it to the tray without losing its position; showing it again puts it back where it was.\n",
    "\n",
    "TRAY ICON\n",
    "• The widget lives in the tray, so it has no button on the panel (X11 only). If your desktop has no tray, the panel button stays so you can always get the widget back.\n",
    "• Left-click the tray icon to show or hide the widget. If another window covers it, the click brings it to the front.\n",
    "• Right-click the tray icon for Show / Hide, Settings, Help, Check for Updates, About, Donate, and Quit.\n",
    "\n",
    "RIGHT-CLICK MENU ON THE WIDGET\n",
    "• Minimize — hides the widget (keeps its position in memory).\n",
    "• Show — brings the widget back.\n",
    "• Processes — opens the Processes window.\n",
    "• History — opens graphs of the last 5 minutes.\n",
    "• Settings — opens the color settings window.\n",
    "• Help — opens this help window.\n",
    "• Check for Updates — looks on GitHub for a newer version. If there is one, you can install it from there. You need your password to install it.\n",
    "• About — shows version and description.\n",
    "• Donate — opens the Ko-fi page in your web browser.\n",
    "• Quit — closes Ward's System Monitor.\n",
    "\n",
    "PROCESSES WINDOW\n",
    "• Opens maximized as a standard window with minimize, maximize, and restore controls.\n",
    "• Shows every running program and background service, highest memory use first, and updates every 2 seconds. Parts of the Linux kernel itself are left out.\n",
    "• While the mouse pointer is over the list, the rows stay in place so nothing moves under your click. Move the pointer away to sort the list again.\n",
    "• Click a process to highlight it and its Safe To Kill or Don't Kill button. The highlight stays with that process when the list is sorted again. Highlighting never closes anything.\n",
    "• The Help expander explains how to read the window; click it to collapse or expand.\n",
    "• Columns: Process, Memory (RAM), Status, Action.\n",
    "• Each process row shows its PID, owner, and a plain-English description under its name.\n",
    "• Hover over column titles or rows for plain-English explanations.\n",
    "• Browser sub-processes show their role in parentheses: chrome (renderer), chrome (GPU), chrome (utility), Isolated Web Co (content #42), firefox (main).\n",
    "• Click an underlined PID to find out which tab it is. Linux doesn't know, but your browser does: the click brings the browser to the front and opens its own list of tabs with their PIDs (X11 only). Find the same PID there and double-click the tab to open it. If the lines jump around in Brave or Chrome, click the Process ID heading: that sorts them by PID, so they stay in place. One process can hold several tabs, and closing it stops them all.\n",
    "• Status meanings: Running (using CPU), Sleeping (waiting), Waiting for disk (I/O), Stopped (paused), Zombie (finished but not cleaned up), Idle (kernel thread), Dead (exiting).\n",
    "• Safe To Kill — the process belongs to you and is not a critical system or desktop process. Clicking asks you to confirm, then sends a polite termination signal (SIGTERM). Most apps close cleanly; some may ask to save work.\n",
    "• Don't Kill — Ward's System Monitor will not touch this process. This includes system processes, root-owned processes, kernel threads, your desktop session, this app itself, and its parent chain (terminal/shell).\n",
    "• The Action button is disabled for Don't Kill processes to prevent accidents.\n",
    "• After you confirm, the button shows Terminating… If the process is still open after 10 seconds, you can ask it again.\n",
    "• The status line near the top reports the result of the last action.\n",
    "• Scrolling is preserved while the list refreshes.\n",
    "• This view is otherwise read-only: it never changes process priorities or system settings.\n",
    "\n",
    "HISTORY WINDOW\n",
    "• Shows CPU, memory, and temperature as line graphs for the last 5 minutes, using your colors.\n",
    "• Point at a graph to see the readings at that moment.\n",
    "• Ward's System Monitor remembers these readings while it is running, even if this window is closed. They are not saved to a file.\n",
    "• A gap in a line means there was no reading.\n",
    "\n",
    "SETTINGS WINDOW\n",
    "• Background — choose the background color for the widget, right-click menu, Processes window, and History window.\n",
    "• Font — choose the text color for those same windows.\n",
    "• Help font size — choose the text size used in this Help window.\n",
    "• Always on top — keep the widget above other normal windows (X11 / XFCE only).\n",
    "• Changes apply immediately and are saved to your config file.\n",
    "• The Settings window itself keeps the normal system theme so its controls stay easy to read.\n",
    "\n",
    "KEYBOARD SHORTCUTS\n",
    "When the main widget, the Processes window, or the History window has focus:\n",
    "• Ctrl+plus (or Ctrl+=) — increase font size.\n",
    "• Ctrl+minus — decrease font size.\n",
    "• Ctrl+0 — reset font size to the default (11 pt).\n",
    "Font size is saved and applies to the widget, popover, Processes window, and History window.\n",
    "When the Help window has focus:\n",
    "• Ctrl+plus / Ctrl+minus — change the Help text size.\n",
    "• Ctrl+0 — reset the Help text size to the default (11 pt).\n",
    "The Help text size is saved separately as help_font_size.\n",
    "\n",
    "CONFIG FILE\n",
    "Settings are stored in:\n",
    "~/.config/sparky-monitor/settings.conf\n",
    "(or $XDG_CONFIG_HOME/sparky-monitor/settings.conf if set).\n",
    "It contains bg_color, fg_color, font_size, help_font_size, always_on_top, and position (once you have moved the widget). You can edit it manually if you like, then restart the app.\n",
    "\n",
    "SAFETY NOTES\n",
    "• Ward's System Monitor never kills Don't Kill processes.\n",
    "• Killing a process is permanent for that running instance; unsaved work may be lost. Use Safe To Kill only when you recognize the app and want it closed.\n",
    "• If a process ignores the polite signal, it may remain running; Ward's System Monitor does not force-kill (SIGKILL) to avoid data loss.\n",
    "• If no CPU sensor is found, the widget shows another sensor with its name in parentheses, such as Temperature (nvme). It shows N/A if there is no readable sensor.\n"
);

#[derive(Clone)]
pub struct AppState {
    window: ApplicationWindow,
    css_provider: CssProvider,
    settings: Rc<RefCell<Settings>>,
    settings_window: Rc<RefCell<Option<Window>>>,
    update_window: Rc<RefCell<Option<Window>>>,
    processes_window: Rc<RefCell<Option<Window>>>,
    history: Rc<RefCell<History>>,
    history_view: Rc<RefCell<Option<Rc<HistoryView>>>>,
    shown: Rc<Cell<bool>>,
    placement: Rc<RefCell<Option<Placement>>>,
    /// Whether the widget has a tray icon that the user can click.
    in_tray: Rc<Cell<bool>>,
}

pub fn create_widget(app: &Application) -> AppState {
    let settings_rc = Rc::new(RefCell::new(Settings::load()));

    let css_provider = CssProvider::new();
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &css_provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    {
        let s = settings_rc.borrow();
        apply_colors(
            &css_provider,
            &s.bg_color,
            &s.fg_color,
            s.font_size,
            s.help_font_size,
        );
    }

    let window = ApplicationWindow::builder()
        .application(app)
        .title("Ward's System Monitor")
        .default_width(245)
        .default_height(130)
        .decorated(false)
        .resizable(false)
        .build();
    window.add_css_class("sparky");

    let container = GtkBox::new(Orientation::Vertical, 7);
    container.set_margin_top(12);
    container.set_margin_bottom(12);
    container.set_margin_start(14);
    container.set_margin_end(14);

    let cpu = Label::new(Some("CPU: Starting..."));
    cpu.set_halign(Align::Start);

    let memory = Label::new(Some("RAM: Starting..."));
    memory.set_halign(Align::Start);

    let temperature = Label::new(Some("Temperature: N/A"));
    temperature.set_halign(Align::Start);

    container.append(&cpu);
    container.append(&memory);
    container.append(&temperature);

    window.set_child(Some(&container));

    let monitor = Rc::new(RefCell::new(Monitor::new()));

    let cpu_label = cpu.clone();
    let memory_label = memory.clone();
    let temperature_label = temperature.clone();
    let monitor_ref = Rc::clone(&monitor);

    let history = Rc::new(RefCell::new(History::default()));
    let history_view: Rc<RefCell<Option<Rc<HistoryView>>>> = Rc::new(RefCell::new(None));
    let history_ref = Rc::clone(&history);
    let history_view_ref = Rc::clone(&history_view);

    glib::timeout_add_local(refresh_interval(), move || {
        let mut monitor = monitor_ref.borrow_mut();
        monitor.refresh();

        cpu_label.set_text(&format!("CPU: {:.1}%", monitor.cpu_usage()));
        memory_label.set_text(&format!("RAM: {}", monitor.memory_display()));

        let temperature = sensors::read_temperature();
        let temperature_text = temperature
            .as_ref()
            .map(|reading| match &reading.other_sensor {
                None => format!("Temperature: {:.1} °C", reading.celsius),
                Some(name) => format!("Temperature ({name}): {:.1} °C", reading.celsius),
            })
            .unwrap_or_else(|| "Temperature: N/A".to_string());

        temperature_label.set_text(&temperature_text);

        // Kept even while the History window is closed, so that it can show
        // what happened before it was opened.
        let sample = Sample {
            at: Instant::now(),
            cpu: monitor.cpu_usage(),
            memory: monitor.memory_used(),
            celsius: temperature.as_ref().map(|reading| reading.celsius),
        };
        history_ref.borrow_mut().add(
            sample,
            monitor.memory_total(),
            temperature.and_then(|reading| reading.other_sensor),
        );
        if let Some(view) = history_view_ref.borrow().as_ref() {
            view.update();
        }

        glib::ControlFlow::Continue
    });

    let state = AppState {
        window: window.clone(),
        css_provider: css_provider.clone(),
        settings: Rc::clone(&settings_rc),
        settings_window: Rc::new(RefCell::new(None)),
        update_window: Rc::new(RefCell::new(None)),
        processes_window: Rc::new(RefCell::new(None)),
        history,
        history_view,
        shown: Rc::new(Cell::new(true)),
        placement: Rc::new(RefCell::new(None)),
        in_tray: Rc::new(Cell::new(false)),
    };

    // Apply always-on-top after the window is mapped. The WM ignores
    // _NET_WM_STATE messages for windows that haven't been mapped yet,
    // so connect_realize is too early. connect_map also fires again
    // after minimize()/present(), which re-applies the state.
    {
        let state_for_map = state.clone();
        window.connect_map(move |_| {
            apply_always_on_top(&state_for_map);
            apply_taskbar_button(&state_for_map);
        });
    }

    attach_font_shortcuts(&window, &state);

    let click = GestureClick::new();
    click.set_button(3);

    let window_for_menu = window.clone();
    let state_for_popover = state.clone();

    click.connect_pressed(move |_, _, _, _| {
        let popover = gtk4::Popover::new();
        popover.add_css_class("sparky");
        let menu = GtkBox::new(Orientation::Vertical, 4);

        for (label, action) in [
            ("Minimize", "minimize"),
            ("Show", "show"),
            ("Processes", "processes"),
            ("History", "history"),
            ("Settings", "settings"),
            ("Help", "help"),
            ("Check for Updates", "update"),
            ("About", "about"),
            ("♥ Donate", "donate"),
            ("Quit", "quit"),
        ] {
            let button = gtk4::Button::with_label(label);

            let popover_for_button = popover.clone();
            let state_for_button = state_for_popover.clone();

            button.connect_clicked(move |_| {
                match action {
                    "minimize" => hide_window(&state_for_button),
                    "show" => show_window(&state_for_button),
                    "processes" => open_processes(&state_for_button),
                    "history" => open_history(&state_for_button),
                    "settings" => open_settings(&state_for_button),
                    "help" => show_help(&state_for_button),
                    "update" => open_update(&state_for_button),
                    "about" => show_about(&state_for_button.window),
                    "donate" => open_donate_page(),
                    "quit" => {
                        if let Some(app) = state_for_button.window.application() {
                            app.quit();
                        }
                    }
                    _ => {}
                }

                popover_for_button.popdown();
            });

            menu.append(&button);
        }

        popover.set_child(Some(&menu));
        // Beside the widget, the menu can slide up or down to stay on screen.
        // Above or below it, the menu doesn't open at all if it is too tall.
        popover.set_position(gtk4::PositionType::Right);
        popover.set_parent(&window_for_menu);
        popover.popup();
    });

    attach_drag_to_move(&window);

    // Closing the widget itself quits the app, even if other windows are open.
    let state_for_close = state.clone();
    window.connect_close_request(move |win| {
        remember_position_before_closing(&state_for_close);
        if let Some(app) = win.application() {
            app.quit();
        }
        glib::Propagation::Proceed
    });

    setup_tray(state.clone());

    window.add_controller(click);
    window.present();

    keep_position(&state);
    let state_for_shutdown = state.clone();
    app.connect_shutdown(move |_| remember_position_before_closing(&state_for_shutdown));

    state
}

/// Puts the widget back where the user last left it, and remembers it when
/// they move it.
fn keep_position(state: &AppState) {
    let Some(placement) = window_xid(&state.window).and_then(|xid| Placement::new(xid).ok()) else {
        return;
    };
    *state.placement.borrow_mut() = Some(placement);

    let state = state.clone();
    let mut ticks = 0u32;
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let mut slot = state.placement.borrow_mut();
        let Some(placement) = slot.as_mut() else {
            return glib::ControlFlow::Break;
        };

        // Look often while the widget is being put back, otherwise twice a
        // second.
        ticks = ticks.wrapping_add(1);
        if placement.is_settling() || ticks % 5 == 1 {
            let saved = state.settings.borrow().position;
            if let Ok(Some(position)) = placement.check(saved) {
                save_position(&state, position);
            }
        }
        glib::ControlFlow::Continue
    });
}

fn remember_position_before_closing(state: &AppState) {
    if let Some(placement) = state.placement.borrow_mut().as_mut() {
        if let Ok(Some(position)) = placement.check_before_closing() {
            save_position(state, position);
        }
    }
}

fn save_position(state: &AppState, position: Position) {
    let mut settings = state.settings.borrow_mut();
    if settings.position != Some(position) {
        settings.position = Some(position);
        settings.save();
    }
}

/// Lets the user move the borderless widget by dragging it with the left button.
fn attach_drag_to_move(window: &ApplicationWindow) {
    const DRAG_THRESHOLD: f64 = 4.0;

    let drag = GestureDrag::new();
    drag.set_button(1);

    let weak_window = window.downgrade();
    drag.connect_drag_update(move |gesture, dx, dy| {
        if dx.hypot(dy) < DRAG_THRESHOLD {
            return;
        }
        let Some(window) = weak_window.upgrade() else {
            return;
        };
        let Some((x, y)) = gesture.start_point() else {
            return;
        };
        let Some(device) = gesture.device() else {
            return;
        };
        let Some(toplevel) = window
            .surface()
            .and_then(|surface| surface.downcast::<gtk4::gdk::Toplevel>().ok())
        else {
            return;
        };

        // The window manager takes over the move from here.
        toplevel.begin_move(&device, 1, x, y, gesture.current_event_time());
        gesture.set_state(gtk4::EventSequenceState::Denied);
    });

    window.add_controller(drag);
}

/// Asks the window manager to keep the widget above other windows (or stop).
/// It ignores the request until it has taken charge of the window, which can
/// be a moment after the window appears, so this checks and asks again.
fn apply_always_on_top(state: &AppState) {
    let state = state.clone();
    let mut tries_left = 20;
    let mut asked = false;
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let wanted = state.settings.borrow().always_on_top;
        tries_left -= 1;
        let done = request_always_on_top(&state.window, wanted);
        if done && asked && !wanted {
            // XFCE leaves the window above the others when this is turned
            // off. Raising it makes XFCE put it back in the normal order.
            if let Some(xid) = window_xid(&state.window) {
                let _ = raise_window(xid);
            }
        }
        asked = !done;
        if done || tries_left == 0 {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

/// Leaves the widget out of the panel's window list while the tray icon is
/// there. Without a tray, the panel button stays, because it would be the only
/// way to bring back a minimized widget.
fn apply_taskbar_button(state: &AppState) {
    let state = state.clone();
    let mut tries_left = 20;
    glib::timeout_add_local(Duration::from_millis(100), move || {
        tries_left -= 1;
        let done = request_window_state(
            &state.window,
            b"_NET_WM_STATE_SKIP_TASKBAR",
            state.in_tray.get(),
        );
        if done || tries_left == 0 {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

fn request_always_on_top(window: &ApplicationWindow, on_top: bool) -> bool {
    request_window_state(window, b"_NET_WM_STATE_ABOVE", on_top)
}

/// Returns true when there is nothing more to do: the window manager already
/// shows the wanted state, or this isn't X11. Otherwise sends the request.
fn request_window_state(window: &ApplicationWindow, name: &[u8], wanted: bool) -> bool {
    let Some(surface) = window.surface() else {
        return false;
    };
    let Ok(x11_surface) = surface.downcast::<X11Surface>() else {
        return true;
    };
    ask_window_manager(x11_surface.xid() as u32, name, wanted).unwrap_or(false)
}

/// The widget's X11 window number, or None on Wayland.
fn window_xid(window: &ApplicationWindow) -> Option<u32> {
    let surface = window.surface()?.downcast::<X11Surface>().ok()?;
    Some(surface.xid() as u32)
}

fn raise_window(xid: u32) -> Result<(), Box<dyn std::error::Error>> {
    let (conn, _) = x11rb::connect(None)?;
    conn.configure_window(
        xid,
        &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
    )?;
    conn.get_input_focus()?.reply()?;
    Ok(())
}

/// Brings the window to the front, the way a taskbar does. (GTK's own
/// request can be refused, because a tray click isn't a click on the window.)
fn activate_window(xid: u32) -> Result<(), Box<dyn std::error::Error>> {
    let (conn, screen_num) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen_num].root;
    let atom = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW")?.reply()?.atom;
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ClientMessageEvent::new(32, xid, atom, [2, 0, 0, 0, 0]),
    )?;
    conn.get_input_focus()?.reply()?;
    Ok(())
}

/// Whether you can see the whole widget: it isn't minimized, and no other
/// window covers any of it.
fn is_in_plain_view(xid: u32) -> Result<bool, Box<dyn std::error::Error>> {
    let (conn, screen_num) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen_num].root;
    let atom = |name: &[u8]| -> Result<u32, Box<dyn std::error::Error>> {
        Ok(conn.intern_atom(false, name)?.reply()?.atom)
    };
    let state = atom(b"_NET_WM_STATE")?;
    let hidden = atom(b"_NET_WM_STATE_HIDDEN")?;
    let above = atom(b"_NET_WM_STATE_ABOVE")?;
    let window_type = atom(b"_NET_WM_WINDOW_TYPE")?;
    let dock = atom(b"_NET_WM_WINDOW_TYPE_DOCK")?;
    let stacking = atom(b"_NET_CLIENT_LIST_STACKING")?;

    let list = |window: u32, property: u32| -> Result<Vec<u32>, Box<dyn std::error::Error>> {
        let reply = conn
            .get_property(false, window, property, AtomEnum::ANY, 0, 4096)?
            .reply()?;
        Ok(reply.value32().map(|v| v.collect()).unwrap_or_default())
    };
    let viewable = |window: u32| -> Result<bool, Box<dyn std::error::Error>> {
        let attributes = conn.get_window_attributes(window)?.reply()?;
        Ok(attributes.map_state == MapState::VIEWABLE)
    };
    // Left, top, right and bottom edges on the screen.
    let edges = |window: u32| -> Result<[i32; 4], Box<dyn std::error::Error>> {
        let size = conn.get_geometry(window)?.reply()?;
        let at = conn.translate_coordinates(window, root, 0, 0)?.reply()?;
        let (x, y) = (i32::from(at.dst_x), i32::from(at.dst_y));
        Ok([x, y, x + i32::from(size.width), y + i32::from(size.height)])
    };

    let own_state = list(xid, state)?;
    if own_state.contains(&hidden) || !viewable(xid)? {
        return Ok(false);
    }
    if own_state.contains(&above) {
        return Ok(true);
    }

    let own = edges(xid)?;
    let order = list(root, stacking)?;
    let Some(position) = order.iter().position(|&w| w == xid) else {
        return Ok(true);
    };
    for &other in &order[position + 1..] {
        // A window can close while we look, so skip any that can't be read.
        // Panels, always-on-top windows and the widget's own Settings and
        // About windows stay in front whatever we do, so they don't count.
        let covers = || -> Result<bool, Box<dyn std::error::Error>> {
            if !viewable(other)?
                || list(other, state)?.contains(&above)
                || list(other, window_type)?.contains(&dock)
                || list(other, AtomEnum::WM_TRANSIENT_FOR.into())?.contains(&xid)
            {
                return Ok(false);
            }
            let o = edges(other)?;
            Ok(own[0] < o[2] && o[0] < own[2] && own[1] < o[3] && o[1] < own[3])
        };
        if covers().unwrap_or(false) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn ask_window_manager(
    xid: u32,
    name: &[u8],
    wanted: bool,
) -> Result<bool, Box<dyn std::error::Error>> {
    let (conn, screen_num) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen_num].root;
    let state_atom = conn.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom;
    let wanted_atom = conn.intern_atom(false, name)?.reply()?.atom;

    let reply = conn
        .get_property(false, xid, state_atom, AtomEnum::ATOM, 0, 1024)?
        .reply()?;
    let is_set = reply
        .value32()
        .is_some_and(|mut atoms| atoms.any(|a| a == wanted_atom));
    if is_set == wanted {
        return Ok(true);
    }

    // Only the window manager may change _NET_WM_STATE on a window that is
    // showing. Writing it directly makes some of them ignore the request.
    let event = ClientMessageEvent::new(
        32,
        xid,
        state_atom,
        [u32::from(wanted), wanted_atom, 0, 1, 0],
    );
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    )?;
    // Wait until the X server has the request before closing the connection.
    conn.get_input_focus()?.reply()?;
    Ok(false)
}

fn attach_font_shortcuts<W: IsA<gtk4::Widget>>(widget: &W, state: &AppState) {
    let controller = EventControllerKey::new();
    let state = state.clone();

    controller.connect_key_pressed(move |_, keyval, _, modifiers| {
        if !modifiers.contains(ModifierType::CONTROL_MASK) {
            return glib::Propagation::Proceed;
        }

        let delta = match keyval.to_unicode() {
            Some('+') | Some('=') => 1,
            Some('-') => -1,
            Some('0') => 0,
            _ => return glib::Propagation::Proceed,
        };

        adjust_font_size(&state, delta);
        glib::Propagation::Stop
    });

    widget.add_controller(controller);
}

fn attach_help_font_shortcuts<W: IsA<gtk4::Widget>>(widget: &W, state: &AppState) {
    let controller = EventControllerKey::new();
    let state = state.clone();

    controller.connect_key_pressed(move |_, keyval, _, modifiers| {
        if !modifiers.contains(ModifierType::CONTROL_MASK) {
            return glib::Propagation::Proceed;
        }

        let delta = match keyval.to_unicode() {
            Some('+') | Some('=') => 1,
            Some('-') => -1,
            Some('0') => 0,
            _ => return glib::Propagation::Proceed,
        };

        adjust_help_font_size(&state, delta);
        glib::Propagation::Stop
    });

    widget.add_controller(controller);
}

fn adjust_font_size(state: &AppState, delta: i32) {
    let mut s = state.settings.borrow_mut();
    let new_size = if delta == 0 {
        Settings::default().font_size
    } else {
        let current = s.font_size as i32;
        (current + delta).clamp(6, 36) as u32
    };

    if new_size != s.font_size {
        s.font_size = new_size;
        s.save();
        apply_colors(
            &state.css_provider,
            &s.bg_color,
            &s.fg_color,
            s.font_size,
            s.help_font_size,
        );
    }
}

fn adjust_help_font_size(state: &AppState, delta: i32) {
    let mut s = state.settings.borrow_mut();
    let new_size = if delta == 0 {
        Settings::default().help_font_size
    } else {
        let current = s.help_font_size as i32;
        (current + delta).clamp(6, 36) as u32
    };

    if new_size != s.help_font_size {
        s.help_font_size = new_size;
        s.save();
        apply_colors(
            &state.css_provider,
            &s.bg_color,
            &s.fg_color,
            s.font_size,
            s.help_font_size,
        );
    }
}

fn hide_window(state: &AppState) {
    state.window.minimize();
    state.shown.set(false);
}

pub fn show_window(state: &AppState) {
    state.window.present();
    if let Some(xid) = window_xid(&state.window) {
        let _ = activate_window(xid);
    }
    state.shown.set(true);

    if state.settings.borrow().always_on_top {
        apply_always_on_top(state);
    }
}

/// Hides the widget if you can see it. Otherwise brings it to the front, even
/// if it was only covered by another window.
fn toggle_window(state: &AppState) {
    let in_view = window_xid(&state.window)
        .and_then(|xid| is_in_plain_view(xid).ok())
        .unwrap_or_else(|| state.shown.get());
    if in_view {
        hide_window(state);
    } else {
        show_window(state);
    }
}

#[derive(Clone)]
struct ProcessInfo {
    pid: u32,
    name: String,
    process_type: Option<String>,
    in_browser: bool,
    description: String,
    cmd_hint: Option<String>,
    owner: String,
    rss_kb: u64,
    state: char,
    safe_to_kill: bool,
}

/// The programs asked to close, by PID, and when.
type AskedToClose = Rc<RefCell<HashMap<u32, Instant>>>;

/// After this long, a program that is still open can be asked again. It may
/// have asked about unsaved work, and the answer may have been to stay open.
const TIME_TO_CLOSE: Duration = Duration::from_secs(10);

struct RowData {
    pid: Option<u32>,
    name: String,
    safe: bool,
}

struct ProcessRow {
    row: ListBoxRow,
    name: Label,
    desc: Label,
    mem: Label,
    state: Label,
    button: gtk4::Button,
    data: Rc<RefCell<RowData>>,
}

/// Opens the graphs of the last few minutes.
fn open_history(state: &AppState) {
    if let Some(view) = state.history_view.borrow().as_ref() {
        view.window.present();
        return;
    }

    let view = HistoryView::new(Rc::clone(&state.history), Rc::clone(&state.settings));
    view.window.add_css_class("sparky");
    if let Some(app) = state.window.application() {
        view.window.set_application(Some(&app));
    }
    attach_font_shortcuts(&view.window, state);

    let slot = Rc::clone(&state.history_view);
    view.window.connect_close_request(move |_| {
        *slot.borrow_mut() = None;
        glib::Propagation::Proceed
    });

    view.window.present();
    *state.history_view.borrow_mut() = Some(view);
}

fn open_processes(state: &AppState) {
    if let Some(win) = state.processes_window.borrow().as_ref() {
        win.present();
        return;
    }

    let win = Window::builder()
        .title("Ward's System Monitor — Processes")
        .default_width(900)
        .default_height(650)
        .resizable(true)
        .decorated(true)
        .build();
    win.add_css_class("sparky");

    if let Some(app) = state.window.application() {
        win.set_application(Some(&app));
    }

    attach_font_shortcuts(&win, state);

    let outer = GtkBox::new(Orientation::Vertical, 8);
    outer.set_margin_top(12);
    outer.set_margin_bottom(12);
    outer.set_margin_start(12);
    outer.set_margin_end(12);

    let help_box = GtkBox::new(Orientation::Vertical, 6);
    help_box.set_margin_top(6);
    help_box.set_margin_bottom(6);

    let intro = Label::new(Some(
        "What is this window?\n\
         Every app and background service on your computer is a \"process\". \
         This list shows all of them, with the ones using the most memory first. The rows stay in place while your mouse pointer is over the list.\n\
         Each row includes the PID, owner, and a plain-English description under the process name. \
         Browser sub-processes show their role in parentheses, e.g. chrome (renderer) or Isolated Web Co (content #42), \
         and their PID is underlined: click it to open your browser's own list of tabs, where you can see which tab has that PID before you close it. \
         Hover over any column title or row for more details. \
         This view is read-only except for the Safe To Kill buttons, so you can explore safely.",
    ));
    intro.set_wrap(true);
    intro.set_xalign(0.0);
    intro.set_halign(Align::Start);
    help_box.append(&intro);

    let footer = Label::new(Some(
        "Helpful hints:\n\
         • \"Sleeping\" processes are normal — they are background programs waiting until needed.\n\
         • \"Running\" means the process is actively using the CPU right now.\n\
         • \"Zombie\" is a harmless leftover waiting for its parent program to clean it up.\n\
         • Larger memory users appear at the top. This list updates every 2 seconds.\n\
         • \"Safe To Kill\" processes belong to you and are not critical. \"Don't Kill\" processes are protected.",
    ));
    footer.set_wrap(true);
    footer.set_xalign(0.0);
    footer.set_halign(Align::Start);
    help_box.append(&footer);

    let help_expander = Expander::builder()
        .label("Help: how to read this window")
        .expanded(true)
        .build();
    help_expander.set_child(Some(&help_box));
    outer.append(&help_expander);

    let summary = Label::new(Some("Reading memory information..."));
    summary.set_wrap(true);
    summary.set_xalign(0.0);
    summary.set_halign(Align::Start);
    outer.append(&summary);

    let status = Label::new(Some("No actions taken yet."));
    status.set_wrap(true);
    status.set_xalign(0.0);
    status.set_halign(Align::Start);
    outer.append(&status);

    let header = GtkBox::new(Orientation::Horizontal, 12);
    header.set_margin_start(10);
    header.set_margin_end(10);
    header.set_margin_top(4);

    let col_proc = Label::new(Some("Process"));
    col_proc.set_halign(Align::Start);
    col_proc.set_hexpand(true);
    col_proc.set_xalign(0.0);
    col_proc.set_tooltip_text(Some(
        "The program's name, with its browser sub-process role in parentheses when applicable, followed by the PID, owner, and a plain-English description. Hover over a row to see the full command line and details.",
    ));

    let col_mem = Label::new(Some("Memory (RAM)"));
    col_mem.set_width_chars(11);
    col_mem.set_halign(Align::End);
    col_mem.set_xalign(1.0);
    col_mem.set_tooltip_text(Some(
        "How much RAM this process is using right now. High numbers are not automatically bad — browsers, games, and editors legitimately use a lot of memory.",
    ));

    let col_state = Label::new(Some("Status"));
    col_state.set_width_chars(16);
    col_state.set_halign(Align::Start);
    col_state.set_xalign(0.0);
    col_state.set_tooltip_text(Some(
        "What the process is doing right now. Hover over any row for a plain-English explanation of that process's status.",
    ));

    let col_action = Label::new(Some("Action"));
    col_action.set_size_request(130, -1);
    col_action.set_halign(Align::End);
    col_action.set_xalign(1.0);
    col_action.set_tooltip_text(Some(
        "\"Safe To Kill\" means this process belongs to you and is not a critical system or desktop process. Click it to politely ask the process to close. \"Don't Kill\" means Ward's System Monitor will not touch it, to protect your system.",
    ));

    header.append(&col_proc);
    header.append(&col_mem);
    header.append(&col_state);
    header.append(&col_action);
    outer.append(&header);

    let list = ListBox::new();
    list.set_selection_mode(SelectionMode::Single);

    let asked = AskedToClose::default();
    let rows: Rc<RefCell<Vec<ProcessRow>>> = Rc::new(RefCell::new(Vec::new()));
    let pointer = EventControllerMotion::new();
    list.add_controller(pointer.clone());

    let scrolled = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .min_content_width(600)
        .min_content_height(300)
        .build();
    scrolled.set_vexpand(true);
    scrolled.set_hexpand(true);
    scrolled.set_child(Some(&list));
    outer.append(&scrolled);

    win.set_child(Some(&outer));

    update_process_rows(&list, &status, &asked, &mut rows.borrow_mut(), &summary, false);

    let alive = Rc::new(Cell::new(true));
    let rows_for_timer = Rc::clone(&rows);
    let summary_for_timer = summary.clone();
    let alive_for_timer = Rc::clone(&alive);

    glib::timeout_add_local(Duration::from_secs(2), move || {
        if !alive_for_timer.get() {
            return glib::ControlFlow::Break;
        }
        update_process_rows(
            &list,
            &status,
            &asked,
            &mut rows_for_timer.borrow_mut(),
            &summary_for_timer,
            pointer.contains_pointer(),
        );
        glib::ControlFlow::Continue
    });

    let slot = Rc::clone(&state.processes_window);
    win.connect_close_request(move |_| {
        alive.set(false);
        *slot.borrow_mut() = None;
        glib::Propagation::Proceed
    });

    *state.processes_window.borrow_mut() = Some(win.clone());
    win.maximize();
    win.present();
}

fn build_process_row(list: &ListBox, status: &Label, asked: &AskedToClose) -> ProcessRow {
    let row = ListBoxRow::new();
    let hbox = GtkBox::new(Orientation::Horizontal, 12);
    hbox.set_margin_top(6);
    hbox.set_margin_bottom(6);
    hbox.set_margin_start(10);
    hbox.set_margin_end(10);

    let name_label = Label::new(None);
    name_label.set_halign(Align::Start);
    name_label.set_xalign(0.0);
    name_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let desc_label = Label::new(None);
    desc_label.set_halign(Align::Start);
    desc_label.set_xalign(0.0);
    desc_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    desc_label.add_css_class("proc-desc");

    let name_box = GtkBox::new(Orientation::Vertical, 2);
    name_box.set_hexpand(true);
    name_box.append(&name_label);
    name_box.append(&desc_label);

    let mem_label = Label::new(None);
    mem_label.set_width_chars(11);
    mem_label.set_halign(Align::End);
    mem_label.set_xalign(1.0);

    let state_col = Label::new(None);
    state_col.set_width_chars(16);
    state_col.set_halign(Align::Start);
    state_col.set_xalign(0.0);

    let button = gtk4::Button::with_label("Don't Kill");
    button.set_size_request(130, -1);
    button.set_halign(Align::End);
    button.set_valign(Align::Center);
    button.set_sensitive(false);

    {
        let status = status.clone();
        let list = list.downgrade();
        let row = row.downgrade();
        desc_label.connect_activate_link(move |_, pid| {
            if let (Some(list), Some(row)) = (list.upgrade(), row.upgrade()) {
                list.select_row(Some(&row));
            }
            if let Ok(pid) = pid.parse() {
                find_in_browser(pid, &status);
            }
            glib::Propagation::Stop
        });
    }

    let data = Rc::new(RefCell::new(RowData {
        pid: None,
        name: String::new(),
        safe: false,
    }));

    {
        let data_for_click = Rc::clone(&data);
        let status_for_click = status.clone();
        let asked = Rc::clone(asked);
        let list = list.downgrade();
        let row = row.downgrade();

        button.connect_clicked(move |button| {
            // The button takes the click, so the row isn't highlighted by itself.
            if let (Some(list), Some(row)) = (list.upgrade(), row.upgrade()) {
                list.select_row(Some(&row));
            }

            let (pid, name) = {
                let d = data_for_click.borrow();
                let Some(pid) = d.pid.filter(|_| d.safe) else {
                    return;
                };
                (pid, d.name.clone())
            };

            // The rows can change places and the program can close while the
            // question is open, so remember which program it was about.
            let Some(started) = read_start_time(pid) else {
                status_for_click.set_text(&format!("{name} (PID {pid}) has already closed."));
                return;
            };
            let data = Rc::clone(&data_for_click);
            let status = status_for_click.clone();
            let asked = Rc::clone(&asked);
            let weak_button = button.downgrade();
            let parent = button.root().and_downcast::<Window>();
            confirm_close(parent.as_ref(), &name.clone(), pid, move || {
                if read_start_time(pid) != Some(started) {
                    status.set_text(&format!("{name} (PID {pid}) has already closed."));
                    return;
                }
                match ask_to_close(pid) {
                    Ok(()) => {
                        asked.borrow_mut().insert(pid, Instant::now());
                        if data.borrow().pid == Some(pid) {
                            if let Some(button) = weak_button.upgrade() {
                                button.set_label("Terminating…");
                                button.set_sensitive(false);
                            }
                        }
                        status.set_text(&format!(
                            "Asked {name} (PID {pid}) to close. It should exit shortly. If it doesn't, it may be ignoring the request."
                        ));
                    }
                    Err(problem) => {
                        status.set_text(&format!("Could not stop {name} (PID {pid}): {problem}."));
                    }
                }
            });
        });
    }

    hbox.append(&name_box);
    hbox.append(&mem_label);
    hbox.append(&state_col);
    hbox.append(&button);
    row.set_child(Some(&hbox));

    list.append(&row);
    ProcessRow {
        row,
        name: name_label,
        desc: desc_label,
        mem: mem_label,
        state: state_col,
        button,
        data,
    }
}

/// Opens the browser's own list of tabs, so the user can see which tab a
/// process belongs to. Linux doesn't know, so we can't open the tab itself.
fn find_in_browser(pid: u32, status: &Label) {
    let Some(browser) = browser::browser_of(pid) else {
        status.set_text(&format!("PID {pid} has already closed."));
        return;
    };
    let steps = match browser.family {
        Family::Firefox => format!(
            "Press Ctrl+F and type {pid} to find its line. Double-click a tab name below that line to open the tab."
        ),
        Family::Chrome => format!(
            "If the lines jump around, click the Process ID heading once. Then find {pid} in that column (if it isn't there, click All tasks) and double-click its line to open the tab."
        ),
    };
    status.set_text(&format!("Opening your browser's list of tabs for PID {pid}…"));

    let status = status.clone();
    glib::spawn_future_local(async move {
        let opened = run_in_background(move || {
            browser::open_task_manager(browser).map_err(|e| e.to_string())
        })
        .await;
        let (title, text) = match opened {
            Ok(()) => (format!("Look for PID {pid}"), steps),
            Err(problem) => {
                let menu = match browser.family {
                    Family::Firefox => "Type about:processes in the browser's address bar and press Enter",
                    Family::Chrome => "Click the browser's menu button, then More tools, then Task Manager",
                };
                (
                    "Could not open the list of tabs".to_string(),
                    format!("There was a problem: {problem}. {menu}. {steps}"),
                )
            }
        };
        status.set_text(&format!("{title}. {text}"));
        // The browser may now cover this window, so say it on top as well.
        let note = gio::Notification::new(&title);
        note.set_body(Some(&text));
        if let Some(app) = gio::Application::default() {
            app.send_notification(Some("find-pid"), &note);
        }
    });
}

/// Asks the user to confirm before a program is closed. Cancel is the default.
fn confirm_close(parent: Option<&Window>, name: &str, pid: u32, on_confirm: impl Fn() + 'static) {
    let win = Window::builder()
        .title("Close this program?")
        .modal(true)
        .resizable(false)
        .destroy_with_parent(true)
        .build();
    win.set_transient_for(parent);

    let container = GtkBox::new(Orientation::Vertical, 14);
    container.set_margin_top(14);
    container.set_margin_bottom(14);
    container.set_margin_start(14);
    container.set_margin_end(14);

    let message = Label::new(Some(&format!(
        "Close {name} (PID {pid})?\n\nAnything you haven't saved in it may be lost."
    )));
    message.set_wrap(true);
    message.set_max_width_chars(48);
    message.set_xalign(0.0);
    message.set_halign(Align::Start);
    container.append(&message);

    let buttons = GtkBox::new(Orientation::Horizontal, 8);
    buttons.set_halign(Align::End);
    let cancel = gtk4::Button::with_label("Cancel");
    let close = gtk4::Button::with_label("Close Program");
    close.add_css_class("destructive-action");
    buttons.append(&cancel);
    buttons.append(&close);
    container.append(&buttons);
    win.set_child(Some(&container));

    {
        let win = win.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(win) = win.upgrade() {
                win.close();
            }
        });
    }
    {
        let win = win.downgrade();
        close.connect_clicked(move |_| {
            if let Some(win) = win.upgrade() {
                win.close();
                on_confirm();
            }
        });
    }

    let keys = EventControllerKey::new();
    {
        let win = win.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gtk4::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            if let Some(win) = win.upgrade() {
                win.close();
            }
            glib::Propagation::Stop
        });
    }
    win.add_controller(keys);

    cancel.grab_focus();
    win.present();
}

/// Sends the polite signal that asks a program to close.
fn ask_to_close(pid: u32) -> Result<(), String> {
    let status = Command::new("kill")
        .arg("-TERM")
        .arg(pid.to_string())
        .status()
        .map_err(|err| err.to_string())?;
    if status.success() {
        return Ok(());
    }
    let code = status
        .code()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    Err(format!("kill exited with code {code}"))
}

fn update_process_rows(
    list: &ListBox,
    status: &Label,
    asked: &AskedToClose,
    rows: &mut Vec<ProcessRow>,
    summary: &Label,
    keep_order: bool,
) {
    let mut procs = read_processes();
    asked.borrow_mut().retain(|pid, when| {
        when.elapsed() < TIME_TO_CLOSE && procs.iter().any(|p| p.pid == *pid)
    });
    let count = format!(
        "Showing {} processes, highest memory use first. Updates every 2 seconds.",
        procs.len()
    );
    summary.set_text(&match read_memory_summary() {
        Some(text) => format!("{text}\n{count}"),
        None => count,
    });

    if keep_order {
        // Each program keeps its row; new ones wait until the pointer leaves.
        let shown: Vec<Option<u32>> = rows.iter().map(|r| r.data.borrow().pid).collect();
        let mut by_pid: HashMap<u32, ProcessInfo> = procs.drain(..).map(|p| (p.pid, p)).collect();
        for (row, pid) in rows.iter().zip(shown) {
            let Some(pid) = pid else { continue };
            match by_pid.remove(&pid) {
                Some(p) => show_process(row, &p, asked.borrow().contains_key(&pid)),
                None => {
                    row.data.borrow_mut().safe = false;
                    row.state.set_text("Closed");
                    row.button.set_label("Closed");
                    row.button.set_sensitive(false);
                }
            }
        }
        return;
    }

    // The highlight belongs to the program, so it moves with it to its new row.
    let highlighted = rows
        .iter()
        .find(|r| r.row.is_selected())
        .and_then(|r| r.data.borrow().pid);

    while rows.len() < procs.len() {
        rows.push(build_process_row(list, status, asked));
    }
    for (i, row) in rows.iter().enumerate() {
        match procs.get(i) {
            Some(p) => {
                show_process(row, p, asked.borrow().contains_key(&p.pid));
                row.row.set_visible(true);
            }
            None => {
                let mut d = row.data.borrow_mut();
                d.pid = None;
                d.safe = false;
                row.row.set_visible(false);
            }
        }
    }

    let row = rows
        .iter()
        .find(|r| highlighted.is_some() && r.data.borrow().pid == highlighted);
    list.select_row(row.map(|r| &r.row));
}

fn show_process(pr: &ProcessRow, p: &ProcessInfo, terminating: bool) {
    let display_name = match &p.process_type {
        Some(t) => format!("{} ({})", p.name, t),
        None => p.name.clone(),
    };
    pr.name.set_text(&display_name);
    // The description comes last because long ones are cut off at the end.
    let pid = if p.in_browser {
        format!(
            "<a href=\"{0}\" title=\"Open your browser's list of tabs, to see which tab this is\">PID {0}</a>",
            p.pid
        )
    } else {
        format!("PID {}", p.pid)
    };
    let desc = format!(
        "{pid} · {} · {}",
        p.owner,
        glib::markup_escape_text(&p.description)
    );
    // Setting it again would lose a click that is under way.
    if pr.desc.label() != desc {
        pr.desc.set_markup(&desc);
    }

    let mem_text = format_kb(p.rss_kb);
    pr.mem.set_text(&mem_text);

    let (status_short, status_expl) = state_label(p.state);
    pr.state.set_text(status_short);

    {
        let mut d = pr.data.borrow_mut();
        d.pid = Some(p.pid);
        d.name = display_name.clone();
        d.safe = p.safe_to_kill;
    }

    if terminating {
        pr.button.set_label("Terminating…");
        pr.button.set_sensitive(false);
    } else if p.safe_to_kill {
        pr.button.set_label("Safe To Kill");
        pr.button.set_sensitive(true);
    } else {
        pr.button.set_label("Don't Kill");
        pr.button.set_sensitive(false);
    }

    let (type_line, browser_warning) = match &p.process_type {
        Some(t) => (
            format!("Type: {t} (browser sub-process)\n"),
            "\nWarning: Linux does not expose which tab belongs to this process. Click the underlined PID to look it up in your browser before killing it.\n",
        ),
        None => (String::new(), ""),
    };
    let cmd_line = match &p.cmd_hint {
        Some(c) => format!("Command: {c}\n"),
        None => String::new(),
    };

    pr.row.set_tooltip_text(Some(&format!(
        "Program: {} (Process ID {})\n\
         Description: {}\n\
         Owner: {}\n\
         {}{}Memory used: {}\n\
         What it is doing: {} — {}.{}\n\n\
         A process is simply a running program or background service. \
         It uses its own space in memory (RAM) so it doesn't interfere with other programs.",
        p.name,
        p.pid,
        p.description,
        p.owner,
        type_line,
        cmd_line,
        mem_text,
        status_short,
        status_expl,
        browser_warning
    )));
}

fn read_processes() -> Vec<ProcessInfo> {
    let self_pid = std::process::id();
    let own_uid = read_proc_status(self_pid).1;
    let ancestors = ancestor_pids(self_pid);
    let mut procs = Vec::new();

    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                continue;
            };
            let Ok(pid) = name_str.parse::<u32>() else {
                continue;
            };

            let base = format!("/proc/{pid}");
            let comm = fs::read_to_string(format!("{base}/comm"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| "unknown".to_string());

            let stat = match fs::read_to_string(format!("{base}/stat")) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let Some(close_paren) = stat.rfind(')') else {
                continue;
            };
            let rest = stat.get(close_paren + 2..).unwrap_or("");
            let state = rest.chars().next().unwrap_or('?');

            let (rss_kb, uid) = read_proc_status(pid);

            // Parts of the kernel use no memory of their own and can't be closed.
            // Zombies use none either, but are worth showing.
            if rss_kb == 0 && state != 'Z' {
                continue;
            }

            let safe_to_kill = pid > 1
                && pid != self_pid
                && !ancestors.contains(&pid)
                && uid.is_some()
                && uid == own_uid
                && rss_kb > 0
                && !is_critical_process(&comm)
                && matches!(state, 'R' | 'S' | 'T' | 't');

            let browser = browser::browser_of(pid);
            let process_type = read_process_type(pid, browser);
            let cmd_hint = read_cmdline_hint(pid);
            let owner = read_owner_label(uid, own_uid);
            let description = describe_process(&comm, process_type.as_deref(), cmd_hint.as_deref());

            procs.push(ProcessInfo {
                pid,
                name: comm,
                process_type,
                in_browser: browser.is_some(),
                description,
                cmd_hint,
                owner,
                rss_kb,
                state,
                safe_to_kill,
            });
        }
    }

    procs.sort_by(|a, b| b.rss_kb.cmp(&a.rss_kb));
    procs
}

fn read_owner_label(uid: Option<u32>, own_uid: Option<u32>) -> String {
    match uid {
        Some(0) => "root".to_string(),
        Some(u) if Some(u) == own_uid => "your user".to_string(),
        Some(u) => format!("UID {u}"),
        None => "unknown owner".to_string(),
    }
}

fn describe_process(comm: &str, process_type: Option<&str>, cmd_hint: Option<&str>) -> String {
    if let Some(role) = process_type {
        let base = match role {
            "main" => "Browser main/UI process (coordinates windows, tabs, and network)",
            "renderer" => "Browser tab/page renderer (runs HTML, CSS, and JavaScript)",
            "GPU" => "Browser graphics process (hardware compositing & WebGL)",
            "utility" => "Browser helper/sandboxed utility worker",
            other if other.starts_with("content") => {
                return format!(
                    "Browser content worker ({other}) — check browser task manager before killing"
                );
            }
            other => return format!(
                "Browser sub-process ({other}) — check browser task manager before killing"
            ),
        };
        return format!("{base} — check browser task manager before killing");
    }

    let lower = comm.to_lowercase();
    let known = match lower.as_str() {
        "systemd" => Some("Init & service manager (system supervisor)"),
        "xorg" | "xwayland" => Some("X11 display server (draws desktop windows)"),
        "pipewire" | "wireplumber" | "pulseaudio" => Some("Audio server & session routing"),
        "dbus-daemon" | "dbus-broker" => Some("Desktop message bus (IPC between apps)"),
        "networkmanager" => Some("Network connection manager"),
        "code" | "electron" => Some("Desktop app / editor runtime"),
        "cargo" | "rustc" => Some("Rust build tool / compiler"),
        "bash" | "zsh" | "fish" | "sh" => Some("Command-line shell"),
        _ if lower.starts_with("kworker") => Some("Kernel background work queue"),
        _ if lower.starts_with("systemd-") => Some("Systemd background daemon"),
        _ => None,
    };

    if let Some(desc) = known {
        return desc.to_string();
    }

    if let Some(cmd) = cmd_hint {
        format!("Running command: {cmd}")
    } else {
        "Background service or application process".to_string()
    }
}

fn read_cmdline_hint(pid: u32) -> Option<String> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let parts: Vec<String> = raw
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .take(4)
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect();
    if parts.is_empty() {
        return None;
    }
    let joined = parts.join(" ");
    let trimmed: String = joined.chars().take(90).collect();
    Some(if joined.chars().count() > 90 {
        format!("{trimmed}…")
    } else {
        trimmed
    })
}

fn read_process_type(pid: u32, browser: Option<Browser>) -> Option<String> {
    let browser = browser?;
    if browser.main_pid == pid {
        return Some("main".to_string());
    }

    let args = browser::read_args(pid)?;
    for arg in &args {
        if let Some(t) = arg.strip_prefix("--type=") {
            let label = match t {
                "gpu-process" => "GPU",
                "zygote-crashed" => "zygote crashed",
                "ppapi" => "plugin",
                other => other,
            };
            return Some(label.to_string());
        }
    }

    let child_id = args.iter().skip_while(|a| *a != "-childID").nth(1);
    Some(match child_id {
        Some(id) => format!("content #{id}"),
        None => "content".to_string(),
    })
}

fn read_proc_status(pid: u32) -> (u64, Option<u32>) {
    let mut rss_kb = 0;
    let mut uid = None;

    if let Ok(contents) = fs::read_to_string(format!("/proc/{pid}/status")) {
        for line in contents.lines() {
            if let Some(v) = line.strip_prefix("VmRSS:") {
                if let Some(n) = v
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse::<u64>().ok())
                {
                    rss_kb = n;
                }
            } else if let Some(v) = line.strip_prefix("Uid:") {
                if let Some(n) = v
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                {
                    uid = Some(n);
                }
            }
        }
    }

    (rss_kb, uid)
}

fn ancestor_pids(self_pid: u32) -> HashSet<u32> {
    let mut set = HashSet::new();
    let mut current = self_pid;

    for _ in 0..64 {
        let Some(ppid) = read_ppid(current) else {
            break;
        };
        if ppid <= 1 || ppid == current {
            break;
        }
        set.insert(ppid);
        current = ppid;
    }

    set
}

pub fn read_ppid(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let close_paren = stat.rfind(')')?;
    let rest = stat.get(close_paren + 2..)?;
    let mut parts = rest.split_whitespace();
    let _state = parts.next()?;
    parts.next()?.parse::<u32>().ok()
}

/// When a process started. Linux reuses PIDs, so this tells two apart.
fn read_start_time(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.get(stat.rfind(')')? + 2..)?;
    rest.split_whitespace().nth(19)?.parse().ok()
}

fn is_critical_process(name: &str) -> bool {
    const BLOCKED: &[&str] = &[
        "systemd",
        "init",
        "kthreadd",
        "dbus-daemon",
        "Xorg",
        "Xwayland",
        "gnome-shell",
        "gnome-session",
        "plasmashell",
        "kwin_x11",
        "kwin_wayland",
        "mutter",
        "sway",
        "Hyprland",
        "pipewire",
        "wireplumber",
        "pulseaudio",
        "systemd-journal",
        "systemd-logind",
        "systemd-udevd",
        "NetworkManager",
        "sshd",
        "login",
        "agetty",
        "gdm",
        "sddm",
        "lightdm",
        "polkitd",
        "rtkit-daemon",
        "upowerd",
        "udisksd",
        // XFCE. Linux cuts process names to 15 characters, so some are short.
        "xfce4-session",
        "xfce4-panel",
        "xfce4-notifyd",
        "xfce4-power-man",
        "xfce4-screensav",
        "xfwm4",
        "xfdesktop",
        "xfsettingsd",
        "xfconfd",
        "wrapper-2.0",
        // Cinnamon, MATE, LXQt and LXDE.
        "cinnamon",
        "muffin",
        "marco",
        "mate-panel",
        "mate-settings-d",
        "lxqt-panel",
        "lxpanel",
        // Other window managers.
        "openbox",
        "i3",
        "dwm",
        "niri",
        "ksmserver",
    ];

    const PREFIXES: &[&str] = &[
        "kworker",
        "ksoftirqd",
        "migration",
        "rcu",
        "kdevtmpfs",
        "khugepaged",
        "kswapd",
        "kcompactd",
        "watchdog",
        "systemd-",
        "gnome-session",
        "cinnamon-sessio",
        "mate-session",
        "lxqt-session",
        "lxsession",
        // XFCE panel plugins, such as panel-8-systray.
        "panel-",
    ];

    BLOCKED.iter().any(|b| name == *b) || PREFIXES.iter().any(|p| name.starts_with(p))
}

fn read_memory_summary() -> Option<String> {
    let contents = fs::read_to_string("/proc/meminfo").ok()?;
    let mut total_kb = None;
    let mut avail_kb = None;

    for line in contents.lines() {
        if let Some(v) = line.strip_prefix("MemTotal:") {
            total_kb = v
                .split_whitespace()
                .next()
                .and_then(|n| n.parse::<u64>().ok());
        } else if let Some(v) = line.strip_prefix("MemAvailable:") {
            avail_kb = v
                .split_whitespace()
                .next()
                .and_then(|n| n.parse::<u64>().ok());
        }
    }

    let total = total_kb?;
    let avail = avail_kb?;
    let used = total.saturating_sub(avail);

    Some(format!(
        "System memory in use: {:.1} GB of {:.1} GB (includes apps, background services, and disk cache).",
        used as f64 / 1_048_576.0,
        total as f64 / 1_048_576.0
    ))
}

fn format_kb(kb: u64) -> String {
    if kb >= 1_048_576 {
        format!("{:.2} GB", kb as f64 / 1_048_576.0)
    } else if kb >= 1024 {
        format!("{:.1} MB", kb as f64 / 1024.0)
    } else {
        format!("{kb} KB")
    }
}

fn state_label(state: char) -> (&'static str, &'static str) {
    match state {
        'R' => ("Running", "actively using the CPU right now"),
        'S' => ("Sleeping", "waiting quietly in the background until needed"),
        'D' => ("Waiting for disk", "paused while waiting for storage or network I/O"),
        'Z' => ("Zombie", "has finished, but its parent hasn't cleaned it up yet"),
        'T' | 't' => ("Stopped", "paused, for example suspended by a user or debugger"),
        'I' => ("Idle", "an idle kernel thread with no user-facing work"),
        'X' => ("Dead", "fully terminated and about to disappear"),
        _ => ("Other", "an uncommon process state"),
    }
}

fn open_settings(state: &AppState) {
    if let Some(win) = state.settings_window.borrow().as_ref() {
        win.present();
        return;
    }

    let win = Window::builder()
        .title("Ward's System Monitor Settings")
        .default_width(320)
        .resizable(false)
        .build();

    if let Some(app) = state.window.application() {
        win.set_application(Some(&app));
    }
    if state.shown.get() {
        win.set_transient_for(Some(&state.window));
    }

    let container = GtkBox::new(Orientation::Vertical, 10);
    container.set_margin_top(14);
    container.set_margin_bottom(14);
    container.set_margin_start(14);
    container.set_margin_end(14);

    let bg_initial = state.settings.borrow().bg_color.clone();
    let bg_row = color_row("Background", &bg_initial, {
        let state = state.clone();
        move |hex| {
            let mut s = state.settings.borrow_mut();
            s.bg_color = hex;
            s.save();
            apply_colors(
                &state.css_provider,
                &s.bg_color,
                &s.fg_color,
                s.font_size,
                s.help_font_size,
            );
        }
    });
    container.append(&bg_row);

    let fg_initial = state.settings.borrow().fg_color.clone();
    let fg_row = color_row("Font", &fg_initial, {
        let state = state.clone();
        move |hex| {
            let mut s = state.settings.borrow_mut();
            s.fg_color = hex;
            s.save();
            apply_colors(
                &state.css_provider,
                &s.bg_color,
                &s.fg_color,
                s.font_size,
                s.help_font_size,
            );
        }
    });
    container.append(&fg_row);

    let help_size_initial = state.settings.borrow().help_font_size;
    let help_row = GtkBox::new(Orientation::Horizontal, 6);
    let help_lbl = Label::new(Some("Help font size"));
    help_lbl.set_halign(Align::Start);
    help_lbl.set_hexpand(true);
    help_row.append(&help_lbl);

    let spin = SpinButton::with_range(6.0, 36.0, 1.0);
    spin.set_value(help_size_initial as f64);
    spin.set_numeric(true);
    {
        let state = state.clone();
        spin.connect_value_changed(move |sb| {
            let value = sb.value().round() as u32;
            let mut s = state.settings.borrow_mut();
            if s.help_font_size != value {
                s.help_font_size = value.clamp(6, 36);
                s.save();
                apply_colors(
                    &state.css_provider,
                    &s.bg_color,
                    &s.fg_color,
                    s.font_size,
                    s.help_font_size,
                );
            }
        });
    }
    help_row.append(&spin);
    container.append(&help_row);

    let on_top = CheckButton::with_label("Always on top");
    on_top.set_active(state.settings.borrow().always_on_top);
    {
        let state = state.clone();
        on_top.connect_toggled(move |btn| {
            let active = btn.is_active();
            let mut s = state.settings.borrow_mut();
            if s.always_on_top != active {
                s.always_on_top = active;
                s.save();
                drop(s);
                apply_always_on_top(&state);
            }
        });
    }
    container.append(&on_top);

    let close = gtk4::Button::with_label("Close");
    close.set_halign(Align::End);
    {
        let win_for_close = win.clone();
        close.connect_clicked(move |_| win_for_close.close());
    }
    container.append(&close);

    win.set_child(Some(&container));

    let slot = Rc::clone(&state.settings_window);
    win.connect_close_request(move |_| {
        *slot.borrow_mut() = None;
        glib::Propagation::Proceed
    });

    *state.settings_window.borrow_mut() = Some(win.clone());
    win.present();
}

/// Checks for a newer version and offers to install it.
fn open_update(state: &AppState) {
    if let Some(win) = state.update_window.borrow().as_ref() {
        win.present();
        return;
    }

    let win = Window::builder()
        .title("Ward's System Monitor Update")
        .default_width(380)
        .resizable(false)
        .build();

    if let Some(app) = state.window.application() {
        win.set_application(Some(&app));
    }
    if state.shown.get() {
        win.set_transient_for(Some(&state.window));
    }

    let container = GtkBox::new(Orientation::Vertical, 14);
    container.set_margin_top(14);
    container.set_margin_bottom(14);
    container.set_margin_start(14);
    container.set_margin_end(14);

    let message = Label::new(Some("Checking for a newer version…"));
    message.set_wrap(true);
    message.set_max_width_chars(48);
    message.set_xalign(0.0);
    message.set_halign(Align::Start);
    message.set_selectable(true);
    message.set_can_focus(false);
    container.append(&message);

    let buttons = GtkBox::new(Orientation::Horizontal, 8);
    buttons.set_halign(Align::End);
    let action = gtk4::Button::with_label("Update Now");
    action.set_visible(false);
    let close = gtk4::Button::with_label("Close");
    buttons.append(&action);
    buttons.append(&close);
    container.append(&buttons);
    win.set_child(Some(&container));

    {
        let win = win.clone();
        close.connect_clicked(move |_| win.close());
    }

    // The window stays open while an update is being installed, so the result
    // isn't missed.
    let installing = Rc::new(Cell::new(false));
    {
        let slot = Rc::clone(&state.update_window);
        let installing = Rc::clone(&installing);
        win.connect_close_request(move |_| {
            if installing.get() {
                return glib::Propagation::Stop;
            }
            *slot.borrow_mut() = None;
            glib::Propagation::Proceed
        });
    }

    *state.update_window.borrow_mut() = Some(win.clone());
    win.present();

    let app = state.window.application();
    glib::spawn_future_local(async move {
        let current = env!("CARGO_PKG_VERSION");
        let update = match run_in_background(update::check).await {
            Ok(Some(update)) => update,
            Ok(None) => {
                message.set_text(&format!("You have the newest version ({current})."));
                return;
            }
            Err(problem) => {
                message.set_text(&format!(
                    "{problem}\n\nYou have version {current}. Releases are listed at {}",
                    update::RELEASES_URL
                ));
                return;
            }
        };

        let version = update.version;
        message.set_text(&format!(
            "Version {version} is available. You have {current}.\n\n\
             Updating downloads it from GitHub and asks for your password to install it. \
             Your settings are kept."
        ));
        action.set_visible(true);

        let updated = Rc::new(Cell::new(false));
        action.connect_clicked(move |action| {
            if updated.get() {
                update::request_restart();
                if let Some(app) = &app {
                    app.quit();
                }
                return;
            }

            action.set_sensitive(false);
            close.set_sensitive(false);
            installing.set(true);
            message.set_text(&format!("Downloading version {version}…"));

            let update = update.clone();
            let action = action.clone();
            let close = close.clone();
            let message = message.clone();
            let installing = Rc::clone(&installing);
            let updated = Rc::clone(&updated);
            glib::spawn_future_local(async move {
                let result = match run_in_background(move || update::download(&update)).await {
                    Ok(deb) => {
                        message.set_text(&format!(
                            "Installing version {version}…\n\nEnter your password if you are asked for it."
                        ));
                        run_in_background(move || update::install(&deb)).await
                    }
                    Err(problem) => Err(problem),
                };

                match result {
                    Ok(()) => {
                        updated.set(true);
                        action.set_label("Restart Now");
                        close.set_label("Later");
                        message.set_text(&format!(
                            "Version {version} is installed. Restart Ward's System Monitor to use it."
                        ));
                    }
                    Err(problem) => {
                        action.set_label("Try Again");
                        message.set_text(&problem);
                    }
                }
                installing.set(false);
                action.set_sensitive(true);
                close.set_sensitive(true);
            });
        });
    });
}

/// Runs slow work without freezing the windows.
async fn run_in_background<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    gtk4::gio::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err("Something went wrong in Ward's System Monitor.".to_string()))
}

fn color_row<F>(label: &str, initial_hex: &str, on_change: F) -> GtkBox
where
    F: Fn(String) + 'static,
{
    let row = GtkBox::new(Orientation::Horizontal, 6);
    let lbl = Label::new(Some(label));
    lbl.set_halign(Align::Start);
    lbl.set_hexpand(true);
    row.append(&lbl);

    let button = ColorButton::with_rgba(&hex_to_rgba(initial_hex));
    button.set_use_alpha(false);

    button.connect_color_set(move |btn| {
        let hex = rgba_to_hex(&btn.rgba());
        on_change(hex);
    });

    row.append(&button);
    row
}

#[allow(deprecated)]
fn apply_colors(
    provider: &CssProvider,
    bg_hex: &str,
    fg_hex: &str,
    font_size: u32,
    help_font_size: u32,
) {
    let desc_fs = font_size.saturating_sub(1).max(6);
    let css = format!(
        "window.sparky {{ background-color: {bg}; color: {fg}; }}\n\
         popover.sparky, popover.sparky box {{ background-color: {bg}; color: {fg}; }}\n\
         window.sparky label, popover.sparky label {{ color: {fg}; font-size: {fs}pt; }}\n\
         window.sparky label.proc-desc {{ color: {fg}; opacity: 0.78; font-size: {desc_fs}pt; }}\n\
         window.sparky label.proc-desc link {{ color: {fg}; text-decoration: underline; }}\n\
         window.sparky.help label {{ font-size: {hfs}pt; }}\n\
         window.sparky tooltip {{ background-color: {bg}; color: {fg}; border: 1px solid {fg}; }}\n\
         window.sparky list, window.sparky list > row,\n\
         window.sparky list > row:hover, window.sparky list > row:selected {{\n\
             background-color: {bg};\n\
         }}\n\
         window.sparky scrolledwindow, window.sparky.help scrolledwindow {{\n\
             background-color: {bg};\n\
         }}\n\
         window.sparky expander > title, window.sparky expander > button {{\n\
             color: {fg}; font-size: {fs}pt;\n\
         }}\n\
         window.sparky button, popover.sparky button {{\n\
             background-image: none;\n\
             background-color: {bg}; color: {fg}; font-size: {fs}pt;\n\
             border: 1px solid {fg}; border-radius: 4px; padding: 4px 10px;\n\
         }}\n\
         window.sparky button:hover, popover.sparky button:hover {{\n\
             background-image: none;\n\
             background-color: {fg}; color: {bg};\n\
         }}\n\
         window.sparky button:hover label, popover.sparky button:hover label {{\n\
             color: {bg};\n\
         }}\n\
         window.sparky button:disabled {{\n\
             background-image: none;\n\
             background-color: {bg}; color: {fg}; opacity: 0.45;\n\
             border-color: {fg};\n\
         }}\n\
         window.sparky list > row:selected {{\n\
             background-color: alpha({fg}, 0.2);\n\
             box-shadow: inset 4px 0 {fg};\n\
         }}\n\
         window.sparky list > row:selected button {{\n\
             background-color: {fg}; font-weight: bold;\n\
         }}\n\
         window.sparky list > row:selected button label {{ color: {bg}; }}\n\
         window.sparky list > row:selected button:disabled {{\n\
             background-color: {bg}; opacity: 1;\n\
             border-width: 2px; padding: 3px 9px;\n\
         }}\n\
         window.sparky list > row:selected button:disabled label {{ color: {fg}; }}\n",
        bg = bg_hex,
        fg = fg_hex,
        fs = font_size,
        desc_fs = desc_fs,
        hfs = help_font_size,
    );
    provider.load_from_data(&css);
}

fn setup_tray(state: AppState) {
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::with_id("show", "Show / Hide", true, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("settings", "Settings", true, None));
    let _ = menu.append(&MenuItem::with_id("help", "Help", true, None));
    let _ = menu.append(&MenuItem::with_id("update", "Check for Updates", true, None));
    let _ = menu.append(&MenuItem::with_id("about", "About", true, None));
    let _ = menu.append(&MenuItem::with_id("donate", "♥ Donate", true, None));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("quit", "Quit", true, None));

    let icon = match build_tray_icon() {
        Ok(i) => i,
        Err(_) => return,
    };

    if let Ok(tray) = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_icon(icon)
        // XFCE shows no tooltip without a title, and the title is also used as
        // the tooltip's heading.
        .with_title("Ward's System Monitor")
        .build()
    {
        Box::leak(Box::new(tray));
        watch_for_tray(&state);
    }

    let menu_channel = MenuEvent::receiver();
    let tray_channel = TrayIconEvent::receiver();

    glib::timeout_add_local(Duration::from_millis(50), move || {
        while let Ok(event) = menu_channel.try_recv() {
            match event.id().as_ref() {
                "show" => toggle_window(&state),
                "settings" => open_settings(&state),
                "help" => show_help(&state),
                "update" => open_update(&state),
                "about" => show_about(&state.window),
                "donate" => open_donate_page(),
                "quit" => {
                    if let Some(app) = state.window.application() {
                        app.quit();
                    }
                }
                _ => {}
            }
        }
        while let Ok(event) = tray_channel.try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_window(&state);
            }
        }
        glib::ControlFlow::Continue
    });
}

/// Keeps track of whether the desktop has a tray. At login, the tray can be
/// ready a moment after the app starts. The icon itself needs no help: it
/// appears by itself when the tray does.
fn watch_for_tray(state: &AppState) {
    let on_change = |in_tray: bool| {
        let state = state.clone();
        move || {
            state.in_tray.set(in_tray);
            apply_taskbar_button(&state);
        }
    };
    let appeared = on_change(true);
    let vanished = on_change(false);
    gio::bus_watch_name(
        gio::BusType::Session,
        "org.kde.StatusNotifierWatcher",
        gio::BusNameWatcherFlags::NONE,
        move |_, _, _| appeared(),
        move |_, _| vanished(),
    );
}

fn build_tray_icon() -> Result<Icon, tray_icon::BadIcon> {
    const SIZE: u32 = 32;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let idx = ((y * SIZE + x) * 4) as usize;
            let in_screen = x >= 6 && x < SIZE - 6 && y >= 6 && y < SIZE - 10;
            let in_stand =
                x >= SIZE / 2 - 3 && x <= SIZE / 2 + 3 && y >= SIZE - 10 && y < SIZE - 4;
            let in_base = x >= 8 && x < SIZE - 8 && y >= SIZE - 5 && y < SIZE - 2;
            if in_screen {
                rgba[idx] = 0xfa;
                rgba[idx + 1] = 0xfa;
                rgba[idx + 2] = 0xfa;
                rgba[idx + 3] = 0xff;
            } else if in_stand || in_base {
                rgba[idx] = 0x2e;
                rgba[idx + 1] = 0x34;
                rgba[idx + 2] = 0x36;
                rgba[idx + 3] = 0xff;
            } else {
                rgba[idx] = 0x00;
                rgba[idx + 1] = 0x00;
                rgba[idx + 2] = 0x00;
                rgba[idx + 3] = 0x00;
            }
        }
    }

    Icon::from_rgba(rgba, SIZE, SIZE)
}

fn show_help(state: &AppState) {
    let win = Window::builder()
        .title("Ward's System Monitor — Help")
        .default_width(760)
        .default_height(600)
        .resizable(true)
        .build();
    win.add_css_class("sparky");
    win.add_css_class("help");

    if let Some(app) = state.window.application() {
        win.set_application(Some(&app));
    }

    attach_help_font_shortcuts(&win, state);

    let scrolled = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .build();
    scrolled.set_vexpand(true);
    scrolled.set_hexpand(true);

    let label = Label::new(Some(HELP_TEXT));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_halign(Align::Start);
    label.set_margin_top(16);
    label.set_margin_bottom(16);
    label.set_margin_start(16);
    label.set_margin_end(16);
    label.set_selectable(true);

    scrolled.set_child(Some(&label));
    win.set_child(Some(&scrolled));
    win.present();
}

/// Opens the Ko-fi page in the default web browser.
fn open_donate_page() {
    if let Err(e) = gtk4::gio::AppInfo::launch_default_for_uri(
        DONATE_URL,
        None::<&gtk4::gio::AppLaunchContext>,
    ) {
        eprintln!("Could not open a web browser ({e}). The donate page is {DONATE_URL}");
    }
}

fn show_about(window: &ApplicationWindow) {
    let about = AboutDialog::builder()
        .modal(true)
        .program_name("Ward's System Monitor")
        .version(env!("CARGO_PKG_VERSION"))
        .comments("A small desktop system monitor showing CPU, RAM, and temperature.")
        .website("https://github.com/Triqstr/sparky-monitor")
        .license_type(gtk4::License::MitX11)
        .build();
    about.set_transient_for(Some(window));
    about.present();
}

fn hex_to_rgba(hex: &str) -> RGBA {
    RGBA::parse(hex).unwrap_or(RGBA::BLACK)
}

pub fn rgba_to_hex(rgba: &RGBA) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (rgba.red() * 255.0).round() as u8,
        (rgba.green() * 255.0).round() as u8,
        (rgba.blue() * 255.0).round() as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::is_critical_process;

    #[test]
    fn desktop_programs_are_protected() {
        for name in [
            "xfce4-session",
            "xfce4-panel",
            "xfce4-power-man",
            "xfwm4",
            "xfdesktop",
            "xfsettingsd",
            "panel-8-systray",
            "gnome-session-b",
            "cinnamon-sessio",
            "mate-session",
            "Xorg",
        ] {
            assert!(is_critical_process(name), "{name} should be Don't Kill");
        }
    }

    #[test]
    fn ordinary_apps_can_be_closed() {
        for name in ["firefox", "vidcut", "xfce4-taskmanag", "mousepad", "Thunar"] {
            assert!(!is_critical_process(name), "{name} should be closable");
        }
    }
}
