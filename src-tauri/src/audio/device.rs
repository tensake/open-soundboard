//! Logic for getting the virtual cable device on Windows or
//! creating a null sink on Linux as well as listening for device changes.

use crate::AppState;
use crate::audio;
use crate::types;
use cpal::traits::{DeviceTrait, HostTrait};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tauri::Manager;
use tauri_specta::Event;

/// Get the default microphone device.
pub fn get_input_device() -> Result<cpal::Device, String> {
    cpal::default_host()
        .default_input_device()
        .ok_or("No default input device found".to_string())
}

/// Get the default output device.
pub fn get_output_device() -> Result<cpal::Device, String> {
    cpal::default_host()
        .default_output_device()
        .ok_or("No default output device found".to_string())
}

/// Poll for default device changes and update the app state.
pub fn listen_devices(app: tauri::AppHandle) {
    // Wait for frontend to be ready
    log::debug!("Waiting for frontend to be ready...");
    loop {
        let state = match app.try_state::<AppState>() {
            Some(s) => s,
            None => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            }
        };
        if *state.frontend_ready.lock() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    log::info!("Starting to listen to device changes...");
    let mut shown_alerts: std::collections::HashSet<String> = std::collections::HashSet::new();
    loop {
        let state = match app.try_state::<AppState>() {
            Some(s) => s,
            None => {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            }
        };

        // Helper function to poll for a device and update state
        let mut poll_device = |label: &str,
                               f: fn() -> Result<cpal::Device, String>,
                               slot: &Mutex<Option<Arc<cpal::Device>>>|
         -> bool {
            let alert_key = format!("{label} device error");
            let new = match f() {
                Ok(dev) => {
                    // Dismiss the alert if it was previously shown
                    if shown_alerts.remove(&alert_key) {
                        let _ = types::AlertDismissEvent(alert_key).emit(&app);
                    }

                    Some(Arc::new(dev))
                }
                Err(e) => {
                    log::warn!("Failed to get {label} device: {e}");
                    if shown_alerts.insert(alert_key.clone()) {
                        let _ = types::AlertEvent(types::Alert {
                            kind: types::AlertKind::Error,
                            title: alert_key,
                            message: e,
                        })
                        .emit(&app);
                    }
                    None
                }
            };
            let changed = device_name_changed(&slot.lock(), &new);
            if changed {
                let name = device_name(&new);
                log::info!("Using {label} device: {name:?}");
                *slot.lock() = new;
            }
            changed
        };

        let input_changed = poll_device(
            "Input",
            audio::device::get_input_device,
            &state.input_device,
        );
        let cable_changed = poll_device("Cable", audio::device::get_cable, &state.cable_device);
        let output_changed = poll_device(
            "Output",
            audio::device::get_output_device,
            &state.output_device,
        );

        if input_changed || cable_changed {
            start_mic_forwarding(&state);
        }

        if output_changed {
            log::info!("Output device changed, stopping all sounds...");
            for (_, h) in state.playing_sounds.lock().drain() {
                h.stop();
            }
        }

        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}

fn start_mic_forwarding(state: &AppState) {
    if let Some(handle) = state.mic_handle.lock().take() {
        handle.stop();
    }

    let input_dev = state.input_device.lock().clone();
    let cable_dev = state.cable_device.lock().clone();
    let (volume, denoise) = {
        let cfg = state.cfg.lock();
        (cfg.mic_volume, cfg.mic_denoise)
    };
    let pitch = f32::from_bits(state.mic_pitch.load(Ordering::Relaxed));
    if let (Some(input_dev), Some(cable_dev)) = (input_dev, cable_dev) {
        match audio::mic::start_forwarding(input_dev, cable_dev, volume, pitch, denoise) {
            Ok(handle) => {
                log::info!("Mic forwarding restarted with new device");
                *state.mic_handle.lock() = Some(handle);
            }
            Err(e) => {
                log::warn!("Failed to restart mic forwarding: {e}");
            }
        }
    }
}

fn device_name(dev: &Option<Arc<cpal::Device>>) -> Option<String> {
    dev.as_ref()
        .and_then(|d| d.description().ok())
        .map(|desc| desc.name().to_string())
}

fn device_name_changed(cur: &Option<Arc<cpal::Device>>, new: &Option<Arc<cpal::Device>>) -> bool {
    device_name(cur) != device_name(new)
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn find_output_device(name_substr: &str, err_msg: &str) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    host.output_devices()
        .map_err(|e| format!("Failed to list output devices: {e}"))?
        .find(|d| {
            d.description()
                .map(|desc| desc.name().contains(name_substr))
                .unwrap_or(false)
        })
        .ok_or_else(|| err_msg.to_string())
}

/// On Windows, get VB-Audio virtual cable device.
#[cfg(target_os = "windows")]
pub fn get_cable() -> Result<cpal::Device, String> {
    find_output_device(
        "CABLE Input",
        "Virtual Cable not found. Install on https://vb-audio.com/Cable/",
    )
}

#[cfg(target_os = "linux")]
fn create_virtual_sink() {
    let sink_exists = std::process::Command::new("pactl")
        .args(["list", "sinks", "short"])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|l| l.contains("OpenSoundBoard"))
        })
        .unwrap_or(false);

    let source_exists = std::process::Command::new("pactl")
        .args(["list", "sources", "short"])
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|l| l.contains("OpenSoundBoard_Input"))
        })
        .unwrap_or(false);

    // Skip creation if sink already exist
    if sink_exists && source_exists {
        return;
    }

    // Clean up only OpenSoundBoard's previous remap-source module
    if let Ok(output) = std::process::Command::new("pactl")
        .args(["list", "modules", "short"])
        .output()
    {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if line.contains("module-remap-source")
                && line.contains("source_name=OpenSoundBoard_Input")
                && let Some(id) = line.split_whitespace().next()
                && let Err(e) = std::process::Command::new("pactl")
                    .args(["unload-module", id])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
            {
                log::warn!("Failed to unload old virtual mic module {id}: {e}");
            }
        }
    }

    // Create null sink
    if !sink_exists {
        match std::process::Command::new("pactl")
            .args([
                "load-module",
                "module-null-sink",
                "sink_name=OpenSoundBoard",
                "sink_properties=device.description=OpenSoundBoard_Output device.class=abstract",
            ])
            .stdout(std::process::Stdio::null())
            .status()
        {
            Ok(s) if s.success() => {}
            Ok(s) => log::warn!("pactl failed to create virtual sink: {s}"),
            Err(e) => log::warn!("Failed to run pactl for virtual sink: {e}"),
        }
    }

    // Create virtual microphone
    match std::process::Command::new("pactl")
        .args([
            "load-module",
            "module-remap-source",
            "master=OpenSoundBoard.monitor",
            "source_name=OpenSoundBoard_Input",
            "source_properties=device.description=OpenSoundBoard_Input device.class=abstract device.type=virtual",
        ])
        .stdout(std::process::Stdio::null())
        .status()
    {
        Ok(s) if s.success() => {}
        Ok(s) => log::warn!("pactl failed to create virtual mic: {s}"),
        Err(e) => log::warn!("Failed to run pactl for virtual mic: {e}"),
    }
}

/// On Linux, get virtual sink.
#[cfg(target_os = "linux")]
pub fn get_cable() -> Result<cpal::Device, String> {
    create_virtual_sink();
    find_output_device("OpenSoundBoard", "Virtual sink not found")
}

/// On macOS, get BlackHole virtual audio device.
#[cfg(target_os = "macos")]
pub fn get_cable() -> Result<cpal::Device, String> {
    find_output_device(
        "BlackHole",
        "BlackHole not found. Install on https://github.com/ExistentialAudio/BlackHole",
    )
}

/// Fallback for any other unsupported OS.
#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
pub fn get_cable() -> Result<cpal::Device, String> {
    Err("Your OS is not supported.".to_string())
}
