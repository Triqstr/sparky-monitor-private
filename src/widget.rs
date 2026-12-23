use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

use gdk4_x11::X11Surface;
use gtk4::gdk::{ModifierType, RGBA};
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, CheckButton, ColorButton, CssProvider,
    EventControllerKey, Expander, GestureClick, Label, ListBox, ListBoxRow, Orientation,
    PolicyType, ScrolledWindow, SelectionMode, SpinButton, Window,
};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ClientMessageEvent, ConnectionExt as _, EventMask,
};

use crate::monitor::{refresh_interval, Monitor};
use crate::sensors;
use crate::settings::Settings;

const MAX_PROCESS_ROWS: usize = 20;

const HELP_TEXT: &str = concat!(
    "Sparky Monitor — Help & Feature Guide\n",
    "\n",
    "OVERVIEW\n",
    "Sparky Monitor is a small desktop system monitor. The main widget shows live CPU usage, RAM usage, and CPU temperature. It refreshes automatically.\n",
    "\n",
    "MAIN WIDGET\n",
    "• Shows CPU %, RAM, and temperature.\n",
    "• Drag it anywhere on the screen.\n",
    "• Right-click it to open the menu.\n",
    "• Minimize hides it to the tray without losing its position; showing it again puts it back where it was.\n",
    "\n",
    "TRAY ICON\n",
    "• Left-click the tray icon to show or hide the widget.\n",
    "• Right-click the tray icon for Show / Hide, Settings, Help, About, and Quit.\n",
    "\n",
    "RIGHT-CLICK MENU ON THE WIDGET\n",
    "• Minimize — hides the widget (keeps its position in memory).\n",
    "• Show — brings the widget back.\n",
    "• Processes — opens the Processes window.\n",
    "• Settings — opens the color settings window.\n",
    "• Help — opens this help window.\n",
    "• About — shows version and description.\n",
    "• Quit — closes Sparky Monitor.\n",
    "\n",
    "PROCESSES WINDOW\n",
    "• Opens as a separate window above the widget.\n",
    "• Shows the 20 processes using the most memory, highest first, and updates every 2 seconds.\n",
    "• The Help expander explains how to read the window; click it to collapse or expand.\n",
    "• Columns: Process (PID), Memory (RAM), Status, Action.\n",
    "• Hover over column titles or rows for plain-English explanations.\n",
    "• Status meanings: Running (using CPU), Sleeping (waiting), Waiting for disk (I/O), Stopped (paused), Zombie (finished but not cleaned up), Idle (kernel thread), Dead (exiting).\n",
    "• Safe To Kill — the process belongs to you and is not a critical system or desktop process. Clicking sends a polite termination signal (SIGTERM). Most apps close cleanly; some may ask to save work.\n",
    "• Don't Kill — Sparky Monitor will not touch this process. This includes system processes, root-owned processes, kernel threads, your desktop session, this app itself, and its parent chain (terminal/shell).\n",
    "• The Action button is disabled for Don't Kill processes to prevent accidents.\n",
    "• After clicking Safe To Kill, the button shows Terminating… until the process exits.\n",
    "• The status line near the top reports the result of the last action.\n",
    "• Scrolling is preserved while the list refreshes.\n",
    "• This view is otherwise read-only: it never changes process priorities or system settings.\n",
    "\n",
    "SETTINGS WINDOW\n",
    "• Background — choose the background color for the widget, right-click menu, and Processes window.\n",
    "• Font — choose the text color for those same windows.\n",
    "• Help font size — choose the text size used in this Help window.\n",
    "• Always on top — keep the widget above other normal windows (X11 / XFCE only).\n",
    "• Changes apply immediately and are saved to your config file.\n",
    "• The Settings window itself keeps the normal system theme so its controls stay easy to read.\n",
    "\n",
    "KEYBOARD SHORTCUTS\n",
    "When the main widget or the Processes window has focus:\n",
    "• Ctrl+plus (or Ctrl+=) — increase font size.\n",
    "• Ctrl+minus — decrease font size.\n",
    "• Ctrl+0 — reset font size to the default (11 pt).\n",
    "Font size is saved and applies to the widget, popover, and Processes window.\n",
    "When the Help window has focus:\n",
    "• Ctrl+plus / Ctrl+minus — change the Help text size.\n",
    "• Ctrl+0 — reset the Help text size to the default (11 pt).\n",
    "The Help text size is saved separately as help_font_size.\n",
    "\n",
    "CONFIG FILE\n",
    "Settings are stored in:\n",
    "~/.config/sparky-monitor/settings.conf\n",
    "(or $XDG_CONFIG_HOME/sparky-monitor/settings.conf if set).\n",
    "It contains bg_color, fg_color, font_size, help_font_size, and always_on_top. You can edit it manually if you like, then restart the app.\n",
    "\n",
    "SAFETY NOTES\n",
    "• Sparky Monitor never kills Don't Kill processes.\n",
    "• Killing a process is permanent for that running instance; unsaved work may be lost. Use Safe To Kill only when you recognize the app and want it closed.\n",
    "• If a process ignores the polite signal, it may remain running; Sparky Monitor does not force-kill (SIGKILL) to avoid data loss.\n",
    "• System temperature may show N/A if your hardware does not expose a readable CPU sensor.\n"
);

