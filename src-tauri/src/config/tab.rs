//! Configuration for tabs in the dashboard.

use crate::cache::CacheDb;
use crate::config;
use crate::types;
use mp3_duration;
use rayon::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

pub const ALLOWED_FILE_EXT: [&str; 9] = [
    "mp3", "m4a", "wav", "flac", "vorbis", "ogg", "isomp4", "aac", "pcm",
];

/// Returns `dest_dir/file_name`, appending ` (1)`, ` (2)`, ... before the extension if taken.
pub fn unique_dest_path(dest_dir: &Path, file_name: &std::ffi::OsStr) -> PathBuf {
    let mut dest = dest_dir.join(file_name);
    if !dest.exists() {
        return dest;
    }

    let path = Path::new(file_name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("sound");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut n = 1;
    while dest.exists() {
        let name = if ext.is_empty() {
            format!("{stem} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        dest = dest_dir.join(name);
        n += 1;
    }
    dest
}

/// Copy valid audio files into passed `dest_dir`.
pub fn copy_sounds_to_dir(dest_dir: &Path, paths: &[String]) -> Result<Vec<String>, String> {
    let dest = fs::canonicalize(dest_dir).map_err(|e| e.to_string())?;
    let mut added = Vec::new();

    for raw in paths {
        // Check if the file is allowed
        let src = PathBuf::from(raw);
        let is_allowed = src.is_file()
            && src
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| ALLOWED_FILE_EXT.contains(&e.to_lowercase().as_str()))
                .unwrap_or(false);
        if !is_allowed {
            continue;
        }

        // Skip already existing file in directory
        if let Ok(src_canon) = fs::canonicalize(&src)
            && src_canon.parent() == Some(dest.as_path())
        {
            continue;
        }

        // Prepare the file to be copied
        let Some(file_name) = src.file_name() else {
            continue;
        };
        let dest = unique_dest_path(dest_dir, file_name);

        // Copy the file and mark as added
        fs::copy(&src, &dest).map_err(|e| e.to_string())?;
        added.push(dest.to_string_lossy().into_owned());
    }

    Ok(added)
}

fn get_duration(cache: &CacheDb, path: &PathBuf) -> u64 {
    let hash = crate::cache::get_file_key(&path.to_string_lossy()).unwrap_or_default();

    // Check cache first
    if let Ok(Some(duration)) = cache.get_duration(&hash) {
        return duration;
    }

    let duration = mp3_duration::from_path(path)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let _ = cache.set_duration(&hash, duration);
    duration
}

fn get_sound_file(p: &PathBuf, cache: &CacheDb) -> types::SoundFile {
    let meta = p.metadata().ok();
    types::SoundFile {
        path: p.to_string_lossy().into_owned(),
        size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
        datetime: meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0),
        duration: get_duration(cache, p),
    }
}

impl config::Config {
    /// Lists all sounds in the tab by its ID.
    pub fn list_tab_sounds(&self, tab_id: &str, cache: &CacheDb) -> Vec<types::SoundFile> {
        let Some(tab) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return vec![];
        };

        match tab.kind {
            types::TabKind::Directory => {
                let Some(path) = &tab.path else {
                    return vec![];
                };
                let paths: Vec<PathBuf> = config::list_path(PathBuf::from(path))
                    .unwrap_or_default()
                    .par_iter()
                    .filter(|p| {
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| ALLOWED_FILE_EXT.contains(&e.to_lowercase().as_str()))
                            .unwrap_or(false)
                    })
                    .cloned()
                    .collect();
                paths.par_iter().map(|p| get_sound_file(p, cache)).collect()
            }
            types::TabKind::User => tab
                .sounds
                .par_iter()
                .map(|s| get_sound_file(&PathBuf::from(s), cache))
                .collect(),
            types::TabKind::Favourite => self
                .sounds
                .iter()
                .filter(|(_, v)| v.tags.contains(&"favourite".to_string()))
                .map(|(path, _)| get_sound_file(&PathBuf::from(path), cache))
                .collect(),
        }
    }

    pub fn add_tab(&mut self, name: String, kind: types::TabKind, path: Option<String>) {
        let tab = types::Tab {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            kind,
            path,
            sounds: Vec::new(),
        };
        self.tabs.push(tab);
    }

    pub fn remove_tab(&mut self, id: String) {
        self.tabs.retain(|t| t.id != id);
    }

    pub fn get_tabs(&self) -> Vec<types::Tab> {
        self.tabs.clone()
    }

    pub fn get_tab(&self, id: String) -> Option<types::Tab> {
        self.tabs.iter().find(|t| t.id == id).cloned()
    }

    pub fn edit_tab(&mut self, tab: types::Tab) {
        if let Some(index) = self.tabs.iter().position(|t| t.id == tab.id) {
            self.tabs[index] = tab;
        }
    }

    pub fn move_tab(&mut self, id: String, idx: usize) {
        if let Some(index) = self.tabs.iter().position(|t| t.id == id) {
            let tab = self.tabs.remove(index);
            self.tabs.insert(idx, tab);
        }
    }
}
