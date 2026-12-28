//! Logic for microphone forwarding and controlling playback.

use cpal::traits::{DeviceTrait, StreamTrait};
use ringbuf::HeapProd;
use ringbuf::traits::Producer;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc;

use crate::audio::helpers::pitch::PitchShifter;
use crate::audio::helpers::resample::ChunkResampler;
use crate::audio::helpers::channels;
use crate::audio::{PlaybackState, output};

/// Handle for controlling the microphone output.
pub struct MicrophoneHandle {
    volume: Arc<AtomicU32>,
    pitch: Arc<AtomicU32>,
    state: Arc<AtomicU8>,
}

impl MicrophoneHandle {
    /// Set the volume level for the microphone.
    pub fn set_volume(&self, volume: f32) {
        let clamped = volume.clamp(0.0, 3.0);
        self.volume.store(clamped.to_bits(), Ordering::Relaxed);
    }

    /// Get the current volume level for the microphone.
    #[allow(unused)]
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    /// Change the pitch of the microphone.
    pub fn set_pitch(&self, semitones: f32) {
        let clamped = semitones.clamp(-12.0, 12.0);
        self.pitch.store(clamped.to_bits(), Ordering::Relaxed);
    }

    /// Get the current pitch of the microphone.
    #[allow(unused)]
    pub fn pitch(&self) -> f32 {
        f32::from_bits(self.pitch.load(Ordering::Relaxed))
    }

    /// Stop microphone playback.
    pub fn stop(&self) {
        self.state
            .store(PlaybackState::Stopped as u8, Ordering::Relaxed);
    }
}

/// Microphone loop that reads audio from the input device and pushes it to `prod`.
fn microphone_loop(
    input_device: Arc<cpal::Device>,
    cable_rate: u32,
    cable_channels: usize,
    mut prod: HeapProd<f32>,
    state: Arc<AtomicU8>,
    pitch: Arc<AtomicU32>,
) -> Result<(), Box<dyn std::error::Error>> {
    // Get microphone config
    let input_config = input_device
        .default_input_config()
        .map_err(|e| format!("Failed to get input device config: {e}"))?;
    let input_rate = input_config.sample_rate();
    let input_channels = input_config.channels() as usize;

    // Build resampler if needed
    let ratio = cable_rate as f64 / input_rate as f64;
    let mut resampler = (input_rate != cable_rate)
        .then(|| ChunkResampler::new(ratio, 1.1, cable_channels))
        .transpose()?;

    // Initialize pitch shifter for each channel
    let mut pitch_shifter = PitchShifter::new(cable_channels, cable_rate)?;

    // Start the stream
    let state_cb = state.clone();
    let pitch_cb = pitch.clone();
    let stream = input_device.build_input_stream(
        input_config.into(),
        move |data: &[f32], _| {
            if matches!(
                PlaybackState::from(state_cb.load(Ordering::Relaxed)),
                PlaybackState::Stopped
            ) {
                return;
            }

            let semitones = f32::from_bits(pitch_cb.load(Ordering::Relaxed));

            // Channel remix to match cable
            let mut chunk = channels::remix(data, input_channels, cable_channels);

            // Resample if needed
            if let Some(r) = &mut resampler {
                match r.process(&chunk, 1.0) {
                    Ok(out) => chunk = out,
                    Err(e) => {
                        log::warn!("Mic resample failed: {e}");
                        return;
                    }
                }
                if chunk.is_empty() {
                    return;
                }
            }

            // Pitch shift if needed
            let pitched = pitch_shifter.process(chunk, semitones);
            if pitched.is_empty() {
                return;
            }

            // Push mic chunk without blocking to maintain real-time
            let _ = prod.push_slice(&pitched);
        },
        |e| log::error!("Mic input stream error: {e}"),
        None,
    )?;
    stream.play()?;

    // Keep stream alive until stopped
    output::wait_until_stopped(&state);
    drop(stream);

    Ok(())
}

/// Start forwarding audio from the default input device to the virtual cable
pub fn start_forwarding(
    input_device: Arc<cpal::Device>,
    cable_device: Arc<cpal::Device>,
    volume: f32,
    pitch: f32,
) -> Result<MicrophoneHandle, Box<dyn std::error::Error>> {
    // Initialize
    let state = Arc::new(AtomicU8::new(PlaybackState::Playing as u8));
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    let volume = Arc::new(AtomicU32::new(volume.clamp(0.0, 3.0).to_bits()));
    let pitch = Arc::new(AtomicU32::new(pitch.clamp(-12.0, 12.0).to_bits()));
    let config = cable_device
        .default_output_config()
        .map_err(|e| format!("Failed to get cable device config: {e}"))?;
    let (prod, cons) = output::create_ring_buffer(
        config.sample_rate(),
        config.channels() as usize,
        100,
    );

    // Spawn microphone capture loop
    let state_mic = state.clone();
    let pitch_mic = pitch.clone();
    std::thread::spawn(move || {
        if let Err(e) = microphone_loop(
            input_device,
            config.sample_rate(),
            config.channels() as usize,
            prod,
            state_mic,
            pitch_mic,
        ) {
            log::error!("Error while forwarding microphone: {e}");
        }
    });

    // Output mic to virtual cable
    output::spawn_stream(
        cable_device,
        config,
        cons,
        state.clone(),
        volume.clone(),
        Some(ready_tx),
    );

    // Wait until the output stream is fully ready
    ready_rx
        .recv()
        .map_err(|_| "Audio thread died unexpectedly")??;

    Ok(MicrophoneHandle {
        state,
        volume,
        pitch,
    })
}