#[derive(Clone)]
struct AppState {
    window: ApplicationWindow,
    css_provider: CssProvider,
    settings: Rc<RefCell<Settings>>,
    settings_window: Rc<RefCell<Option<Window>>>,
    processes_window: Rc<RefCell<Option<Window>>>,
    shown: Rc<Cell<bool>>,
}

pub fn create_widget(app: &Application) {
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
        .title("Sparky Monitor")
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

    glib::timeout_add_local(refresh_interval(), move || {
        let mut monitor = monitor_ref.borrow_mut();
        monitor.refresh();

        cpu_label.set_text(&format!("CPU: {:.1}%", monitor.cpu_usage()));
        memory_label.set_text(&format!("RAM: {}", monitor.memory_display()));

        let temperature_text = sensors::cpu_temperature()
            .map(|value| format!("Temperature: {value:.1} °C"))
            .unwrap_or_else(|| "Temperature: N/A".to_string());

        temperature_label.set_text(&temperature_text);

        glib::ControlFlow::Continue
    });

    let state = AppState {
        window: window.clone(),
        css_provider: css_provider.clone(),
        settings: Rc::clone(&settings_rc),
        settings_window: Rc::new(RefCell::new(None)),
        processes_window: Rc::new(RefCell::new(None)),
        shown: Rc::new(Cell::new(true)),
    };

    // Apply always-on-top once the window has a real X11 surface.
    {
        let state_for_realize = state.clone();
        window.connect_realize(move |_| {
            apply_always_on_top(&state_for_realize);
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
            ("Settings", "settings"),
            ("Help", "help"),
            ("About", "about"),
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
                    "settings" => open_settings(&state_for_button),
                    "help" => show_help(&state_for_button),
                    "about" => show_about(&state_for_button.window),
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
        popover.set_parent(&window_for_menu);
        popover.popup();
    });

    setup_tray(state);

    window.add_controller(click);
    window.present();
}

fn apply_always_on_top(state: &AppState) {
    let on_top = state.settings.borrow().always_on_top;
    set_always_on_top(&state.window, on_top);
}

fn set_always_on_top(window: &ApplicationWindow, on_top: bool) {
    let Some(surface) = window.surface() else {
        return;
    };
    let Some(x11_surface) = surface.downcast_ref::<X11Surface>() else {
        // Not running on X11 (e.g. native Wayland) — silently do nothing.
        return;
    };
    let xid = x11_surface.xid() as u32;

    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        return;
    };
    let root = conn.setup().roots[screen_num].root;

    let Ok(state_cookie) = conn.intern_atom(false, b"_NET_WM_STATE") else {
        return;
    };
    let Ok(above_cookie) = conn.intern_atom(false, b"_NET_WM_STATE_ABOVE") else {
        return;
    };
    let state_atom = match state_cookie.reply() {
        Ok(r) => r.atom,
        Err(_) => return,
    };
    let above_atom = match above_cookie.reply() {
        Ok(r) => r.atom,
        Err(_) => return,
    };

    // _NET_WM_STATE action: 0 = remove, 1 = add, 2 = toggle.
    let action: u32 = if on_top { 1 } else { 0 };

    let event = ClientMessageEvent {
        response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window: xid,
        type_: state_atom,
        data: [action, above_atom, 0, 1, 0].into(),
    };

    let _ = conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        event,
    );
    let _ = conn.flush();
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

