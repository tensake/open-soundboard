//! Pitch shifting configuration and per-channel shifter.

use crate::audio::helpers::channels;
use pitch_shift::{Shifter, TOTAL_F32};
use std::convert::TryInto;

const CHUNK_SIZE: usize = 128;

type PitchState = Box<[f32; TOTAL_F32]>;

fn shifter() -> Result<PitchState, Box<dyn std::error::Error>> {
    let state_vec = vec![0.0; TOTAL_F32];
    state_vec
        .try_into()
        .map_err(|_| "Failed to convert state_vec to box".into())
}

pub struct PitchShifter {
    shifters: Vec<Shifter<PitchState>>,
    leftover: Vec<Vec<f32>>,
    channels: usize,
    sample_rate: f32,
}

impl PitchShifter {
    pub fn new(channels: usize, sample_rate: u32) -> Result<Self, Box<dyn std::error::Error>> {
        let shifters = (0..channels)
            .map(|_| shifter().map(Shifter::new))
            .collect::<Result<_, _>>()?;

        Ok(Self {
            shifters,
            leftover: vec![Vec::new(); channels],
            channels,
            sample_rate: sample_rate as f32,
        })
    }

    pub fn process(&mut self, chunk: Vec<f32>, semitones: f32) -> Vec<f32> {
        if semitones.abs() < 0.01 {
            return chunk;
        }

        let channel_bufs = channels::deinterleave(&chunk, self.channels);
        let mut shifted_channels: Vec<Vec<f32>> = vec![Vec::new(); self.channels];

        for (ch, buf) in channel_bufs.iter().enumerate() {
            let leftover = &mut self.leftover[ch];
            leftover.extend_from_slice(buf);

            let mut offset = 0;
            while leftover.len() - offset >= CHUNK_SIZE {
                let input = &leftover[offset..offset + CHUNK_SIZE];
                let shifted =
                    self.shifters[ch].shift(input, semitones, CHUNK_SIZE, self.sample_rate);
                shifted_channels[ch].extend_from_slice(shifted);
                offset += CHUNK_SIZE;
            }

            if offset > 0 {
                leftover.drain(..offset);
            }
        }

        channels::interleave(&shifted_channels)
    }
}
