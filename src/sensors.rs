use std::fs;
use std::path::Path;

/// Drivers that report the CPU's own temperature.
const CPU_CHIPS: &[&str] = &["coretemp", "k10temp", "k8temp", "zenpower", "cpu"];

pub struct Reading {
    pub celsius: f32,
    /// The sensor's name when it isn't a CPU sensor, or None for the CPU.
    pub other_sensor: Option<String>,
}

/// Returns the CPU temperature, or another sensor's if no CPU sensor is found.
pub fn read_temperature() -> Option<Reading> {
    read_from(
        Path::new("/sys/class/hwmon"),
        Path::new("/sys/class/thermal"),
    )
}

fn read_from(hwmon: &Path, thermal: &Path) -> Option<Reading> {
    let mut readings = read_hwmon(hwmon);
    readings.extend(read_thermal_zones(thermal));

    // The lowest rank is the best match. Sorting by name as well keeps the
    // choice the same on every refresh.
    readings.sort_by(|a, b| (a.rank, &a.name).cmp(&(b.rank, &b.name)));
    let best = readings.into_iter().next()?;

    Some(Reading {
        celsius: best.celsius,
        other_sensor: (best.rank == RANK_OTHER).then_some(best.sensor),
    })
}

const RANK_CPU_PACKAGE: u8 = 0;
const RANK_CPU: u8 = 1;
const RANK_OTHER: u8 = 2;

struct Candidate {
    rank: u8,
    name: String,
    sensor: String,
    celsius: f32,
}

fn read_hwmon(hwmon: &Path) -> Vec<Candidate> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(hwmon) else {
        return found;
    };

    for entry in entries.flatten() {
        let directory = entry.path();
        let chip = read_name(&directory.join("name"));

        let Ok(files) = fs::read_dir(&directory) else {
            continue;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if !name.starts_with("temp") || !name.ends_with("_input") {
                continue;
            }
            let Some(celsius) = read_number(&file.path()).map(|value| value / 1000.0) else {
                continue;
            };
            if !is_plausible(celsius) {
                continue;
            }

            let label = read_name(&directory.join(name.replace("_input", "_label")));
            let is_cpu_chip = CPU_CHIPS.iter().any(|cpu| chip.starts_with(cpu));

            let rank = if is_cpu_chip && ["package", "tctl", "tdie"].iter().any(|l| label.contains(l))
            {
                RANK_CPU_PACKAGE
            } else if is_cpu_chip || label.contains("cpu") {
                RANK_CPU
            } else {
                RANK_OTHER
            };

            found.push(Candidate {
                rank,
                name: format!("{chip} {name} {}", directory.display()),
                sensor: if chip.is_empty() {
                    "other sensor".to_string()
                } else {
                    chip.clone()
                },
                celsius,
            });
        }
    }

    found
}

fn read_thermal_zones(thermal: &Path) -> Vec<Candidate> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(thermal) else {
        return found;
    };

    for entry in entries.flatten() {
        let directory = entry.path();
        let Some(value) = read_number(&directory.join("temp")) else {
            continue;
        };
        let celsius = if value.abs() > 1000.0 {
            value / 1000.0
        } else {
            value
        };
        if !is_plausible(celsius) {
            continue;
        }

        let kind = read_name(&directory.join("type"));
        let rank = if kind.contains("cpu") || kind == "x86_pkg_temp" {
            RANK_CPU
        } else {
            RANK_OTHER
        };

        found.push(Candidate {
            rank,
            name: format!("{kind} {}", directory.display()),
            sensor: if kind.is_empty() {
                "other sensor".to_string()
            } else {
                kind
            },
            celsius,
        });
    }

    found
}

fn read_name(path: &Path) -> String {
    fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

fn read_number(path: &Path) -> Option<f32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn is_plausible(celsius: f32) -> bool {
    (-20.0..=150.0).contains(&celsius)
}