fn show_window(state: &AppState) {
    state.window.present();
    state.shown.set(true);
}

fn toggle_window(state: &AppState) {
    if state.shown.get() {
        hide_window(state);
    } else {
        show_window(state);
    }
}

#[derive(Clone)]
struct ProcessInfo {
    pid: u32,
    name: String,
    rss_kb: u64,
    state: char,
    safe_to_kill: bool,
}

struct RowData {
    pid: Option<u32>,
    name: String,
    safe: bool,
    terminating: bool,
}

struct ProcessRow {
    row: ListBoxRow,
    name: Label,
    mem: Label,
    state: Label,
    button: gtk4::Button,
    data: Rc<RefCell<RowData>>,
}

fn open_processes(state: &AppState) {
    if let Some(win) = state.processes_window.borrow().as_ref() {
        win.present();
        return;
    }

    let win = Window::builder()
        .title("Sparky Monitor — Processes")
        .default_width(660)
        .default_height(520)
        .resizable(true)
        .build();
    win.add_css_class("sparky");

    if let Some(app) = state.window.application() {
        win.set_application(Some(&app));
    }
    // Keep the Processes window on top of the main widget window.
    if state.shown.get() {
        win.set_transient_for(Some(&state.window));
    }

    attach_font_shortcuts(&win, state);

    let outer = GtkBox::new(Orientation::Vertical, 8);
    outer.set_margin_top(12);
    outer.set_margin_bottom(12);
    outer.set_margin_start(12);
    outer.set_margin_end(12);

    // Collapsible help: intro + status hints.
    let help_box = GtkBox::new(Orientation::Vertical, 6);
    help_box.set_margin_top(6);
    help_box.set_margin_bottom(6);

    let intro = Label::new(Some(
        "What is this window?\n\
         Every app and background service on your computer is a \"process\". \
         This list shows the 20 processes using the most memory right now, sorted from highest to lowest.\n\
         Hover over any column title or row for plain-English explanations. \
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

    let col_proc = Label::new(Some("Process (PID)"));
    col_proc.set_halign(Align::Start);
    col_proc.set_hexpand(true);
    col_proc.set_xalign(0.0);
    col_proc.set_tooltip_text(Some(
        "The program's name and its Process ID (PID). Every running program gets a unique number so the system can identify it.",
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
        "\"Safe To Kill\" means this process belongs to you and is not a critical system or desktop process. Click it to politely ask the process to close. \"Don't Kill\" means Sparky Monitor will not touch it, to protect your system.",
    ));

    header.append(&col_proc);
    header.append(&col_mem);
    header.append(&col_state);
    header.append(&col_action);
    outer.append(&header);

    let list = ListBox::new();
    list.set_selection_mode(SelectionMode::None);

    // Create the row widgets once; refreshes update them in place so the
    // scrolled window never loses its scroll position.
    let rows = Rc::new(build_process_rows(&list, &status));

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

    update_process_rows(rows.as_slice(), &summary);

    let alive = Rc::new(Cell::new(true));
    let rows_for_timer = Rc::clone(&rows);
    let summary_for_timer = summary.clone();
    let alive_for_timer = Rc::clone(&alive);

    glib::timeout_add_local(Duration::from_secs(2), move || {
        if !alive_for_timer.get() {
            return glib::ControlFlow::Break;
        }
        update_process_rows(rows_for_timer.as_slice(), &summary_for_timer);
        glib::ControlFlow::Continue
    });

    let slot = Rc::clone(&state.processes_window);
    win.connect_close_request(move |_| {
        alive.set(false);
        *slot.borrow_mut() = None;
        glib::Propagation::Proceed
    });

    *state.processes_window.borrow_mut() = Some(win.clone());
    win.present();
}

fn build_process_rows(list: &ListBox, status: &Label) -> Vec<ProcessRow> {
    let mut rows = Vec::with_capacity(MAX_PROCESS_ROWS);

    for _ in 0..MAX_PROCESS_ROWS {
        let row = ListBoxRow::new();
        let hbox = GtkBox::new(Orientation::Horizontal, 12);
        hbox.set_margin_top(6);
        hbox.set_margin_bottom(6);
        hbox.set_margin_start(10);
        hbox.set_margin_end(10);

        let name_label = Label::new(None);
        name_label.set_halign(Align::Start);
        name_label.set_hexpand(true);
        name_label.set_xalign(0.0);
        name_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);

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
        button.set_sensitive(false);

        let data = Rc::new(RefCell::new(RowData {
            pid: None,
            name: String::new(),
            safe: false,
            terminating: false,
        }));

        {
            let data_for_click = Rc::clone(&data);
            let status_for_click = status.clone();
            let weak_button = button.downgrade();

            button.connect_clicked(move |_| {
                let (pid, name) = {
                    let mut d = data_for_click.borrow_mut();
                    if !d.safe || d.terminating {
                        return;
                    }
                    let Some(pid) = d.pid else {
                        return;
                    };
                    d.terminating = true;
                    (pid, d.name.clone())
                };

                if let Some(btn) = weak_button.upgrade() {
                    btn.set_label("Terminating…");
                    btn.set_sensitive(false);
                }

                let result = Command::new("kill")
                    .arg("-TERM")
                    .arg(pid.to_string())
                    .status();

                match result {
                    Ok(exit_status) if exit_status.success() => {
                        status_for_click.set_text(&format!(
                            "Asked {name} (PID {pid}) to close. It should exit shortly. If it doesn't, it may be ignoring the request."
                        ));
                    }
                    Ok(exit_status) => {
                        let code = exit_status
                            .code()
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "unknown".to_string());
                        status_for_click.set_text(&format!(
                            "Could not stop {name} (PID {pid}): kill exited with code {code}."
                        ));

                        let safe = {
                            let mut d = data_for_click.borrow_mut();
                            d.terminating = false;
                            d.safe
                        };

                        if let Some(btn) = weak_button.upgrade() {
                            btn.set_label(if safe { "Safe To Kill" } else { "Don't Kill" });
                            btn.set_sensitive(safe);
                        }
                    }
                    Err(err) => {
                        status_for_click.set_text(&format!(
                            "Could not stop {name} (PID {pid}): {err}."
                        ));

                        let safe = {
                            let mut d = data_for_click.borrow_mut();
                            d.terminating = false;
                            d.safe
                        };

                        if let Some(btn) = weak_button.upgrade() {
                            btn.set_label(if safe { "Safe To Kill" } else { "Don't Kill" });
                            btn.set_sensitive(safe);
                        }
                    }
                }
            });
        }

        hbox.append(&name_label);
        hbox.append(&mem_label);
        hbox.append(&state_col);
        hbox.append(&button);
        row.set_child(Some(&hbox));

        list.append(&row);
        rows.push(ProcessRow {
            row,
            name: name_label,
            mem: mem_label,
            state: state_col,
            button,
            data,
        });
    }

    rows
}

