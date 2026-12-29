//! Commands for interacting with the Tauri application for frontend.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use tauri::{Manager, State};
use tauri_plugin_autostart::ManagerExt;
use uuid::Uuid;

use crate::AppState;
use crate::audio;
use crate::config;
use crate::types;

#[tauri::command]
#[specta::specta]
pub fn play_sound(
    path: String,
    volume: Option<f32>,
    speed: Option<f32>,
    state: State<AppState>,
    app_handle: tauri::AppHandle,
) -> Result<u32, String> {
    let cable_device = state
        .cable_device
        .lock()
        .as_ref()
        .ok_or("No cable device found")?
        .clone();
    let output_device = state
        .output_device
        .lock()
        .as_ref()
        .ok_or("No output device found")?
        .clone();
    let normalize = state.cfg.lock().normalize;
    let file_key = crate::cache::get_file_key(&path).ok();
    log::info!("Playing sound {path} and using key {file_key:?}");

    // Try to get normalization gain from cache
    let cached_gain: Option<f32> = file_key
        .as_deref()
        .and_then(|key| state.cache.get_normalization(key).ok().flatten());
    let initial_gain = if normalize {
        cached_gain.unwrap_or(1.0)
    } else {
        1.0
    };
    let normalization_gain: Arc<AtomicU32> = Arc::new(AtomicU32::new(initial_gain.to_bits()));

    let handle = audio::play_sound(
        &path,
        cable_device,
        output_device,
        volume.unwrap_or(1.0),
        speed.unwrap_or(1.0),
        normalize,
        normalization_gain.clone(),
    )
    .map_err(|e| e.to_string())?;

    let id = state.next_id.fetch_add(1, Ordering::Relaxed);
    state.playing_sounds.lock().insert(id, handle);

    // Record the sound in history
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let _ = state.cache.record_sound(timestamp, &path);

    // Spawn a thread to calculate normalization gain if needed
    if normalize && cached_gain.is_none() {
        std::thread::spawn(move || {
            let state = app_handle.state::<AppState>();
            let file_key = match crate::cache::get_file_key(&path) {
                Ok(k) => k,
                Err(e) => {
                    log::error!("Failed to get file key for {path}: {e}");
                    return;
                }
            };
            match audio::normalize::calculate_gain(&path) {
                Ok(gain) => {
                    log::debug!("Calculated normalization gain for {path}: {gain}");
                    normalization_gain.store(gain.to_bits(), Ordering::Relaxed);
                    if let Err(e) = state.cache.set_normalization(&file_key, gain) {
                        log::error!("Failed to save normalization cache: {e}");
                    }
                }
                Err(e) => log::error!("Normalization gain calculation failed: {e}"),
            }
        });
    }

    Ok(id)
}

#[tauri::command]
#[specta::specta]
pub fn pause_sound(id: u32, state: State<AppState>) {
    if let Some(h) = state.playing_sounds.lock().get(&id) {
        h.pause();
    }
}

#[tauri::command]
#[specta::specta]
pub fn resume_sound(id: u32, state: State<AppState>) {
    if let Some(h) = state.playing_sounds.lock().get(&id) {
        h.resume();
    }
}

#[tauri::command]
#[specta::specta]
pub fn stop_sound(id: u32, state: State<AppState>) {
    if let Some(h) = state.playing_sounds.lock().get(&id) {
        h.stop();
    }
}

#[tauri::command]
#[specta::specta]
pub fn seek_sound(id: u32, secs: f32, state: State<AppState>) {
    if let Some(h) = state.playing_sounds.lock().get(&id) {
        h.seek(secs);
    }
}

#[tauri::command]
#[specta::specta]
pub fn set_general_volume(volume: f32, state: State<AppState>) {
    let clamped = volume.clamp(0.0, 1.0);
    for h in state.playing_sounds.lock().values() {
        h.set_volume(clamped);
    }
    state.cfg.lock().volume = clamped;
}

#[tauri::command]
#[specta::specta]
pub fn set_volume(id: u32, volume: f32, state: State<AppState>) {
    if let Some(h) = state.playing_sounds.lock().get(&id) {
        h.set_volume(volume);
    }
}

#[tauri::command]
#[specta::specta]
pub fn set_playback_speed(id: u32, speed: f32, state: State<AppState>) {
    if let Some(h) = state.playing_sounds.lock().get(&id) {
        h.set_speed(speed);
    }
}

