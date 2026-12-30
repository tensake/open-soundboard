//! Configuration for the application.

use crate::types;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

pub mod customcss;
pub mod hotkey;
pub mod sound;
pub mod tab;

const DATA_FILE: &str = "data.json";
const CSS_FILE: &str = "style.css";

/// Represents the application configuration.
///
/// The config is taken from a JSON file and is saved on changes.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Config {
    tabs: Vec<types::Tab>,
    hotkeys: HashMap<Uuid, types::HotKeyEntry>,
    sounds: HashMap<String, types::SoundConfig>,

    pub onboarded: bool,
    pub normalize: bool,
    pub volume: f32,
    pub mic_volume: f32,
    #[serde(default)]
    pub mic_denoise: bool,

    #[serde(skip)]
    path: PathBuf,
}

impl Config {
    pub fn new(path: PathBuf) -> Config {
        Self::load(path)
    }

    fn load(path: PathBuf) -> Config {
        // Ensure directory exists
        fs::create_dir_all(&path).expect("Failed to create config directory");

        // Read config file
        let file = path.join(DATA_FILE);
        if let Ok(s) = fs::read_to_string(&file)
            && let Ok(mut cfg) = serde_json::from_str::<Config>(&s)
        {
            cfg.path = path;
            return cfg;
        }

        Config {
            tabs: Vec::new(),
            hotkeys: HashMap::new(),
            sounds: HashMap::new(),
            onboarded: false,
            normalize: false,
            volume: 1.0,
            mic_volume: 1.0,
            mic_denoise: false,
            path,
        }
    }

    pub fn save(&self) {
        // Ensure directory exists
        fs::create_dir_all(&self.path).expect("Failed to create config directory");

        // Write config
        let contents = serde_json::to_string_pretty(self).expect("Failed to serialize config");
        fs::write(self.path.join(DATA_FILE), contents).expect("Failed to write config file");
    }
}

fn list_path(path: PathBuf) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut files = Vec::new();
    for entry in fs::read_dir(&path)?.flatten() {
        files.push(entry.path());
    }
    Ok(files)
}
