//! DeepFilterNet3 real-time noise suppression for microphone audio.

use std::time::Duration;

use crate::audio::helpers::channels;
use crate::audio::helpers::resample::ChunkResampler;

const ATTEN_LIMIT_DB: f32 = 100.0;
const MIN_DB_THRESH: f32 = -15.0;
const MAX_DB_ERB_THRESH: f32 = 30.0;
const MAX_DB_DF_THRESH: f32 = 20.0;
const HIGHPASS_CUTOFF_HZ: f64 = 80.0;

struct HighPass {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl HighPass {
    fn new(cutoff_hz: f64, sample_rate: f64) -> Self {
        let omega = 2.0 * std::f64::consts::PI * cutoff_hz / sample_rate;
        let (sin_w, cos_w) = omega.sin_cos();
        let alpha = sin_w / std::f64::consts::SQRT_2; // Q = 1 / sqrt(2)
        let a0 = 1.0 + alpha;
        let half = (1.0 + cos_w) * 0.5;
        Self {
            b0: half / a0,
            b1: -(1.0 + cos_w) / a0,
            b2: half / a0,
            a1: (-2.0 * cos_w) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    fn process_sample(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        if self.z1.abs() < 1e-15 {
            self.z1 = 0.0;
        }
        if self.z2.abs() < 1e-15 {
            self.z2 = 0.0;
        }
        y as f32
    }
}

struct ChannelState {
    denoiser: dfn3_rs::Denoiser,
    hpf: HighPass,
    pending: Vec<f32>,
    enhanced: Vec<f32>,
}

impl ChannelState {
    fn new() -> Self {
        let mut denoiser = dfn3_rs::Denoiser::new();
        denoiser.set_thresholds(-100.0, 100.0, 100.0);
        let warmup_in = [1e-4_f32; dfn3_rs::FRAME_SIZE];
        let mut warmup_out = [0.0_f32; dfn3_rs::FRAME_SIZE];
        for _ in 0..4 {
            denoiser.process(&warmup_in, &mut warmup_out);
        }
        denoiser.reset();
        denoiser.set_thresholds(MIN_DB_THRESH, MAX_DB_ERB_THRESH, MAX_DB_DF_THRESH);
        denoiser.set_attenuation_limit(ATTEN_LIMIT_DB);

        Self {
            denoiser,
            hpf: HighPass::new(HIGHPASS_CUTOFF_HZ, dfn3_rs::SAMPLE_RATE as f64),
            pending: Vec::with_capacity(dfn3_rs::FRAME_SIZE * 4),
            enhanced: Vec::with_capacity(dfn3_rs::FRAME_SIZE * 4),
        }
    }

    fn reset(&mut self, ramp_in: bool) {
        self.pending.clear();
        self.enhanced.clear();
        self.hpf.reset();
        self.denoiser.reset();
        if ramp_in {
            self.denoiser.set_attenuation_limit(0.0);
            self.denoiser
                .set_attenuation_limit_smooth(ATTEN_LIMIT_DB, Duration::from_millis(20));
        }
    }

    fn process_pending(&mut self) {
        self.enhanced.clear();
        let mut consumed = 0;
        while self.pending.len() - consumed >= dfn3_rs::FRAME_SIZE {
            let mut frame = [0.0_f32; dfn3_rs::FRAME_SIZE];
            frame.copy_from_slice(&self.pending[consumed..consumed + dfn3_rs::FRAME_SIZE]);
            consumed += dfn3_rs::FRAME_SIZE;

            for s in &mut frame {
                *s = self.hpf.process_sample(*s);
            }
            self.denoiser.process_frame(&mut frame);
            for s in &mut frame {
                *s = if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                };
            }
            self.enhanced.extend_from_slice(&frame);
        }
        if consumed > 0 {
            self.pending.drain(..consumed);
        }
    }
}

pub struct Dfn3 {
    input_rate: u32,
    input_channels: usize,
    output_rate: u32,
    output_channels: usize,
    process_channels: usize,
    in_to_48k: Option<ChunkResampler>,
    df_to_out: Option<ChunkResampler>,
    channels: Vec<ChannelState>,
}

impl Dfn3 {
    pub fn new(
        input_rate: u32,
        input_channels: usize,
        output_rate: u32,
        output_channels: usize,
        start_enabled: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let process_channels = input_channels.min(output_channels).max(1);
        let in_chunk = (input_rate as usize / 200).max(64);
        let in_to_48k = (input_rate != dfn3_rs::SAMPLE_RATE)
            .then(|| {
                ChunkResampler::with_chunk_size(
                    dfn3_rs::SAMPLE_RATE as f64 / input_rate as f64,
                    1.1,
                    process_channels,
                    in_chunk,
                )
            })
            .transpose()?;
        let df_to_out = (output_rate != dfn3_rs::SAMPLE_RATE)
            .then(|| {
                ChunkResampler::with_chunk_size(
                    output_rate as f64 / dfn3_rs::SAMPLE_RATE as f64,
                    1.1,
                    process_channels,
                    dfn3_rs::FRAME_SIZE,
                )
            })
            .transpose()?;

        let channels = (0..process_channels).map(|_| ChannelState::new()).collect();

        let mut this = Self {
            input_rate,
            input_channels,
            output_rate,
            output_channels,
            process_channels,
            in_to_48k,
            df_to_out,
            channels,
        };
        if start_enabled {
            this.reset(true);
        }
        Ok(this)
    }

