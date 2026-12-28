//! Logic for microphone forwarding and controlling playback.

use cpal::traits::{DeviceTrait, StreamTrait};
use ringbuf::HeapProd;
use ringbuf::traits::{Consumer, Observer, Producer};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc;

use crate::audio::helpers::channels;
use crate::audio::helpers::pitch::PitchShifter;
use crate::audio::helpers::resample::ChunkResampler;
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

    // Ring buffer between the real-time input callback and this processing thread
    let (mut in_prod, mut in_cons) = output::create_ring_buffer(input_rate, input_channels, 50);

    // Start the stream
    let state_cb = state.clone();
    let stream = input_device.build_input_stream(
        input_config.into(),
        move |data: &[f32], _| {
            if matches!(
                PlaybackState::from(state_cb.load(Ordering::Relaxed)),
                PlaybackState::Stopped
            ) {
                return;
            }

            let vacant_frames = in_prod.vacant_len() / input_channels;
            let copy = (vacant_frames * input_channels).min(data.len());
            if copy > 0 {
                let _ = in_prod.push_slice(&data[..copy]);
            }
        },
        |e| log::error!("Mic input stream error: {e}"),
        None,
    )?;
    stream.play()?;

    // Process captured audio on this worker thread until stopped
    let buf_frames = (input_rate as usize / 100).max(128);
    let mut raw_buf = vec![0.0f32; buf_frames * input_channels];
    while !matches!(
        PlaybackState::from(state.load(Ordering::Relaxed)),
        PlaybackState::Stopped
    ) {
        let avail_frames = in_cons.occupied_len() / input_channels;
        let to_read = (avail_frames * input_channels).min(raw_buf.len());
        if to_read == 0 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            continue;
        }

        let read = in_cons.pop_slice(&mut raw_buf[..to_read]);
        if read == 0 {
            continue;
        }

        let semitones = f32::from_bits(pitch.load(Ordering::Relaxed));

        // Channel remix to match cable
        let mut chunk = channels::remix(&raw_buf[..read], input_channels, cable_channels);

        // Resample if needed
        if let Some(r) = &mut resampler {
            match r.process(&chunk, 1.0) {
                Ok(out) => chunk = out,
                Err(e) => {
                    log::warn!("Mic resample failed: {e}");
                    continue;
                }
            }
            if chunk.is_empty() {
                continue;
            }
        }

        // Pitch shift if needed
        let pitched = pitch_shifter.process(chunk, semitones);
        if !pitched.is_empty() {
            let _ = prod.push_slice(&pitched);
        }
    }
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
    let (prod, cons) =
        output::create_ring_buffer(config.sample_rate(), config.channels() as usize, 100);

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
