//! Finds the browser that a process belongs to, and opens that browser's own
//! task manager. Only the browser knows which tab belongs to which process.

use std::fs;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

type Failure = Box<dyn std::error::Error + Send + Sync>;

const FIREFOX_FAMILY: &[&str] = &["firefox", "librewolf", "waterfox"];
const CHROME_FAMILY: &[&str] = &[
    "chrome", "chromium", "brave", "msedge", "microsoft-edge", "vivaldi", "opera",
];

const ESCAPE: u32 = 0xff1b;
const F6: u32 = 0xffc3;
const LEFT_SHIFT: u32 = 0xffe1;
const LEFT_CTRL: u32 = 0xffe3;
const LETTER_L: u32 = 0x6c;
const LETTER_T: u32 = 0x74;
const TIME_TO_COME_FORWARD: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Firefox,
    Chrome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Browser {
    pub family: Family,
    /// The browser's main process, which owns its windows.
    pub main_pid: u32,
}

/// The browser that this process is part of, or None if it isn't part of one.
pub fn browser_of(pid: u32) -> Option<Browser> {
    let mut current = pid;
    for _ in 0..16 {
        let args = read_args(current)?;
        if !is_helper(&args) {
            let family = family_of(args.first()?)?;
            return Some(Browser { family, main_pid: current });
        }
        // Helpers are started by the browser, or by another of its helpers.
        current = crate::widget::read_ppid(current)?;
    }
    None
}

pub fn read_args(pid: u32) -> Option<Vec<String>> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let text = String::from_utf8_lossy(&raw);
    Some(split_args(&text))
}

