//! Provides methods for decoding an audio file.

use crate::audio::PlaybackState;
use crate::audio::helpers::channels;
use crate::audio::helpers::pcm;
use crate::audio::helpers::resample::ChunkResampler;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use symphonia::core::formats::{SeekMode, SeekTo};
use symphonia::core::units::Time;

pub struct DecodeConfig {
    pub cable_rate: u32,
    pub cable_channels: usize,
    pub local_channels: usize,
    pub frames_total: Arc<AtomicU64>,
    pub frames_progress: Arc<AtomicU64>,
    pub speed: Arc<AtomicU32>,
    pub should_normalize: Arc<AtomicBool>,
    pub normalization_gain: Arc<AtomicU32>,
}

/// Decodes an audio file and sends the resampled chunks to tx.
///
/// This function is blocking and should be run in a separate thread.
pub fn decode_loop(
    path: &str,
    cfg: DecodeConfig,
    tx: mpsc::SyncSender<Vec<f32>>,
    tx_local: mpsc::SyncSender<Vec<f32>>,
    rx_seek: mpsc::Receiver<f32>,
    state: Arc<AtomicU8>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut audio_params = pcm::probe_audio_file(path)?;

    let base_ratio = cfg.cable_rate as f64 / audio_params.rate as f64;
    let mut resampler = ChunkResampler::new(base_ratio, 3.0, cfg.cable_channels)?;

    // Set total frame count
    if let Some(n) = audio_params.num_frames {
        let cable_total = (n as f64 * base_ratio) as u64;
        cfg.frames_total.store(cable_total, Ordering::Relaxed);
    }

    // Process audio chunks in a loop
    loop {
        // Respect stop signal from handle
        if matches!(
            PlaybackState::from(state.load(Ordering::Relaxed)),
            PlaybackState::Stopped
        ) {
            break;
        }

        // Check for seek
        if let Ok(secs) = rx_seek.try_recv() {
            match audio_params.format.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::try_from_secs_f64(secs as f64).unwrap_or(Time::ZERO),
                    track_id: Some(audio_params.track_id),
                },
            ) {
                Ok(_) => {
                    audio_params.decoder.reset();
                    resampler.reset();

                    let current_frames = (secs as f64 * cfg.cable_rate as f64) as u64;
                    cfg.frames_progress.store(current_frames, Ordering::Relaxed);
                }
                Err(e) => log::error!("Seek failed: {e}"),
            }
        }

        // Decode packet
        let Some(chunk) = audio_params.next_f32_chunk()? else {
            break;
        };

        // Remix for cable if needed
        let chunk = channels::remix(&chunk, audio_params.channels, cfg.cable_channels);

        // Update progress
        let source_frames = (chunk.len() / cfg.cable_channels) as u64;
        let cable_equiv_frames = (source_frames as f64 * base_ratio) as u64;
        cfg.frames_progress
            .fetch_add(cable_equiv_frames, Ordering::Relaxed);

        // Resample to match cable sample rate if needed
        let current_speed = f32::from_bits(cfg.speed.load(Ordering::Relaxed)) as f64;
        let mut chunk = resampler.process(&chunk, current_speed)?;
        if chunk.is_empty() {
            continue;
        }

        // Normalize if needed
        if cfg.should_normalize.load(Ordering::Relaxed) {
            let gain = f32::from_bits(cfg.normalization_gain.load(Ordering::Relaxed));
            for s in chunk.iter_mut() {
                *s *= gain;
            }
        }

        // Remix for local output if needed
        let local_chunk = channels::remix(&chunk, cfg.cable_channels, cfg.local_channels);

        // Send to local and cable output stream
        if tx.send(chunk).is_err() || tx_local.send(local_chunk).is_err() {
            break;
        }
    }

    Ok(())
}
