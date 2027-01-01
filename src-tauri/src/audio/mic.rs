//! Logic for microphone forwarding and controlling playback.

use cpal::traits::{DeviceTrait, StreamTrait};
use ringbuf::HeapProd;
use ringbuf::traits::{Consumer, Observer, Producer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::audio::helpers::channels;
use crate::audio::helpers::pitch::PitchShifter;
use crate::audio::helpers::resample::ChunkResampler;
use crate::audio::{PlaybackState, output};
use crate::dfn3::Dfn3;

/// Handle for controlling the microphone output.
pub struct MicrophoneHandle {
    volume: Arc<AtomicU32>,
    pitch: Arc<AtomicU32>,
    denoise: Arc<AtomicBool>,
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

    /// Enable or disable DeepFilterNet3 noise suppression.
    pub fn set_denoise(&self, enabled: bool) {
        self.denoise.store(enabled, Ordering::Relaxed);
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
    denoise: Arc<AtomicBool>,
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

    // Initialize denoiser and pitch shifter
    let mut was_denoising = denoise.load(Ordering::Relaxed);
    let mut needs_prefill = was_denoising;
    let mut dfn3 = Dfn3::new(
        input_rate,
        input_channels,
        cable_rate,
        cable_channels,
        was_denoising,
    )?;
    log::info!(
        "Mic forwarding: input={}Hz {}ch -> cable={}Hz {}ch (denoise={}, resample={})",
        input_rate,
        input_channels,
        cable_rate,
        cable_channels,
        was_denoising,
        dfn3.needs_resampling(),
    );
    let mut pitch_shifter = PitchShifter::new(cable_channels, cable_rate)?;

    // Ring buffer between the real-time input callback and this processing thread
    let (mut in_prod, mut in_cons) = output::create_ring_buffer(input_rate, input_channels, 50);
    let waiting = Arc::new(AtomicBool::new(false));
    let in_overruns = Arc::new(AtomicU64::new(0));
    let worker_thread = std::thread::current();

    // Start the stream
    let state_cb = state.clone();
    let waiting_cb = waiting.clone();
    let in_overruns_cb = in_overruns.clone();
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
                if waiting_cb.swap(false, Ordering::AcqRel) {
                    worker_thread.unpark();
                }
            }
            if copy < data.len() {
                in_overruns_cb
                    .fetch_add(((data.len() - copy) / input_channels) as u64, Ordering::Relaxed);
            }
        },
        |e| log::error!("Mic input stream error: {e}"),
        None,
    )?;
    stream.play()?;

    // Process captured audio on this worker thread until stopped
    let buf_frames = (input_rate as usize / 100).max(128);
    let mut raw_buf = vec![0.0f32; buf_frames * input_channels];
    let dfn3_cushion = ((cable_rate as usize * if dfn3.needs_resampling() { 20 } else { 14 })
        / 1000)
        * cable_channels;
    let mut out_overruns: u64 = 0;
    let mut last_xrun_log = Instant::now();

    while !matches!(
        PlaybackState::from(state.load(Ordering::Relaxed)),
        PlaybackState::Stopped
    ) {
        if last_xrun_log.elapsed() >= Duration::from_secs(5) {
            let in_ov = in_overruns.swap(0, Ordering::Relaxed);
            if in_ov > 0 || out_overruns > 0 {
                log::warn!(
                    "Mic ring buffer overruns in last 5s: input={in_ov} frames, output={out_overruns} frames"
                );
                out_overruns = 0;
            }
            last_xrun_log = Instant::now();
        }

        let avail_frames = in_cons.occupied_len() / input_channels;
        let to_read = (avail_frames * input_channels).min(raw_buf.len());
        if to_read == 0 {
            waiting.store(true, Ordering::Release);
            if in_cons.occupied_len() / input_channels == 0 {
                std::thread::park_timeout(Duration::from_millis(10));
            }
            waiting.store(false, Ordering::Relaxed);
            continue;
        }

        let read = in_cons.pop_slice(&mut raw_buf[..to_read]);
        if read == 0 {
            continue;
        }

        let semitones = f32::from_bits(pitch.load(Ordering::Relaxed));
        let denoise_on = denoise.load(Ordering::Relaxed);

        // Denoise
        let chunk = if denoise_on {
            if !was_denoising {
                was_denoising = true;
                needs_prefill = true;
                dfn3.reset(true);
            }
            match dfn3.process(&raw_buf[..read]) {
                Ok(out) if !out.is_empty() => out,
                Ok(_) => continue,
                Err(e) => {
                    log::warn!("Mic denoise failed: {e}");
                    continue;
                }
            }
        } else {
            if was_denoising {
                was_denoising = false;
                needs_prefill = false;
                dfn3.reset(false);
                if let Some(r) = &mut resampler {
                    r.reset();
                }
            }

            // Channel remix to match cable
            let mut c = channels::remix(&raw_buf[..read], input_channels, cable_channels);

            // Resample if needed
            if let Some(r) = &mut resampler {
                match r.process(&c, 1.0) {
                    Ok(out) if !out.is_empty() => c = out,
                    Ok(_) => continue,
                    Err(e) => {
                        log::warn!("Mic resample failed: {e}");
                        continue;
                    }
                }
            }
            c
        };

        // Pitch shift if needed
        let pitched = pitch_shifter.process(chunk, semitones);
        if !pitched.is_empty() {
            // Prime the output buffer once when denoising starts so 480-sample
            // DFN3 frames don't immediately beat-underrun 512/1024-sample callbacks.
            if needs_prefill {
                needs_prefill = false;
                if prod.is_empty() {
                    let pad = dfn3_cushion.min(prod.vacant_len().saturating_sub(pitched.len()));
                    if pad > 0 {
                        let _ = prod.push_slice(&vec![0.0; pad]);
                    }
                }
            }
            let pushed = prod.push_slice(&pitched);
            if pushed < pitched.len() {
                out_overruns += ((pitched.len() - pushed) / cable_channels) as u64;
            }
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
    denoise: bool,
) -> Result<MicrophoneHandle, Box<dyn std::error::Error>> {
    // Initialize
    let state = Arc::new(AtomicU8::new(PlaybackState::Playing as u8));
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    let volume = Arc::new(AtomicU32::new(volume.clamp(0.0, 3.0).to_bits()));
    let pitch = Arc::new(AtomicU32::new(pitch.clamp(-12.0, 12.0).to_bits()));
    let denoise = Arc::new(AtomicBool::new(denoise));
    let config = cable_device
        .default_output_config()
        .map_err(|e| format!("Failed to get cable device config: {e}"))?;
    let cable_rate = config.sample_rate();
    let cable_channels = config.channels() as usize;
    let (prod, cons) = output::create_ring_buffer(cable_rate, cable_channels, 100);

    // Output mic to virtual cable first so it is consuming before capture starts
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

    // Spawn microphone capture loop
    let state_mic = state.clone();
    let pitch_mic = pitch.clone();
    let denoise_mic = denoise.clone();
    std::thread::spawn(move || {
        if let Err(e) = microphone_loop(
            input_device,
            cable_rate,
            cable_channels,
            prod,
            state_mic,
            pitch_mic,
            denoise_mic,
        ) {
            log::error!("Error while forwarding microphone: {e}");
        }
    });

    Ok(MicrophoneHandle {
        state,
        volume,
        pitch,
        denoise,
    })
}
