//! Audio resampling configuration and chunk resampler.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Adjustable, Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters,
    SincInterpolationType, WindowFunction, calculate_cutoff,
};

pub struct ChunkResampler {
    resampler: Async<f32>,
    leftover: Vec<f32>,
    input_buf: Vec<f32>,
    output_buf: Vec<f32>,
    channels: usize,
    base_ratio: f64,
}

impl ChunkResampler {
    pub fn new(
        base_ratio: f64,
        max_ratio: f64,
        channels: usize,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::with_chunk_size(base_ratio, max_ratio, channels, 1024)
    }

    pub fn with_chunk_size(
        base_ratio: f64,
        max_ratio: f64,
        channels: usize,
        chunk_size: usize,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let params = SincInterpolationParameters {
            sinc_len: 64,
            f_cutoff: Some(calculate_cutoff::<f32>(64, WindowFunction::Blackman2)),
            interpolation: SincInterpolationType::Linear,
            oversampling_factor: 128,
            window: WindowFunction::Blackman2,
        };
        let resampler = Async::<f32>::new_sinc(
            base_ratio,
            max_ratio,
            &params,
            chunk_size.max(16),
            channels,
            FixedAsync::Input,
        )
        .map_err(|e| format!("Failed to create resampler: {e}"))?;

        Ok(Self {
            resampler,
            leftover: Vec::new(),
            input_buf: Vec::new(),
            output_buf: Vec::new(),
            channels,
            base_ratio,
        })
    }

    pub fn reset(&mut self) {
        self.resampler.reset();
        self.leftover.clear();
    }

    /// Resamples a chunk of audio data using the configured resampler.
    pub fn process(
        &mut self,
        chunk: &[f32],
        speed: f64,
    ) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
        self.leftover.extend_from_slice(chunk);

        self.resampler
            .set_resample_ratio(self.base_ratio * (1.0 / speed.max(0.01)), false)
            .map_err(|e| format!("Failed to set resample ratio: {e}"))?;

        let needed_frames = self.resampler.input_frames_next();
        let needed_samples = needed_frames * self.channels;
        let capacity = self.resampler.output_frames_max();
        let out_capacity_samples = capacity * self.channels;

        let mut out = Vec::new();
        let mut offset = 0;

        while self.leftover.len() - offset >= needed_samples {
            self.input_buf.clear();
            self.input_buf
                .extend_from_slice(&self.leftover[offset..offset + needed_samples]);
            self.output_buf.resize(out_capacity_samples, 0.0);

            let input_slice = InterleavedSlice::new(&self.input_buf, self.channels, needed_frames)
                .map_err(|e| format!("Failed to create interleaved input slice: {e:?}"))?;
            let mut output_slice = InterleavedSlice::new_mut(
                &mut self.output_buf[..out_capacity_samples],
                self.channels,
                capacity,
            )
            .map_err(|e| format!("Failed to create interleaved output slice: {e:?}"))?;
            let idx = Indexing {
                input_offset: 0,
                output_offset: 0,
                active_channels_mask: None,
                partial_len: None,
            };

            let (_, produced_frames) = self
                .resampler
                .process_into_buffer(&input_slice, &mut output_slice, Some(&idx))
                .map_err(|e| format!("Resample failed: {e}"))?;

            out.extend_from_slice(&self.output_buf[..produced_frames * self.channels]);
            offset += needed_samples;
        }

        if offset > 0 {
            self.leftover.drain(..offset);
        }

        Ok(out)
    }
}
