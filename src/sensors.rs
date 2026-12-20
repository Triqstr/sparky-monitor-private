use std::fs;
use std::path::Path;

pub fn cpu_temperature() -> Option<f32> {
    let hwmon = Path::new("/sys/class/hwmon");

    if let Ok(entries) = fs::read_dir(hwmon) {
        let mut fallback = None;

        for entry in entries.flatten() {
            let directory = entry.path();

            let chip_name = fs::read_to_string(directory.join("name"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();

            if let Ok(files) = fs::read_dir(&directory) {
                for file in files.flatten() {
                    let name = file.file_name().to_string_lossy().into_owned();

                    if !name.starts_with("temp") || !name.ends_with("_input") {
                        continue;
                    }

                    let Ok(raw) = fs::read_to_string(file.path()) else {
                        continue;
                    };

                    let Ok(value) = raw.trim().parse::<f32>() else {
                        continue;
                    };

                    let temperature = value / 1000.0;

                    if !(-20.0..=150.0).contains(&temperature) {
                        continue;
                    }

                    let label_path = file.path().with_file_name(
                        name.replace("_input", "_label"),
                    );

                    let label = fs::read_to_string(label_path)
                        .unwrap_or_default()
                        .to_lowercase();

                    let description = format!("{chip_name} {label}");

                    if ["cpu", "package", "tctl", "core"]
                        .iter()
                        .any(|keyword| description.contains(keyword))
                    {
                        return Some(temperature);
                    }

                    fallback.get_or_insert(temperature);
                }
            }
        }

        if fallback.is_some() {
            return fallback;
        }
    }

    read_thermal_zone()
}

fn read_thermal_zone() -> Option<f32> {
    let zones = Path::new("/sys/class/thermal");

    for entry in fs::read_dir(zones).ok()?.flatten() {
        let path = entry.path().join("temp");

        let Ok(raw) = fs::read_to_string(path) else {
            continue;
        };

        let Ok(value) = raw.trim().parse::<f32>() else {
            continue;
        };

        let temperature = if value.abs() > 1000.0 {
            value / 1000.0
        } else {
            value
        };

        if (-20.0..=150.0).contains(&temperature) {
            return Some(temperature);
        }
    }

    None
}