    pub fn needs_resampling(&self) -> bool {
        self.input_rate != dfn3_rs::SAMPLE_RATE || self.output_rate != dfn3_rs::SAMPLE_RATE
    }

    pub fn reset(&mut self, ramp_in: bool) {
        for ch in &mut self.channels {
            ch.reset(ramp_in);
        }
        if let Some(r) = &mut self.in_to_48k {
            r.reset();
        }
        if let Some(r) = &mut self.df_to_out {
            r.reset();
        }
    }

    pub fn process(&mut self, raw: &[f32]) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
        let mut prepared = if self.input_channels == self.process_channels {
            raw.to_vec()
        } else {
            channels::remix(raw, self.input_channels, self.process_channels)
        };
        for s in &mut prepared {
            if !s.is_finite() {
                *s = 0.0;
            }
        }

        if let Some(r) = &mut self.in_to_48k {
            prepared = r.process(&prepared, 1.0)?;
            if prepared.is_empty() {
                return Ok(Vec::new());
            }
        }

        let enhanced = if self.process_channels == 1 {
            let ch = &mut self.channels[0];
            ch.pending.extend_from_slice(&prepared);
            ch.process_pending();
            if ch.enhanced.is_empty() {
                return Ok(Vec::new());
            }
            ch.enhanced.clone()
        } else {
            let frames = prepared.len() / self.process_channels;
            for (c, ch) in self.channels.iter_mut().enumerate() {
                ch.pending.reserve(frames);
                for frame in prepared.chunks_exact(self.process_channels) {
                    ch.pending.push(frame[c]);
                }
                ch.process_pending();
            }
            let out_frames = self
                .channels
                .iter()
                .map(|ch| ch.enhanced.len())
                .min()
                .unwrap_or(0);
            if out_frames == 0 {
                return Ok(Vec::new());
            }
            let mut interleaved = vec![0.0_f32; out_frames * self.process_channels];
            for (frame, dst) in interleaved
                .chunks_exact_mut(self.process_channels)
                .enumerate()
            {
                for (c, ch) in self.channels.iter().enumerate() {
                    dst[c] = ch.enhanced[frame];
                }
            }
            interleaved
        };

        let out = if let Some(r) = &mut self.df_to_out {
            let resampled = r.process(&enhanced, 1.0)?;
            if resampled.is_empty() {
                return Ok(Vec::new());
            }
            resampled
        } else {
            enhanced
        };

        if self.process_channels == self.output_channels {
            Ok(out)
        } else {
            Ok(channels::remix(
                &out,
                self.process_channels,
                self.output_channels,
            ))
        }
    }
}
