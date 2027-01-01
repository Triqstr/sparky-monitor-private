//! Checks GitHub for a newer release and installs its .deb.
//!
//! Nothing here runs until the user picks "Check for Updates". Everything in
//! this file can take a while, so call it away from the window's own thread.

use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk4::glib;
use serde_json::Value;

pub const RELEASES_URL: &str = "https://github.com/Triqstr/sparky-monitor/releases";
const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Triqstr/sparky-monitor/releases/latest";
const DOWNLOAD_PREFIX: &str = "https://github.com/Triqstr/sparky-monitor/releases/download/";

/// Where the .deb installs the app.
const INSTALLED_APP: &str = "/usr/bin/sparky-monitor";

static RESTART: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// Reads "0.2.1" or "v0.2.1". Anything else is refused.
    fn parse(text: &str) -> Option<Self> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let mut parts = text.split('.').map(|part| part.parse().ok());
        let version = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: Version,
    url: String,
    sha256: String,
}

/// Returns the newest release if it is newer than this app, or None if this
/// app is up to date. The error is a message to show the user.
pub fn check() -> Result<Option<Update>, String> {
    let output = run_curl(&[
        "--max-time",
        "30",
        "--write-out",
        "\n%{http_code}",
        LATEST_RELEASE_API,
    ])?;
    let text = String::from_utf8_lossy(&output);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));

    match status.trim() {
        "200" => newer_release(body, env!("CARGO_PKG_VERSION"), std::env::consts::ARCH),
        "404" => Err(
            "No public release was found on GitHub. The project may be private right now."
                .to_string(),
        ),
        "403" | "429" => {
            Err("GitHub is limiting requests right now. Please try again in an hour.".to_string())
        }
        other => Err(format!(
            "GitHub gave an unexpected answer (code {other}). Please try again later."
        )),
    }
}

fn newer_release(json: &str, current: &str, arch: &str) -> Result<Option<Update>, String> {
    let unreadable = || "The answer from GitHub could not be read.".to_string();

    let release: Value = serde_json::from_str(json).map_err(|_| unreadable())?;
    let version = release["tag_name"]
        .as_str()
        .and_then(Version::parse)
        .ok_or_else(unreadable)?;
    let current = Version::parse(current).ok_or_else(unreadable)?;
    if version <= current {
        return Ok(None);
    }

    let deb_arch = match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    let suffix = format!("_{deb_arch}.deb");
    let asset = release["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|asset| {
            asset["name"]
                .as_str()
                .is_some_and(|name| name.ends_with(&suffix))
        })
        .ok_or_else(|| {
            format!(
                "Version {version} is out, but it has no download for this computer yet. \
                 If it was just released, try again in a few minutes."
            )
        })?;

    let url = asset["browser_download_url"]
        .as_str()
        .filter(|url| url.starts_with(DOWNLOAD_PREFIX))
        .ok_or_else(unreadable)?;
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .ok_or_else(unreadable)?;

    Ok(Some(Update {
        version,
        url: url.to_string(),
        sha256: sha256.to_lowercase(),
    }))
}

/// Downloads the update and checks that it arrived complete and unchanged.
pub fn download(update: &Update) -> Result<PathBuf, String> {
    let folder = glib::user_cache_dir().join("sparky-monitor");
    fs::create_dir_all(&folder)
        .map_err(|err| format!("Could not create {}: {err}", folder.display()))?;
    let path = folder.join("update.deb");

    run_curl(&[
        "--fail",
        "--max-time",
        "600",
        "--output",
        &path.to_string_lossy(),
        &update.url,
    ])?;

    let bytes = fs::read(&path).map_err(|err| format!("Could not read the download: {err}"))?;
    if sha256(&bytes).as_deref() != Some(update.sha256.as_str()) {
        let _ = fs::remove_file(&path);
        return Err(
            "The download doesn't match the file on GitHub, so it was not installed. \
             Please try again."
                .to_string(),
        );
    }
    Ok(path)
}

