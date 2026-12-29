//! Provides methods for decoding an audio file.

use crate::audio::PlaybackState;
use crate::audio::helpers::channels;
use crate::audio::helpers::pcm;
use crate::audio::helpers::resample::ChunkResampler;
use crate::audio::output;
use ringbuf::HeapProd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use symphonia::core::formats::{SeekMode, SeekTo};
use symphonia::core::units::Time;

pub struct DecodeConfig {
    pub cable_rate: u32,
    pub cable_channels: usize,
    pub local_rate: u32,
    pub local_channels: usize,
    pub frames_total: Arc<AtomicU64>,
    pub frames_progress: Arc<AtomicU64>,
    pub speed: Arc<AtomicU32>,
    pub should_normalize: Arc<AtomicBool>,
    pub normalization_gain: Arc<AtomicU32>,
}

/// Decodes an audio file and writes the resampled chunks to the output ring buffers.
///
/// This function is blocking and should be run in a separate thread.
pub fn decode_loop(
    path: &str,
    cfg: DecodeConfig,
    mut prod: HeapProd<f32>,
    mut prod_local: HeapProd<f32>,
    rx_seek: mpsc::Receiver<f32>,
    state: Arc<AtomicU8>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut audio_params = pcm::probe_audio_file(path)?;

    let base_ratio = cfg.cable_rate as f64 / audio_params.rate as f64;
    let mut resampler = ChunkResampler::new(base_ratio, 3.0, cfg.cable_channels)?;
    let mut local_resampler = (cfg.local_rate != cfg.cable_rate)
        .then(|| {
            let local_ratio = cfg.local_rate as f64 / audio_params.rate as f64;
            ChunkResampler::new(local_ratio, 3.0, cfg.local_channels)
        })
        .transpose()?;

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
            let target_secs = secs.max(0.0) as f64;
            let Some(time) = Time::try_from_secs_f64(target_secs) else {
                log::warn!("Invalid seek time: {secs}");
                continue;
            };
            match audio_params.format.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(audio_params.track_id),
                },
            ) {
                Ok(_) => {
                    audio_params.decoder.reset();
                    resampler.reset();
                    if let Some(r) = &mut local_resampler {
                        r.reset();
                    }

                    let current_frames = (target_secs * cfg.cable_rate as f64) as u64;
                    cfg.frames_progress.store(current_frames, Ordering::Relaxed);
                }
                Err(e) => log::error!("Seek failed: {e}"),
            }
        }

        // Decode packet
        let Some(mut chunk) = audio_params.next_f32_chunk()? else {
            break;
        };

        // Normalize before resampling so both outputs share the same gain
        if cfg.should_normalize.load(Ordering::Relaxed) {
            let gain = f32::from_bits(cfg.normalization_gain.load(Ordering::Relaxed));
            for s in chunk.iter_mut() {
                *s *= gain;
            }
        }

        let current_speed = f32::from_bits(cfg.speed.load(Ordering::Relaxed)) as f64;

        // Remix and resample for cable output
        let cable_in = channels::remix(&chunk, audio_params.channels, cfg.cable_channels);
        let source_frames = (cable_in.len() / cfg.cable_channels) as u64;
        let cable_equiv_frames = (source_frames as f64 * base_ratio) as u64;
        cfg.frames_progress
            .fetch_add(cable_equiv_frames, Ordering::Relaxed);

        let cable_out = resampler.process(&cable_in, current_speed)?;

        // Remix (and resample if local sample rate differs) for local output
        let local_out = if let Some(r) = &mut local_resampler {
            let local_in = channels::remix(&chunk, audio_params.channels, cfg.local_channels);
            r.process(&local_in, current_speed)?
        } else {
            channels::remix(&cable_out, cfg.cable_channels, cfg.local_channels)
        };

        if !cable_out.is_empty() && !output::push_blocking(&mut prod, &cable_out, &state) {
            break;
        }
        if !local_out.is_empty() && !output::push_blocking(&mut prod_local, &local_out, &state) {
            break;
        }
    }

    Ok(())
}
