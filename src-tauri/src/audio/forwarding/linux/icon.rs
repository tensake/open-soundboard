//! Resolve Linux application icons from XDG icon themes and desktop entries.

use base64::Engine;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const ICON_SIZES: &[&str] = &["scalable", "128x128", "64x64", "48x48", "256x256"];

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Get XDG and Flatpak data directories
pub fn xdg_data_dirs() -> Vec<PathBuf> {
    let home = env_path("HOME");
    let mut dirs = Vec::new();
    let mut push = |dir: PathBuf| {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };

    if let Some(dir) =
        env_path("XDG_DATA_HOME").or_else(|| home.as_ref().map(|h| h.join(".local/share")))
    {
        push(dir);
    }
    if let Some(ref home) = home {
        push(home.join(".local/share/flatpak/exports/share"));
    }

    match env::var("XDG_DATA_DIRS") {
        Ok(val) if !val.trim().is_empty() => {
            for entry in val.split(':').filter(|s| !s.is_empty()) {
                push(PathBuf::from(entry));
            }
        }
        _ => {
            push(PathBuf::from("/usr/local/share"));
            push(PathBuf::from("/usr/share"));
        }
    }
    push(PathBuf::from("/var/lib/flatpak/exports/share"));
    dirs
}

/// Returns icon themes to search, preferring the configured GTK3 theme.
pub fn icon_themes() -> Vec<String> {
    let mut themes = Vec::new();
    let config =
        env_path("XDG_CONFIG_HOME").or_else(|| env_path("HOME").map(|h| h.join(".config")));

    if let Some(config) = config
        && let Ok(ini) = fs::read_to_string(config.join("gtk-3.0/settings.ini"))
        && let Some(theme) = ini
            .lines()
            .find_map(|line| line.trim().strip_prefix("gtk-icon-theme-name="))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        themes.push(theme.to_string());
    }

    for fallback in ["breeze", "Adwaita", "hicolor"] {
        if !themes.iter().any(|t| t == fallback) {
            themes.push(fallback.to_string());
        }
    }
    themes
}

/// Finds an icon for `pid` and returns it as a base64 data URL
pub fn get_icon(
    pid: u32,
    hints: &[String],
    data_dirs: &[PathBuf],
    themes: &[String],
) -> Option<String> {
    let mut candidates: Vec<&str> = Vec::with_capacity(hints.len() + 1);
    for hint in hints {
        if !candidates.contains(&hint.as_str()) {
            candidates.push(hint.as_str());
        }
    }

    // Also try the running executable name from /proc
    let exe_name = fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    if let Some(ref name) = exe_name
        && !candidates.contains(&name.as_str())
    {
        candidates.push(name.as_str());
    }

    for name in &candidates {
        if let Some(url) = load_icon(name, data_dirs, themes) {
            return Some(url);
        }
    }

    let icon = find_desktop_icon(&candidates, data_dirs)?;
    load_icon(&icon, data_dirs, themes)
}

fn load_icon(name: &str, data_dirs: &[PathBuf], themes: &[String]) -> Option<String> {
    let raw = Path::new(name);
    let path = if raw.is_absolute() {
        (raw.is_file() && icon_mime(raw).is_some()).then(|| raw.to_path_buf())?
    } else {
        find_themed_icon(name, data_dirs, themes).or_else(|| {
            let lower = name.to_ascii_lowercase();
            (lower != name).then(|| find_themed_icon(&lower, data_dirs, themes))?
        })?
    };

    let mime = icon_mime(&path)?;
    let bytes = fs::read(&path).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{mime};base64,{b64}"))
}

fn icon_mime(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "svg" => Some("image/svg+xml"),
        _ => None,
    }
}

fn find_themed_icon(name: &str, data_dirs: &[PathBuf], themes: &[String]) -> Option<PathBuf> {
    let has_ext = icon_mime(Path::new(name)).is_some();
    let check_file = |dir: &Path| -> Option<PathBuf> {
        if has_ext {
            let path = dir.join(name);
            return path.is_file().then_some(path);
        }
        for ext in ["svg", "png"] {
            let path = dir.join(format!("{name}.{ext}"));
            if path.is_file() {
                return Some(path);
            }
        }
        None
    };

    for theme in themes {
        for size in ICON_SIZES {
            let short = size.split_once('x').map(|(w, _)| w);
            for dir in data_dirs {
                let theme_dir = dir.join("icons").join(theme);
                let size_dir = theme_dir.join(size);
                if let Some(found) = check_file(&size_dir.join("apps")) {
                    return Some(found);
                }
                // Breeze uses `apps/<size>/` instead of `<size>x<size>/apps/`
                if let Some(w) = short
                    && let Some(found) = check_file(&theme_dir.join("apps").join(w))
                {
                    return Some(found);
                }
                if let Some(found) = check_file(&size_dir) {
                    return Some(found);
                }
            }
        }
    }

    // Fallback to unthemed pixmaps
    data_dirs
        .iter()
        .find_map(|dir| check_file(&dir.join("pixmaps")))
}

fn find_desktop_icon(candidates: &[&str], data_dirs: &[PathBuf]) -> Option<String> {
    let matches_any = |value: &str| {
        candidates
            .iter()
            .any(|candidate| value.eq_ignore_ascii_case(candidate))
    };

    for dir in data_dirs {
        let Ok(entries) = fs::read_dir(dir.join("applications")) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };

            let mut icon = None;
            let mut matched = path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(matches_any);

            for line in text
                .lines()
                .map(str::trim)
                .skip_while(|l| *l != "[Desktop Entry]")
                .skip(1)
                .take_while(|l| !l.starts_with('['))
            {
                let Some((k, v)) = line.split_once('=') else {
                    continue;
                };
                let v = v.trim();
                match k.trim() {
                    "Icon" if !v.is_empty() => icon = Some(v.to_string()),
                    "Exec" if !matched => {
                        let bin = v
                            .split_whitespace()
                            .next()
                            .and_then(|t| Path::new(t).file_name())
                            .and_then(|n| n.to_str());
                        matched = bin.is_some_and(matches_any);
                    }
                    "StartupWMClass" | "Name" if !matched => {
                        matched = matches_any(v);
                    }
                    _ => {}
                }
            }

            if matched && icon.is_some() {
                return icon;
            }
        }
    }
    None
}
