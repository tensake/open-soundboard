//! DeepFilterNet3 real-time noise suppression for microphone audio.

use std::time::Duration;

use crate::audio::helpers::channels;
use crate::audio::helpers::resample::ChunkResampler;

const DELAY_FRAMES: usize = dfn3_rs::ALGORITHM_DELAY / dfn3_rs::FRAME_SIZE;
const ATTEN_LIMIT_DB: f32 = 100.0;
const MAX_GAIN: f32 = 4.0;

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let energy: f32 = samples.iter().map(|&s| s * s).sum();
    (energy / samples.len() as f32).sqrt()
}

pub struct Dfn3 {
    input_rate: u32,
    input_channels: usize,
    output_rate: u32,
    output_channels: usize,
    in_to_48k: Option<ChunkResampler>,
    df_to_out: Option<ChunkResampler>,
    denoiser: dfn3_rs::Denoiser,
    pending: Vec<f32>,
    enhanced: Vec<f32>,
    delay: [(f32, f32, f32); DELAY_FRAMES],
    delay_pos: usize,
    gain: f32,
}

impl Dfn3 {
    pub fn new(
        input_rate: u32,
        input_channels: usize,
        output_rate: u32,
        output_channels: usize,
        start_enabled: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let in_chunk = (input_rate as usize / 200).max(64);
        let in_to_48k = (input_rate != dfn3_rs::SAMPLE_RATE)
            .then(|| {
                ChunkResampler::with_chunk_size(
                    dfn3_rs::SAMPLE_RATE as f64 / input_rate as f64,
                    1.1,
                    1,
                    in_chunk,
                )
            })
            .transpose()?;
        let df_to_out = (output_rate != dfn3_rs::SAMPLE_RATE)
            .then(|| {
                ChunkResampler::with_chunk_size(
                    output_rate as f64 / dfn3_rs::SAMPLE_RATE as f64,
                    1.1,
                    1,
                    dfn3_rs::FRAME_SIZE,
                )
            })
            .transpose()?;

        let mut denoiser = dfn3_rs::Denoiser::new();
        denoiser.set_thresholds(-100.0, 100.0, 100.0);
        let warmup_in = [1e-4_f32; dfn3_rs::FRAME_SIZE];
        let mut warmup_out = [0.0_f32; dfn3_rs::FRAME_SIZE];
        for _ in 0..4 {
            denoiser.process(&warmup_in, &mut warmup_out);
        }
        denoiser.reset();
        denoiser.set_thresholds(-10.0, 30.0, 20.0);
        denoiser.set_attenuation_limit(ATTEN_LIMIT_DB);

        let mut this = Self {
            input_rate,
            input_channels,
            output_rate,
            output_channels,
            in_to_48k,
            df_to_out,
            denoiser,
            pending: Vec::with_capacity(dfn3_rs::FRAME_SIZE * 4),
            enhanced: Vec::with_capacity(dfn3_rs::FRAME_SIZE * 4),
            delay: [(0.0, -15.0, 1.0); DELAY_FRAMES],
            delay_pos: 0,
            gain: 1.0,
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
        self.pending.clear();
        self.denoiser.reset();
        if ramp_in {
            self.denoiser.set_attenuation_limit(0.0);
            self.denoiser
                .set_attenuation_limit_smooth(ATTEN_LIMIT_DB, Duration::from_millis(20));
        }
        if let Some(r) = &mut self.in_to_48k {
            r.reset();
        }
        if let Some(r) = &mut self.df_to_out {
            r.reset();
        }
        self.delay = [(0.0, -15.0, 1.0); DELAY_FRAMES];
        self.delay_pos = 0;
        self.gain = 1.0;
    }

    pub fn process(&mut self, raw: &[f32]) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
        let mut mono = channels::remix(raw, self.input_channels, 1);
        for s in &mut mono {
            if !s.is_finite() {
                *s = 0.0;
            }
        }

        if self.input_channels > 1 && !mono.is_empty() {
            let frames = raw.len() / self.input_channels;
            let mut max_ch_rms = 0.0_f32;
            for ch in 0..self.input_channels {
                let energy: f32 = raw
                    .iter()
                    .skip(ch)
                    .step_by(self.input_channels)
                    .map(|&s| if s.is_finite() { s * s } else { 0.0 })
                    .sum();
                max_ch_rms = max_ch_rms.max((energy / frames as f32).sqrt());
            }
            let mono_rms = rms(&mono);
            if mono_rms > 1e-4 {
                let scale = (max_ch_rms / mono_rms).clamp(1.0, self.input_channels as f32);
                if scale > 1.05 {
                    for s in &mut mono {
                        *s = (*s * scale).clamp(-1.0, 1.0);
                    }
                }
            }
        }

        if let Some(r) = &mut self.in_to_48k {
            let resampled = r.process(&mono, 1.0)?;
            self.pending.extend_from_slice(&resampled);
        } else {
            self.pending.extend_from_slice(&mono);
        }

        self.enhanced.clear();
        let mut consumed = 0;
        while self.pending.len() - consumed >= dfn3_rs::FRAME_SIZE {
            let mut frame = [0.0_f32; dfn3_rs::FRAME_SIZE];
            frame.copy_from_slice(&self.pending[consumed..consumed + dfn3_rs::FRAME_SIZE]);
            consumed += dfn3_rs::FRAME_SIZE;

            self.process_frame(&mut frame);
            self.enhanced.extend_from_slice(&frame);
        }
        if consumed > 0 {
            self.pending.drain(..consumed);
        }
        if self.enhanced.is_empty() {
            return Ok(Vec::new());
        }

        if let Some(r) = &mut self.df_to_out {
            let out = r.process(&self.enhanced, 1.0)?;
            if out.is_empty() {
                return Ok(Vec::new());
            }
            Ok(channels::remix(&out, 1, self.output_channels))
        } else {
            Ok(channels::remix(&self.enhanced, 1, self.output_channels))
        }
    }

    fn process_frame(&mut self, frame: &mut [f32; dfn3_rs::FRAME_SIZE]) {
        let raw_rms = rms(frame);

        let peak = frame.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
        if peak * self.gain > 0.85 {
            self.gain = (0.85 / peak).clamp(1.0, MAX_GAIN);
        }
        let in_gain = self.gain;
        for s in frame.iter_mut() {
            *s = (*s * in_gain).clamp(-1.0, 1.0);
        }

        let (delayed_raw_rms, delayed_lsnr, delayed_gain) = self.delay[self.delay_pos];
        let lsnr = self.denoiser.process_frame(frame);
        self.delay[self.delay_pos] = (raw_rms, lsnr, in_gain);
        self.delay_pos = (self.delay_pos + 1) % DELAY_FRAMES;

        for s in frame.iter_mut() {
            *s = if s.is_finite() {
                s.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }

        let out_rms = rms(frame);
        if delayed_lsnr > 0.0 && delayed_raw_rms > 0.002 && out_rms > 0.002 {
            let snr = 10.0_f32.powf(delayed_lsnr / 10.0);
            let target_rms = delayed_raw_rms * (snr / (1.0 + snr)).sqrt();
            let desired = (delayed_gain * (target_rms / out_rms)).clamp(1.0, MAX_GAIN);
            let alpha = if desired < self.gain { 0.15 } else { 0.05 };
            self.gain += alpha * (desired - self.gain);
        }
    }
}