fn update_process_rows(rows: &[ProcessRow], summary: &Label) {
    let summary_text = match read_memory_summary() {
        Some(text) => format!(
            "{text}\nShowing the {MAX_PROCESS_ROWS} processes using the most memory. Updates every 2 seconds."
        ),
        None => format!(
            "Showing the {MAX_PROCESS_ROWS} processes using the most memory. Updates every 2 seconds."
        ),
    };
    summary.set_text(&summary_text);

    let procs = read_processes(MAX_PROCESS_ROWS);

    for (i, pr) in rows.iter().enumerate() {
        if let Some(p) = procs.get(i) {
            pr.row.set_visible(true);
            pr.name.set_text(&format!("{}  (PID {})", p.name, p.pid));

            let mem_text = format_kb(p.rss_kb);
            pr.mem.set_text(&mem_text);

            let (status_short, status_expl) = state_label(p.state);
            pr.state.set_text(status_short);

            let terminating = {
                let mut d = pr.data.borrow_mut();
                if d.pid != Some(p.pid) {
                    d.terminating = false;
                }
                d.pid = Some(p.pid);
                d.name = p.name.clone();
                d.safe = p.safe_to_kill;
                d.terminating
            };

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

            pr.row.set_tooltip_text(Some(&format!(
                "Program: {} (Process ID {})\n\
                 Memory used: {}\n\
                 What it is doing: {} — {}.\n\n\
                 A process is simply a running program or background service. \
                 It uses its own space in memory (RAM) so it doesn't interfere with other programs.",
                p.name, p.pid, mem_text, status_short, status_expl
            )));
        } else {
            {
                let mut d = pr.data.borrow_mut();
                d.pid = None;
                d.terminating = false;
            }
            pr.row.set_visible(false);
        }
    }
}

