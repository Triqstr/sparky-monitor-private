use std::fs;
use std::path::PathBuf;

use gtk4::gdk::RGBA;

use crate::placement::Position;
use crate::widget::rgba_to_hex;

#[derive(Clone, Debug)]
pub struct Settings {
    pub bg_color: String,
    pub fg_color: String,
    pub font_size: u32,
    pub help_font_size: u32,
    pub always_on_top: bool,
    /// Where the user last put the widget, or None if they never moved it.
    pub position: Option<Position>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bg_color: "#fafafa".to_string(),
            fg_color: "#2e3436".to_string(),
            font_size: 11,
            help_font_size: 11,
            always_on_top: false,
            position: None,
        }
    }
}

impl Settings {
    fn config_path() -> PathBuf {
        let base = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                PathBuf::from(xdg)
            } else {
                home_dir().join(".config")
            }
        } else {
            home_dir().join(".config")
        };
        base.join("sparky-monitor").join("settings.conf")
    }

    pub fn load() -> Self {
        let mut settings = Settings::default();
        if let Ok(contents) = fs::read_to_string(Self::config_path()) {
            for line in contents.lines() {
                let line = line.trim();
                if let Some(v) = line.strip_prefix("bg_color=") {
                    if let Some(color) = parse_color(v) {
                        settings.bg_color = color;
                    }
                } else if let Some(v) = line.strip_prefix("fg_color=") {
                    if let Some(color) = parse_color(v) {
                        settings.fg_color = color;
                    }
                } else if let Some(v) = line.strip_prefix("font_size=") {
                    if let Ok(n) = v.trim().parse::<u32>() {
                        settings.font_size = n.clamp(6, 36);
                    }
                } else if let Some(v) = line.strip_prefix("help_font_size=") {
                    if let Ok(n) = v.trim().parse::<u32>() {
                        settings.help_font_size = n.clamp(6, 36);
                    }
                } else if let Some(v) = line.strip_prefix("always_on_top=") {
                    settings.always_on_top = v.trim() == "true";
                } else if let Some(v) = line.strip_prefix("position=") {
                    settings.position = parse_position(v);
                }
            }
        }
        settings
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                eprintln!("Ward's System Monitor: failed to create config dir: {err}");
                return;
            }
        }
        let mut contents = format!(
            "bg_color={}\nfg_color={}\nfont_size={}\nhelp_font_size={}\nalways_on_top={}\n",
            self.bg_color,
            self.fg_color,
            self.font_size,
            self.help_font_size,
            self.always_on_top
        );
        if let Some((x, y)) = self.position {
            contents.push_str(&format!("position={x},{y}\n"));
        }
        if let Err(err) = fs::write(&path, contents) {
            eprintln!("Ward's System Monitor: failed to write settings: {err}");
        }
    }
}

/// Reads a position such as "1200,40".
fn parse_position(value: &str) -> Option<Position> {
    let (x, y) = value.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// Reads a color typed in the settings file. Returns None if it isn't a valid
/// color, so the default is kept.
fn parse_color(value: &str) -> Option<String> {
    let value = value.trim();
    RGBA::parse(value)
        .or_else(|_| RGBA::parse(format!("#{value}")))
        .ok()
        .map(|color| rgba_to_hex(&color))
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}
