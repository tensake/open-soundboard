//! Logic for writing audio to the device.

use cpal::traits::{DeviceTrait, StreamTrait};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc;

use crate::audio::PlaybackState;

pub fn create_ring_buffer(
    sample_rate: u32,
    channels: usize,
    buffer_ms: usize,
) -> (HeapProd<f32>, HeapCons<f32>) {
    let frames = (sample_rate as usize * buffer_ms) / 1000;
    let capacity = (frames * channels).max(2048);
    HeapRb::<f32>::new(capacity).split()
}

/// Writes all samples to `prod`, waiting briefly when full and stopping if stopped or closed.
pub fn push_blocking(prod: &mut HeapProd<f32>, mut data: &[f32], state: &AtomicU8) -> bool {
    while !data.is_empty() {
        if matches!(
            PlaybackState::from(state.load(Ordering::Relaxed)),
            PlaybackState::Stopped
        ) || !prod.read_is_held()
        {
            return false;
        }

        let pushed = prod.push_slice(data);
        data = &data[pushed..];
        if !data.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    true
}

pub fn wait_until_stopped(state: &AtomicU8) {
    while !matches!(
        PlaybackState::from(state.load(Ordering::Relaxed)),
        PlaybackState::Stopped
    ) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Spawns an output stream thread that reads audio from the ring buffer and writes it to the device.
pub fn spawn_stream(
    device: Arc<cpal::Device>,
    config: cpal::SupportedStreamConfig,
    mut cons: HeapCons<f32>,
    state: Arc<AtomicU8>,
    volume: Arc<AtomicU32>,
    ready_tx: Option<mpsc::SyncSender<Result<(), String>>>,
) {
    // Create output stream in a separate thread.
    // Spawn everything in a thread because Stream is !Send.
    let state_cb = state.clone();
    let state_kt = state.clone();
    std::thread::spawn(move || {
        let stream = match device.build_output_stream(
            config.into(),
            move |data: &mut [f32], _| {
                match PlaybackState::from(state_cb.load(Ordering::Relaxed)) {
                    PlaybackState::Paused | PlaybackState::Stopped => {
                        data.fill(0.0);
                        return;
                    }
                    PlaybackState::Playing => {}
                }

                let raw_vol = f32::from_bits(volume.load(Ordering::Relaxed));
                let gain = raw_vol * raw_vol;

                let read = cons.pop_slice(data);
                for sample in &mut data[..read] {
                    *sample *= gain;
                }
                if read < data.len() {
                    data[read..].fill(0.0);
                    if !cons.write_is_held() && cons.is_empty() {
                        state_cb.store(PlaybackState::Stopped as u8, Ordering::Relaxed);
                    }
                }
            },
            |e| {
                let msg = e.to_string();
                // Ignore 'Device disconnected' messages on linux
                if !msg.contains("Device disconnected") {
                    log::error!("{e}");
                }
            },
            None,
        ) {
            Ok(s) => s,
            Err(e) => {
                if let Some(tx) = ready_tx {
                    let _ = tx.send(Err(format!("Failed to build output stream: {e}")));
                }
                return;
            }
        };

        // Play stream
        if let Err(e) = stream.play() {
            if let Some(tx) = ready_tx {
                let _ = tx.send(Err(format!("Failed to play stream: {e}")));
            }
            return;
        }

        // Mark stream as successful
        if let Some(tx) = ready_tx {
            let _ = tx.send(Ok(()));
        }

        // Keep stream alive until stopped
        wait_until_stopped(&state_kt);
        drop(stream);
    });
}