fn read_processes(limit: usize) -> Vec<ProcessInfo> {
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

            // Skip kernel idle threads with no user memory to keep the list
            // approachable for new users.
            if rss_kb == 0 && state == 'I' {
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

            procs.push(ProcessInfo {
                pid,
                name: comm,
                rss_kb,
                state,
                safe_to_kill,
            });
        }
    }

    procs.sort_by(|a, b| b.rss_kb.cmp(&a.rss_kb));
    procs.truncate(limit);
    procs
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

fn read_ppid(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let close_paren = stat.rfind(')')?;
    let rest = stat.get(close_paren + 2..)?;
    let mut parts = rest.split_whitespace();
    let _state = parts.next()?;
    parts.next()?.parse::<u32>().ok()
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
        .title("Sparky Monitor Settings")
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

    // Always on top (X11 only; hidden on other backends).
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
    let css = format!(
        "window.sparky {{ background-color: {bg}; color: {fg}; }}\n\
         popover.sparky, popover.sparky box {{ background-color: {bg}; color: {fg}; }}\n\
         window.sparky label, popover.sparky label {{ color: {fg}; font-size: {fs}pt; }}\n\
         window.sparky list, window.sparky list > row,\n\
         window.sparky list > row:hover, window.sparky list > row:selected {{ \
             background-color: {bg}; \
         }}\n\
         window.sparky scrolledwindow {{ background-color: {bg}; }}\n\
         window.sparky expander > title, window.sparky expander > button,\n\
         window.sparky expander button {{ \
             background-color: transparent; \
             background-image: none; \
             border: none; \
             box-shadow: none; \
             color: {fg}; \
         }}\n\
         window.sparky list row button, window.sparky list row button:hover {{ \
             background-color: {bg}; \
             background-image: none; \
             color: {fg}; \
             border: 1px solid {fg}; \
         }}\n\
         window.sparky list row button:disabled {{ \
             color: {fg}; \
             opacity: 0.55; \
         }}\n\
         popover.sparky button {{ \
             background-color: {bg}; \
             background-image: none; \
             color: {fg}; \
             border: 1px solid {fg}; \
         }}\n\
         window.sparky-help label {{ font-size: {hfs}pt; }}",
        bg = bg_hex,
        fg = fg_hex,
        fs = font_size,
        hfs = help_font_size,
    );
    provider.load_from_data(&css);
}

fn hex_to_rgba(hex: &str) -> RGBA {
    let s = hex.trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(0) as f32 / 255.0;
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(0) as f32 / 255.0;
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(0) as f32 / 255.0;
        RGBA::new(r, g, b, 1.0)
    } else {
        RGBA::new(0.0, 0.0, 0.0, 1.0)
    }
}