/// Installs the downloaded .deb. The system asks for the user's password.
pub fn install(deb: &Path) -> Result<(), String> {
    let result = Command::new("pkexec")
        .args([
            "/usr/bin/apt-get",
            "install",
            "--yes",
            "--no-remove",
            "--option",
            "DPkg::Lock::Timeout=60",
        ])
        .arg(deb)
        .output();

    let by_hand = format!(
        "To install it yourself, paste this into a terminal:\nsudo apt install {}",
        glib::shell_quote(deb).to_string_lossy()
    );
    match result {
        Ok(output) if output.status.success() => {
            let _ = fs::remove_file(deb);
            Ok(())
        }
        // pkexec's own code for a password window that was closed.
        Ok(output) if output.status.code() == Some(126) => {
            Err("The update was cancelled. Nothing was changed.".to_string())
        }
        Ok(output) if output.status.code() == Some(127) => Err(format!(
            "The system did not give permission to install the update.\n{by_hand}"
        )),
        Ok(output) => {
            let details = String::from_utf8_lossy(&output.stderr);
            let reason = details
                .lines()
                .rev()
                .find(|line| line.starts_with("E:"))
                .unwrap_or("The installer reported a problem.");
            Err(format!("The update was not installed.\n{reason}\n{by_hand}"))
        }
        Err(_) => Err(format!("The password window could not be opened.\n{by_hand}")),
    }
}

/// Asks for a restart once the app has finished closing.
pub fn request_restart() {
    RESTART.store(true, Ordering::Relaxed);
}

/// Starts the newly installed app in place of this one, if a restart was
/// requested.
pub fn restart_if_requested() {
    if RESTART.load(Ordering::Relaxed) {
        // This only returns if the new app could not be started.
        let err = Command::new(INSTALLED_APP).exec();
        eprintln!("Ward's System Monitor: could not restart: {err}");
    }
}

fn run_curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = Command::new("curl")
        .args([
            "--silent",
            "--location",
            "--proto",
            "=https",
            "--connect-timeout",
            "15",
            "--user-agent",
            "sparky-monitor",
        ])
        .args(args)
        .output()
        .map_err(|err| match err.kind() {
            io::ErrorKind::NotFound => "Updating needs the program \"curl\". To install it, paste \
                 this into a terminal:\nsudo apt install curl"
                .to_string(),
            _ => format!("Could not run curl: {err}"),
        })?;

    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(match output.status.code() {
        Some(5..=7) => {
            "Could not reach GitHub. Check your internet connection and try again.".to_string()
        }
        Some(28) => "GitHub took too long to answer. Please try again later.".to_string(),
        Some(code) => format!("The download failed (curl error {code}). Please try again later."),
        None => "The download was interrupted. Please try again.".to_string(),
    })
}

fn sha256(bytes: &[u8]) -> Option<String> {
    let mut checksum = glib::Checksum::new(glib::ChecksumType::Sha256)?;
    checksum.update(bytes);
    checksum.string().map(|text| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, file: &str, url_start: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"name":"{file}",
                "browser_download_url":"{url_start}{tag}/{file}","digest":"sha256:AB12"}}]}}"#
        )
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(Version::parse("v0.10.0") > Version::parse("0.9.9"));
        assert_eq!(Version::parse("v0.2.1"), Version::parse("0.2.1"));
        for bad in ["", "v1", "1.2", "1.2.3.4", "1.2.3-beta"] {
            assert_eq!(Version::parse(bad), None, "{bad} should be refused");
        }
    }

    #[test]
    fn only_a_newer_release_is_offered() {
        let json = release("v0.3.0", "sparky-monitor_0.3.0-1_amd64.deb", DOWNLOAD_PREFIX);
        let update = newer_release(&json, "0.2.1", "x86_64").unwrap().unwrap();
        assert_eq!(update.version, Version(0, 3, 0));
        assert_eq!(update.sha256, "ab12");
        assert_eq!(newer_release(&json, "0.3.0", "x86_64"), Ok(None));
        assert_eq!(newer_release(&json, "0.4.0", "x86_64"), Ok(None));
    }

    #[test]
    fn unsuitable_downloads_are_refused() {
        let json = release("v0.3.0", "sparky-monitor_0.3.0-1_amd64.deb", DOWNLOAD_PREFIX);
        assert!(newer_release(&json, "0.2.1", "aarch64").is_err());
        let json = release("v0.3.0", "sparky_amd64.deb", "https://example.com/");
        assert!(newer_release(&json, "0.2.1", "x86_64").is_err());
        assert!(newer_release("not json", "0.2.1", "x86_64").is_err());
    }

    #[test]
    fn checksum_matches_a_known_value() {
        assert_eq!(
            sha256(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
