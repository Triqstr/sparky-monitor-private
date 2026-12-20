use std::fs;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Settings {
    pub bg_color: String,
    pub fg_color: String,
    pub font_size: u32,
    pub help_font_size: u32,
    pub always_on_top: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bg_color: "#fafafa".to_string(),
            fg_color: "#2e3436".to_string(),
            font_size: 11,
            help_font_size: 11,
            always_on_top: false,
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
                    settings.bg_color = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("fg_color=") {
                    settings.fg_color = v.trim().to_string();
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
                }
            }
        }
        settings
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                eprintln!("Sparky Monitor: failed to create config dir: {err}");
                return;
            }
        }
        let contents = format!(
            "bg_color={}\nfg_color={}\nfont_size={}\nhelp_font_size={}\nalways_on_top={}\n",
            self.bg_color,
            self.fg_color,
            self.font_size,
            self.help_font_size,
            self.always_on_top
        );
        if let Err(err) = fs::write(&path, contents) {
            eprintln!("Sparky Monitor: failed to write settings: {err}");
        }
    }
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}