#[tauri::command]
#[specta::specta]
pub fn stop_all_sounds(state: State<AppState>) {
    for (_, h) in state.playing_sounds.lock().drain() {
        h.stop();
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_progress(id: u32, state: tauri::State<AppState>) -> Option<types::Progress> {
    let sounds = state.playing_sounds.lock();
    let h = sounds.get(&id)?;
    Some(types::Progress {
        current: h.progress_secs(),
        total: h.total_secs(),
    })
}

#[tauri::command]
#[specta::specta]
pub fn get_active_sounds(state: State<AppState>) -> Vec<u32> {
    state.playing_sounds.lock().keys().copied().collect()
}

#[tauri::command]
#[specta::specta]
pub fn get_audio_apps() -> Result<Vec<types::AudioApp>, String> {
    audio::forwarding::get_audio_apps().map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn forward_app(pid: u32, state: tauri::State<AppState>) -> Result<u32, String> {
    log::debug!("Starting forwarder for app: {pid}");
    let cable = state
        .cable_device
        .lock()
        .clone()
        .ok_or("No cable device available")?;
    let volume = Arc::new(AtomicU32::new(1.0f32.to_bits()));

    let handle = audio::forwarding::forward_app(pid, cable, volume).map_err(|e| e.to_string())?;
    let id = state
        .next_id
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    state.forwarding_handles.lock().insert(id, handle);
    Ok(id)
}

#[tauri::command]
#[specta::specta]
pub fn stop_forward(id: u32, state: tauri::State<AppState>) -> Result<(), String> {
    log::debug!("Stopping forwarder with id: {id}");
    if let Some(handle) = state.forwarding_handles.lock().remove(&id) {
        handle.stop();
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn set_forward_volume(
    id: u32,
    volume: f32,
    state: tauri::State<AppState>,
) -> Result<(), String> {
    if let Some(handle) = state.forwarding_handles.lock().get(&id) {
        handle.set_volume(volume);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn set_mic_volume(volume: f32, state: tauri::State<AppState>) {
    let clamped = volume.clamp(0.0, 3.0);
    if let Some(h) = state.mic_handle.lock().as_ref() {
        h.set_volume(clamped)
    }
    state.cfg.lock().mic_volume = clamped;
}

#[tauri::command]
#[specta::specta]
pub fn get_mic_pitch(state: tauri::State<AppState>) -> f32 {
    f32::from_bits(state.mic_pitch.load(Ordering::Relaxed))
}

#[tauri::command]
#[specta::specta]
pub fn set_mic_pitch(semitones: f32, state: State<AppState>) {
    let clamped = semitones.clamp(-12.0, 12.0);
    state.mic_pitch.store(clamped.to_bits(), Ordering::Relaxed);
    if let Some(h) = state.mic_handle.lock().as_ref() {
        h.set_pitch(clamped)
    }
}

#[tauri::command]
#[specta::specta]
pub fn stop_mic(state: tauri::State<AppState>) {
    if let Some(h) = state.mic_handle.lock().as_ref() {
        h.stop()
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_tabs(state: tauri::State<AppState>) -> Vec<(types::Tab, Vec<types::SoundFile>)> {
    let cache = &state.cache;
    let cfg = state.cfg.lock();
    cfg.get_tabs()
        .iter()
        .map(|t| (t.clone(), cfg.list_tab_sounds(&t.id, cache)))
        .collect()
}

#[tauri::command]
#[specta::specta]
pub fn get_tab(
    state: tauri::State<AppState>,
    id: String,
) -> Option<(types::Tab, Vec<types::SoundFile>)> {
    let cache = &state.cache;
    let cfg = state.cfg.lock();
    cfg.get_tab(id.clone())
        .map(|t| (t.clone(), cfg.list_tab_sounds(&id, cache)))
}

#[tauri::command]
#[specta::specta]
pub fn add_tab(
    state: tauri::State<AppState>,
    name: String,
    kind: types::TabKind,
    path: Option<String>,
) {
    log::debug!("Adding {kind:?} tab: {path:?}");
    state.cfg.lock().add_tab(name, kind, path);
}

#[tauri::command]
#[specta::specta]
pub fn edit_tab(state: tauri::State<AppState>, tab: types::Tab) {
    state.cfg.lock().edit_tab(tab);
}

#[tauri::command]
#[specta::specta]
pub fn remove_tab(state: tauri::State<AppState>, id: String) {
    log::debug!("Removing tab: {id}");
    state.cfg.lock().remove_tab(id);
}

#[tauri::command]
#[specta::specta]
pub fn move_tab(state: tauri::State<AppState>, id: String, idx: u32) {
    log::debug!("Moving tab: {id} to index: {idx}");
    state.cfg.lock().move_tab(id, idx as usize);
}

#[tauri::command]
#[specta::specta]
pub fn copy_sounds_to_tab(
    state: tauri::State<AppState>,
    tab_id: String,
    paths: Vec<String>,
) -> Result<Vec<String>, String> {
    let dest_dir = {
        let cfg = state.cfg.lock();
        let tab = cfg.get_tab(tab_id).ok_or("Tab not found")?;
        if tab.kind != types::TabKind::Directory {
            return Err("Target tab is not a directory tab".into());
        }
        std::path::PathBuf::from(tab.path.ok_or("Directory tab has no path")?)
    };

    log::debug!("Copying {} sound(s) to {}", paths.len(), dest_dir.display());
    config::tab::copy_sounds_to_dir(&dest_dir, &paths)
}

#[tauri::command]
#[specta::specta]
pub fn get_hotkeys(state: State<AppState>) -> Vec<types::HotKeyEntry> {
    state.cfg.lock().get_hotkeys()
}

#[tauri::command]
#[specta::specta]
pub fn get_custom_css(state: State<AppState>) -> Result<String, String> {
    state.cfg.lock().get_custom_css()
}

#[tauri::command]
#[specta::specta]
pub fn save_custom_css(state: State<AppState>, css: String) -> Result<(), String> {
    log::debug!("Saving custom CSS...");
    state.cfg.lock().save_custom_css(&css)
}

#[tauri::command]
#[specta::specta]
pub fn install_noctalia_template(app: tauri::AppHandle) -> Result<String, String> {
    let path = app
        .path()
        .config_dir()
        .map_err(|e| e.to_string())?
        .join("noctalia/templates/open-soundboard.css");
    log::debug!("Writing noctalia theme to {path:#?}");
    config::Config::install_noctalia_theme(&path)?;
    Ok(path.display().to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn register_hotkey(
    hk: types::HotKeyEntry,
    state: State<'_, AppState>,
) -> Result<String, String> {
    log::debug!("Registering hotkey: {hk:?}");
    // Send register command
    let (tx, rx) = mpsc::channel();
    let tx_pipe = state.hotkey_tx.clone();
    tx_pipe
        .send(config::hotkey::HotKeyCmd::Register(hk.clone(), tx))
        .map_err(|e| format!("Worker thread communication broken: {e}"))?;

    // Receive result
    let result = rx.recv().map_err(|e| e.to_string())?;
    match result {
        Ok((returned_id, normalized_binding)) => {
            let mut normalized_hk = hk.clone();
            normalized_hk.binding = normalized_binding;
            state.cfg.lock().insert_hotkey(normalized_hk);
            Ok(returned_id.to_string())
        }
        Err(e) => Err(e),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn update_hotkey(
    hk: types::HotKeyEntry,
    state: State<'_, AppState>,
) -> Result<String, String> {
    unregister_hotkey(hk.id.clone().to_string(), state.clone())
        .await
        .map_err(|e| e.to_string())?;
    register_hotkey(hk, state).await
}

#[tauri::command]
#[specta::specta]
pub async fn unregister_hotkey(id: String, state: State<'_, AppState>) -> Result<(), String> {
    log::debug!("Unregistering hotkey: {id}");
    // Send unregister command
    let parsed = Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel();
    state
        .hotkey_tx
        .send(config::hotkey::HotKeyCmd::Unregister(parsed, tx))
        .map_err(|e| e.to_string())?;

    // Receive result
    rx.recv().map_err(|e| e.to_string())??;
    state.cfg.lock().remove_hotkey(parsed);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn mark_as_ready(state: State<AppState>) -> Result<(), String> {
    *state.frontend_ready.lock() = true;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn get_volume(state: State<AppState>) -> f32 {
    state.cfg.lock().volume
}

#[tauri::command]
#[specta::specta]
pub fn get_mic_volume(state: State<AppState>) -> f32 {
    state.cfg.lock().mic_volume
}

#[tauri::command]
#[specta::specta]
pub fn onboard(state: State<AppState>) -> Result<(), String> {
    state.cfg.lock().onboarded = true;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn is_onboarded(state: State<AppState>) -> bool {
    state.cfg.lock().onboarded
}

#[tauri::command]
#[specta::specta]
pub fn is_noctalia_installed(app: tauri::AppHandle) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }

    app.path()
        .config_dir()
        .map(|d| d.join("noctalia").is_dir())
        .unwrap_or(false)
}

#[tauri::command]
#[specta::specta]
pub fn get_normalize(state: State<AppState>) -> bool {
    state.cfg.lock().normalize
}

#[tauri::command]
#[specta::specta]
pub fn set_normalize(state: State<AppState>, normalize: bool) -> Result<(), String> {
    log::debug!("Setting normalization to {normalize}");
    state.cfg.lock().normalize = normalize;

    for h in state.playing_sounds.lock().values() {
        h.set_normalize(normalize);
    }

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn set_autostart(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    log::info!("Setting autostart to {enabled}");
    if enabled {
        app.autolaunch().enable().map_err(|e| e.to_string())
    } else {
        app.autolaunch().disable().map_err(|e| e.to_string())
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_autostart(app: tauri::AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn get_sound_config(state: State<AppState>, key: String) -> Option<types::SoundConfig> {
    state.cfg.lock().get_sound_config(&key)
}

#[tauri::command]
#[specta::specta]
pub fn set_sound_config(
    state: State<AppState>,
    key: String,
    config: types::SoundConfig,
) -> Result<(), String> {
    state.cfg.lock().set_sound_config(&key, config)
}

#[tauri::command]
#[specta::specta]
pub fn get_sounds_config(state: State<AppState>) -> HashMap<String, types::SoundConfig> {
    state.cfg.lock().get_sounds_config().clone()
}

#[tauri::command]
#[specta::specta]
pub fn clear_all_cache(state: State<AppState>) -> Result<(), String> {
    log::info!("Clearing all cache...");
    state.cache.clear_all_cache().map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn get_sounds_history(state: State<AppState>) -> Result<Vec<String>, String> {
    state.cache.get_sounds_history().map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn probe_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<types::UrlProbeResult, String> {
    let ytdlp = state.ytdlp.clone();
    tauri::async_runtime::spawn_blocking(move || ytdlp.probe_url(&url))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
#[specta::specta]
pub async fn download_from_url(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    tab_id: String,
    items: Vec<types::UrlDownloadItem>,
) -> Result<Vec<String>, String> {
    if items.is_empty() {
        return Ok(Vec::new());
    }

    let (tab_kind, dest_dir) = {
        let cfg = state.cfg.lock();
        let tab = cfg.get_tab(tab_id.clone()).ok_or("Tab not found")?;
        let dir = match tab.kind {
            types::TabKind::Directory => {
                std::path::PathBuf::from(tab.path.ok_or("Directory tab has no path")?)
            }
            types::TabKind::User | types::TabKind::Favourite => state.ytdlp.downloads_dir(),
        };
        (tab.kind, dir)
    };

    let ytdlp = state.ytdlp.clone();
    let app_for_dl = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        ytdlp.download_items(&app_for_dl, &dest_dir, &items)
    })
    .await
    .map_err(|e| e.to_string())??;

    // Register downloaded paths on User or Favourite tabs
    if !saved.is_empty() {
        let mut cfg = state.cfg.lock();
        match tab_kind {
            types::TabKind::User => {
                if let Some(mut tab) = cfg.get_tab(tab_id) {
                    for path in &saved {
                        if !tab.sounds.contains(path) {
                            tab.sounds.push(path.clone());
                        }
                    }
                    cfg.edit_tab(tab);
                }
            }
            types::TabKind::Favourite => {
                for path in &saved {
                    let mut sound_cfg = cfg.get_sound_config(path).unwrap_or(types::SoundConfig {
                        tags: Vec::new(),
                        pins: Vec::new(),
                    });
                    if !sound_cfg.tags.iter().any(|t| t == "favourite") {
                        sound_cfg.tags.push("favourite".to_string());
                    }
                    let _ = cfg.set_sound_config(path, sound_cfg);
                }
            }
            types::TabKind::Directory => {}
        }
    }

    Ok(saved)
}

#[tauri::command]
#[specta::specta]
pub fn get_downloads_dir(state: State<AppState>) -> String {
    state.ytdlp.downloads_dir().to_string_lossy().into_owned()
}