/// Chrome's helpers separate their arguments with spaces instead of zeros.
fn split_args(cmdline: &str) -> Vec<String> {
    cmdline
        .split(['\0', ' '])
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_helper(args: &[String]) -> bool {
    args.iter()
        .any(|a| a.starts_with("--type=") || a == "-contentproc")
}

fn family_of(program: &str) -> Option<Family> {
    let name = program.rsplit('/').next()?.to_lowercase();
    // "firefox-esr" and "vivaldi-bin" count, but "chromedriver" doesn't.
    let is_one_of = |names: &[&str]| {
        names.iter().any(|n| {
            name.strip_prefix(n)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
    };
    if is_one_of(FIREFOX_FAMILY) {
        Some(Family::Firefox)
    } else if is_one_of(CHROME_FAMILY) {
        Some(Family::Chrome)
    } else {
        None
    }
}

/// Brings the browser to the front and presses Shift+Esc in it, which opens
/// its task manager. Can take up to five seconds, so don't call it from the
/// thread that draws the windows.
pub fn open_task_manager(browser: Browser) -> Result<(), Failure> {
    let (conn, screen_num) = x11rb::connect(None)
        .map_err(|_| "this only works on X11")?;
    let root = conn.setup().roots[screen_num].root;

    let window = find_window(&conn, root, browser.main_pid)?
        .ok_or("the browser has no open window")?;
    let active = atom(&conn, b"_NET_ACTIVE_WINDOW")?;
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ClientMessageEvent::new(32, window, active, [2, 0, 0, 0, 0]),
    )?;
    conn.flush()?;

    // Keys go to whichever window is in front, so never press any until it is
    // the browser.
    let started = Instant::now();
    while !(numbers(&conn, root, active)?.first() == Some(&window)
        && has_keyboard(&conn, window)?)
    {
        if started.elapsed() > TIME_TO_COME_FORWARD {
            return Err("the browser didn't come to the front".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    // A web page sees keys before the browser does, and some pages keep Esc
    // for themselves. So move the keyboard out of the page first.
    match browser.family {
        Family::Chrome => press(&conn, &[LEFT_CTRL, LETTER_L])?, // The address bar.
        Family::Firefox => {
            // Its address bar keeps Esc too, but an empty tab doesn't. The
            // list then opens in that tab.
            press(&conn, &[LEFT_CTRL, LETTER_T])?;
            std::thread::sleep(Duration::from_millis(400));
            press(&conn, &[F6])?;
        }
    }
    std::thread::sleep(Duration::from_millis(200));
    press(&conn, &[LEFT_SHIFT, ESCAPE])?;

    if browser.family == Family::Firefox {
        return Ok(());
    }
    // Chrome's list is a window of its own, so we can see whether it opened.
    let window_pid = atom(&conn, b"_NET_WM_PID")?;
    let started = Instant::now();
    while started.elapsed() < TIME_TO_COME_FORWARD {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(&front) = numbers(&conn, root, active)?.first()
            && front != window
            && numbers(&conn, front, window_pid).is_ok_and(|p| p.contains(&browser.main_pid))
        {
            return Ok(());
        }
    }
    Err("the browser didn't react to Shift+Esc".into())
}

/// Presses the keys in order, then lets go of them in reverse.
fn press(conn: &RustConnection, keys: &[u32]) -> Result<(), Failure> {
    let mut codes = Vec::new();
    for &key in keys {
        codes.push(find_key(conn, key)?.ok_or("a key it needs isn't on this keyboard")?);
    }
    for &code in &codes {
        conn.xtest_fake_input(KEY_PRESS_EVENT, code, 0, x11rb::NONE, 0, 0, 0)?;
    }
    for &code in codes.iter().rev() {
        conn.xtest_fake_input(KEY_RELEASE_EVENT, code, 0, x11rb::NONE, 0, 0, 0)?;
    }
    conn.get_input_focus()?.reply()?;
    Ok(())
}

fn atom(conn: &RustConnection, name: &[u8]) -> Result<u32, Failure> {
    Ok(conn.intern_atom(false, name)?.reply()?.atom)
}

fn numbers(conn: &RustConnection, window: u32, property: u32) -> Result<Vec<u32>, Failure> {
    let reply = conn
        .get_property(false, window, property, AtomEnum::ANY, 0, 4096)?
        .reply()?;
    Ok(reply.value32().map(|v| v.collect()).unwrap_or_default())
}

/// The browser window that was used last. Skips dialogs and pop-ups.
fn find_window(conn: &RustConnection, root: u32, pid: u32) -> Result<Option<u32>, Failure> {
    let stacking = atom(conn, b"_NET_CLIENT_LIST_STACKING")?;
    let window_pid = atom(conn, b"_NET_WM_PID")?;
    let window_type = atom(conn, b"_NET_WM_WINDOW_TYPE")?;
    let normal = atom(conn, b"_NET_WM_WINDOW_TYPE_NORMAL")?;
    let role = atom(conn, b"WM_WINDOW_ROLE")?;

    let mut other = None;
    for &window in numbers(conn, root, stacking)?.iter().rev() {
        // A window can close while we look, so skip any that can't be read.
        let belongs = || -> Result<bool, Failure> {
            let types = numbers(conn, window, window_type)?;
            Ok(numbers(conn, window, window_pid)?.contains(&pid)
                && (types.is_empty() || types.contains(&normal)))
        };
        if !belongs().unwrap_or(false) {
            continue;
        }
        // Chrome's task manager is a window too, but only a browser window
        // has the role "browser" and knows the Shift+Esc shortcut.
        let is_browser = conn
            .get_property(false, window, role, AtomEnum::ANY, 0, 64)?
            .reply()
            .is_ok_and(|r| r.value.starts_with(b"browser"));
        if is_browser {
            return Ok(Some(window));
        }
        other.get_or_insert(window);
    }
    Ok(other)
}

/// Whether typing goes to this window or to something inside it.
fn has_keyboard(conn: &RustConnection, window: u32) -> Result<bool, Failure> {
    let mut current = conn.get_input_focus()?.reply()?.focus;
    for _ in 0..16 {
        if current == window {
            return Ok(true);
        }
        if current <= 1 {
            return Ok(false);
        }
        let Ok(tree) = conn.query_tree(current)?.reply() else {
            return Ok(false);
        };
        current = tree.parent;
    }
    Ok(false)
}

/// Where a key is on this keyboard. The numbers depend on the layout.
fn find_key(conn: &RustConnection, wanted: u32) -> Result<Option<u8>, Failure> {
    let first = conn.setup().min_keycode;
    let count = conn.setup().max_keycode - first + 1;
    let map = conn.get_keyboard_mapping(first, count)?.reply()?;
    let per_key = usize::from(map.keysyms_per_keycode).max(1);
    Ok(map
        .keysyms
        .chunks(per_key)
        .position(|symbols| symbols.contains(&wanted))
        .map(|i| first + i as u8))
}

#[cfg(test)]
mod tests {
    use super::{family_of, is_helper, split_args, Family};

    #[test]
    fn browsers_are_recognized() {
        for (program, family) in [
            ("/usr/lib/firefox/firefox", Family::Firefox),
            ("/usr/lib/firefox-esr/firefox-esr", Family::Firefox),
            ("/opt/google/chrome/chrome", Family::Chrome),
            ("/usr/lib/chromium/chromium", Family::Chrome),
            ("/opt/brave.com/brave/brave", Family::Chrome),
            ("/opt/microsoft/msedge/msedge", Family::Chrome),
            ("/opt/vivaldi/vivaldi-bin", Family::Chrome),
        ] {
            assert_eq!(family_of(program), Some(family), "{program}");
        }
    }

    #[test]
    fn other_programs_are_not_browsers() {
        for program in ["/usr/share/code/code", "chromedriver", "bash", "operator"] {
            assert_eq!(family_of(program), None, "{program}");
        }
    }

    #[test]
    fn helpers_are_told_from_the_main_process() {
        assert!(is_helper(&split_args("/opt/google/chrome/chrome --type=renderer --lang=en")));
        assert!(is_helper(&split_args("/usr/lib/firefox/firefox\0-contentproc\0-childID\0")));
        assert!(!is_helper(&split_args("/usr/lib/firefox/firefox\0https://example.com\0")));
    }
}
