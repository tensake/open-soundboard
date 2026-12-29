//! Provides methods for forwarding audio from a specific process by using PID to the virtual cable device.

use crate::audio::PlaybackState;
use crate::types::AudioApp;
use cpal::traits::DeviceTrait;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

/// Handle for controlling a forwarder.
pub struct ForwardingHandle {
    state: Arc<AtomicU8>,
    volume: Arc<AtomicU32>,
}

impl ForwardingHandle {
    pub fn stop(&self) {
        self.state
            .store(PlaybackState::Stopped as u8, Ordering::Relaxed);
    }

    pub fn set_volume(&self, vol: f32) {
        let clamped = vol.clamp(0.0, 1.0);
        self.volume.store(clamped.to_bits(), Ordering::Relaxed);
    }

    pub fn is_done(&self) -> bool {
        matches!(
            PlaybackState::from(self.state.load(Ordering::Relaxed)),
            PlaybackState::Stopped
        )
    }
}

pub fn get_audio_apps() -> Result<Vec<AudioApp>, Box<dyn std::error::Error>> {
    #[cfg(target_os = "windows")]
    {
        windows::list_sessions()
    }

    #[cfg(target_os = "linux")]
    {
        linux::list_applications()
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Err("App audio forwarding is not supported on this OS".into())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn forward_app(
    _id: u32,
    _cable_device: Arc<cpal::Device>,
    _volume: Arc<AtomicU32>,
) -> Result<ForwardingHandle, Box<dyn std::error::Error>> {
    Err("App audio forwarding is not supported on this OS".into())
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub fn forward_app(
    id: u32,
    cable_device: Arc<cpal::Device>,
    volume: Arc<AtomicU32>,
) -> Result<ForwardingHandle, Box<dyn std::error::Error>> {
    let state = Arc::new(AtomicU8::new(PlaybackState::Playing as u8));
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    let config = cable_device
        .default_output_config()
        .map_err(|e| format!("Failed to get cable device config: {e}"))?;
    let state_fwd = state.clone();
    let cable_rate = config.sample_rate();
    let cable_channels = config.channels() as usize;
    let (prod, cons) = crate::audio::output::create_ring_buffer(cable_rate, cable_channels, 150);

    #[cfg(target_os = "windows")]
    {
        std::thread::spawn(move || {
            if let Err(e) =
                windows::forwarding_loop(id, cable_rate, cable_channels, prod, state_fwd)
            {
                log::error!("Error while forwarding app audio: {e}");
            }
        });
    }

    #[cfg(target_os = "linux")]
    {
        std::thread::spawn(move || {
            if let Err(e) = linux::start_forwarding(id, cable_rate, cable_channels, prod, state_fwd)
            {
                log::error!("Error while forwarding app audio: {e}");
            }
        });
    }

    crate::audio::output::spawn_stream(
        cable_device,
        config,
        cons,
        state.clone(),
        volume.clone(),
        Some(ready_tx),
    );

    ready_rx
        .recv()
        .map_err(|_| "Audio thread died unexpectedly")??;

    Ok(ForwardingHandle { state, volume })
}
