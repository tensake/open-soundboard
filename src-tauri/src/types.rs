//! Types used in the application.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;
use uuid::Uuid;

/// Representation of an audio app for forwarding.
#[derive(Serialize, Clone, Type)]
pub struct AudioApp {
    pub id: u32,
    pub name: String,
    /// Base64 encoded icon
    pub icon: Option<String>,
}

/// Kind of the [`Tab`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
#[serde(rename_all = "snake_case")]
pub enum TabKind {
    Directory,
    User,
    Favourite,
}

/// Represents a tab in the dashboard tab.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
pub struct Tab {
    pub id: String,
    pub kind: TabKind,
    pub name: String,
    pub path: Option<String>,
    pub sounds: Vec<String>,
}

/// Represents a sound file in a tab.
#[derive(Serialize, Deserialize, Debug, Clone, Type)]
pub struct SoundFile {
    pub path: String,
    #[specta(type = specta_typescript::Number)]
    pub size: u64,
    #[specta(type = specta_typescript::Number)]
    pub datetime: u64,
    #[specta(type = specta_typescript::Number)]
    pub duration: u64,
}

/// Hotkey kind
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Type)]
pub enum HotKeyKind {
    /// For playing a sound
    Sound,
    /// For controling playback and microphone (global only)
    Control,
}

/// Represents a hotkey entry.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Type)]
pub struct HotKeyEntry {
    pub id: Uuid,
    pub binding: String,
    pub kind: HotKeyKind,
    pub context: String,
}

/// Representation of the customisation for the sound, use path as key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Type)]
pub struct SoundConfig {
    /// Tags associated with the sound.
    pub tags: Vec<String>,
    /// List of tabs that the sound is pinned to.
    pub pins: Vec<String>,
}

/// Progress of a sound.
#[derive(Serialize, Type)]
pub struct Progress {
    #[specta(type = specta_typescript::Number)]
    pub current: f64,
    #[specta(type = specta_typescript::Number)]
    pub total: f64,
}

/// Kind of the [`Alert`].
#[derive(Serialize, Clone, Type, Debug, Deserialize)]
pub enum AlertKind {
    Error,
    #[allow(unused)]
    Warn,
}

/// Represents an alert to be displayed in the UI.
#[derive(Serialize, Clone, Type, Debug, Deserialize)]
pub struct Alert {
    pub kind: AlertKind,
    pub title: String,
    pub message: String,
}

/// Event emitted when an alert is displayed.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct AlertEvent(pub Alert);

/// Event emitted when an alert is dismissed.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct AlertDismissEvent(pub String);

/// Single item returned by probing a URL with yt-dlp.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UrlEntry {
    pub url: String,
    pub title: String,
    pub filename: String,
    #[specta(type = specta_typescript::Number)]
    pub duration: u64,
    pub ext: Option<String>,
    pub acodec: Option<String>,
    #[specta(type = specta_typescript::Number)]
    pub filesize: u64,
    pub will_convert: bool,
}

/// Result of probing a URL (single media item or playlist).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UrlProbeResult {
    pub is_playlist: bool,
    pub title: String,
    pub entries: Vec<UrlEntry>,
}

/// Item confirmed by the user for download.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct UrlDownloadItem {
    pub url: String,
    pub title: String,
    #[specta(type = Option<specta_typescript::Number>)]
    pub start_secs: Option<f64>,
    #[specta(type = Option<specta_typescript::Number>)]
    pub end_secs: Option<f64>,
}

/// Progress update emitted while downloading via yt-dlp.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct YtdlpProgress {
    pub url: String,
    pub current: u32,
    pub total: u32,
    pub title: String,
    pub percent: f32,
    pub status: String,
}

/// Event emitted during yt-dlp downloads.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct YtdlpProgressEvent(pub YtdlpProgress);
