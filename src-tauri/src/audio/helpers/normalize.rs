//! Get normalization gain from an audio file.

use ebur128::{EbuR128, Mode};

use crate::audio::helpers::pcm;

/// Calculates the normalization gain from the audio file.
///
/// Fully decodes the file to measure loudness and uses the EBU R128 algorithm to calculate gain.
/// This is expensive, so always call from a spawned thread.
pub fn calculate_gain(path: &str) -> Result<f32, Box<dyn std::error::Error>> {
    let mut audio_params = pcm::probe_audio_file(path)?;

    let mut analyzer = EbuR128::new(audio_params.channels as u32, audio_params.rate, Mode::I)?;

    log::debug!("Starting decoding to normalize: {path}");
    while let Some(samples) = audio_params.next_f32_chunk()? {
        analyzer.add_frames_f32(&samples)?;
    }

    let measured_lufs = analyzer.loudness_global()?;

    // Return 1.0 for silent files
    if !measured_lufs.is_finite() {
        return Ok(1.0);
    }

    // Use Spotify's normalization which is -14 LUFS
    let gain_db = -14.0 - measured_lufs;
    let gain_linear = 10f64.powf(gain_db / 20.0);

    Ok(gain_linear as f32)
}