fn rgba_to_hex(c: &RGBA) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c.red() * 255.0).round() as u8,
        (c.green() * 255.0).round() as u8,
        (c.blue() * 255.0).round() as u8
    )
}

fn setup_tray(state: AppState) {
    let menu = Menu::new();
    let toggle_item = MenuItem::new("Show / Hide", true, None);
    let settings_item = MenuItem::new("Settings", true, None);
    let help_item = MenuItem::new("Help", true, None);
    let separator = PredefinedMenuItem::separator();
    let about_item = MenuItem::new("About", true, None);
    let quit_item = MenuItem::new("Quit", true, None);

    menu.append(&toggle_item).expect("append toggle");
    menu.append(&settings_item).expect("append settings");
    menu.append(&help_item).expect("append help");
    menu.append(&separator).expect("append separator");
    menu.append(&about_item).expect("append about");
    menu.append(&quit_item).expect("append quit");

    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Sparky Monitor")
        .with_icon(build_tray_icon())
        .build()
    {
        Ok(tray) => tray,
        Err(err) => {
            eprintln!("Sparky Monitor: failed to create tray icon: {err}");
            return;
        }
    };

    let toggle_id = toggle_item.id().clone();
    let settings_id = settings_item.id().clone();
    let help_id = help_item.id().clone();
    let about_id = about_item.id().clone();
    let quit_id = quit_item.id().clone();

    glib::timeout_add_local(Duration::from_millis(50), move || {
        let _ = &tray;

        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_window(&state);
            }
        }

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == toggle_id {
                toggle_window(&state);
            } else if event.id == settings_id {
                open_settings(&state);
            } else if event.id == help_id {
                show_help(&state);
            } else if event.id == about_id {
                show_about(&state.window);
            } else if event.id == quit_id {
                if let Some(app) = state.window.application() {
                    app.quit();
                }
            }
        }

        glib::ControlFlow::Continue
    });
}

fn show_help(state: &AppState) {
    let win = Window::builder()
        .title("Sparky Monitor — Help")
        .default_width(640)
        .default_height(560)
        .resizable(true)
        .build();
    win.add_css_class("sparky-help");

    if let Some(app) = state.window.application() {
        win.set_application(Some(&app));
    }
    if state.shown.get() {
        win.set_transient_for(Some(&state.window));
    }

    attach_help_font_shortcuts(&win, state);

    let scrolled = ScrolledWindow::builder()
        .hscrollbar_policy(PolicyType::Never)
        .vscrollbar_policy(PolicyType::Automatic)
        .build();

    let label = Label::new(Some(HELP_TEXT));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_halign(Align::Start);
    label.set_margin_top(16);
    label.set_margin_bottom(16);
    label.set_margin_start(16);
    label.set_margin_end(16);

    scrolled.set_child(Some(&label));
    win.set_child(Some(&scrolled));
    win.present();
}

fn show_about(window: &ApplicationWindow) {
    let dialog = gtk4::AboutDialog::builder()
        .transient_for(window)
        .modal(true)
        .program_name("Sparky Monitor")
        .version("0.1.0")
        .comments("A lightweight desktop system monitor.")
        .build();

    dialog.present();
}

fn build_tray_icon() -> Icon {
    const SIZE: u32 = 16;
    let mut rgba = vec![0u8; (SIZE * SIZE * 4) as usize];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let i = ((y * SIZE + x) * 4) as usize;

            let is_screen = x >= 1 && x < SIZE - 1 && y >= 1 && y < SIZE - 5;
            let is_stand = (x == SIZE / 2 - 1 || x == SIZE / 2)
                && y >= SIZE - 5
                && y < SIZE - 2;
            let is_base = y == SIZE - 2 && x >= 4 && x < SIZE - 4;

            if is_screen || is_stand || is_base {
                rgba[i] = 120;
                rgba[i + 1] = 180;
                rgba[i + 2] = 255;
                rgba[i + 3] = 255;
            }
        }
    }

    Icon::from_rgba(rgba, SIZE, SIZE).expect("invalid RGBA data for tray icon")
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
