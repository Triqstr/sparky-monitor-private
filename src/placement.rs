//! Remembers where the widget is on the screen and puts it back there.
//!
//! This works on X11 only. Wayland doesn't let an app see or choose where its
//! windows are.

use std::error::Error;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt as _, KeyButMask, MapState};
use x11rb::rust_connection::RustConnection;

/// How long to keep putting the widget back after the app starts or the
/// monitors change. At login, the window manager and a second monitor can
/// take a moment to be ready, and either one can move the widget.
const SETTLE_TIME: Duration = Duration::from_secs(3);

/// How much of the widget must be on a monitor for a position to be used.
const MIN_VISIBLE: i32 = 32;

/// The widget's top left corner, in screen pixels.
pub type Position = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

pub struct Placement {
    conn: RustConnection,
    root: u32,
    xid: u32,
    desktop_size_atom: u32,
    monitors: Vec<Rect>,
    /// The desktop size according to the window manager. It can lag behind
    /// the monitors, and until it catches up the widget can't be moved onto
    /// a new one.
    desktop_size: Vec<u32>,
    settle_until: Option<Instant>,
    /// Where the widget was at the last look.
    last_seen: Option<Position>,
    /// Where the widget rests now. Any other place means the user moved it.
    resting: Option<Position>,
}

impl Placement {
    pub fn new(xid: u32) -> Result<Self, Box<dyn Error>> {
        let (conn, screen_num) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen_num].root;
        let desktop_size_atom = conn
            .intern_atom(false, b"_NET_DESKTOP_GEOMETRY")?
            .reply()?
            .atom;
        Ok(Self {
            conn,
            root,
            xid,
            desktop_size_atom,
            monitors: Vec::new(),
            desktop_size: Vec::new(),
            settle_until: None,
            last_seen: None,
            resting: None,
        })
    }

    pub fn is_settling(&self) -> bool {
        self.settle_until.is_some()
    }

    /// Call this regularly. It puts the widget back at `saved` when needed,
    /// and returns the new position once the user has moved it.
    pub fn check(&mut self, saved: Option<Position>) -> Result<Option<Position>, Box<dyn Error>> {
        let Some(widget) = self.widget()? else {
            // Minimized or not showing yet.
            return Ok(None);
        };
        let position = (widget.x, widget.y);

        let monitors = self.read_monitors()?;
        let desktop_size = self.read_desktop_size()?;
        if monitors != self.monitors || desktop_size != self.desktop_size {
            self.monitors = monitors;
            self.desktop_size = desktop_size;
            self.settle_until = Some(Instant::now() + SETTLE_TIME);
        }

        if let Some(until) = self.settle_until {
            let target = saved.filter(|&(x, y)| is_visible(Rect { x, y, ..widget }, &self.monitors));
            if target.is_some_and(|target| target != position) {
                if self.is_being_dragged(widget)? {
                    // The user's choice wins, so save wherever it ends up.
                    self.settle_until = None;
                    self.resting = None;
                    return Ok(None);
                }
                if let Some((x, y)) = target {
                    self.move_to(x, y)?;
                }
            }
            if Instant::now() >= until {
                self.settle_until = None;
                self.resting = Some(position);
            }
            self.last_seen = Some(position);
            return Ok(None);
        }

        // Wait until the widget stops moving.
        if self.last_seen != Some(position) {
            self.last_seen = Some(position);
            return Ok(None);
        }
        Ok(self.note_move(position))
    }

    /// The position to save when the app closes, if the user has just moved
    /// the widget.
    pub fn check_before_closing(&mut self) -> Result<Option<Position>, Box<dyn Error>> {
        if self.is_settling() {
            return Ok(None);
        }
        let widget = self.widget()?;
        Ok(widget.and_then(|widget| self.note_move((widget.x, widget.y))))
    }

    fn note_move(&mut self, position: Position) -> Option<Position> {
        if self.resting == Some(position) {
            return None;
        }
        self.resting = Some(position);
        Some(position)
    }

    /// Where the widget is, or None if it isn't showing.
    fn widget(&self) -> Result<Option<Rect>, Box<dyn Error>> {
        let attributes = self.conn.get_window_attributes(self.xid)?.reply()?;
        if attributes.map_state != MapState::VIEWABLE {
            return Ok(None);
        }
        let size = self.conn.get_geometry(self.xid)?.reply()?;
        let at = self
            .conn
            .translate_coordinates(self.xid, self.root, 0, 0)?
            .reply()?;
        Ok(Some(Rect {
            x: at.dst_x.into(),
            y: at.dst_y.into(),
            width: size.width.into(),
            height: size.height.into(),
        }))
    }

    fn read_monitors(&self) -> Result<Vec<Rect>, Box<dyn Error>> {
        let reply = self.conn.randr_get_monitors(self.root, true)?.reply()?;
        Ok(reply
            .monitors
            .iter()
            .map(|monitor| Rect {
                x: monitor.x.into(),
                y: monitor.y.into(),
                width: monitor.width.into(),
                height: monitor.height.into(),
            })
            .collect())
    }

    fn read_desktop_size(&self) -> Result<Vec<u32>, Box<dyn Error>> {
        let reply = self
            .conn
            .get_property(false, self.root, self.desktop_size_atom, AtomEnum::CARDINAL, 0, 2)?
            .reply()?;
        Ok(reply.value32().map(Iterator::collect).unwrap_or_default())
    }

    fn is_being_dragged(&self, widget: Rect) -> Result<bool, Box<dyn Error>> {
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        let (x, y) = (i32::from(pointer.root_x), i32::from(pointer.root_y));
        Ok(pointer.mask.contains(KeyButMask::BUTTON1)
            && (widget.x..widget.x + widget.width).contains(&x)
            && (widget.y..widget.y + widget.height).contains(&y))
    }

    fn move_to(&self, x: i32, y: i32) -> Result<(), Box<dyn Error>> {
        self.conn
            .configure_window(self.xid, &ConfigureWindowAux::new().x(x).y(y))?;
        self.conn.flush()?;
        Ok(())
    }
}

fn is_visible(widget: Rect, monitors: &[Rect]) -> bool {
    let overlap = |a: i32, a_size: i32, b: i32, b_size: i32| (a + a_size).min(b + b_size) - a.max(b);
    monitors.iter().any(|monitor| {
        overlap(widget.x, widget.width, monitor.x, monitor.width) >= MIN_VISIBLE
            && overlap(widget.y, widget.height, monitor.y, monitor.height) >= MIN_VISIBLE
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> Rect {
        Rect { x, y, width: 245, height: 130 }
    }

    #[test]
    fn only_positions_on_a_monitor_are_used() {
        let left = Rect { x: 0, y: 0, width: 1920, height: 1080 };
        let right = Rect { x: 1920, ..left };

        assert!(is_visible(at(0, 0), &[left]));
        assert!(is_visible(at(-100, 1000), &[left]), "partly off the edge");
        assert!(!is_visible(at(2500, 300), &[left]), "second monitor is gone");
        assert!(is_visible(at(2500, 300), &[left, right]));
        assert!(!is_visible(at(1910, 300), &[left]), "only a sliver shows");
        assert!(!is_visible(at(0, 0), &[]));
    }
}
