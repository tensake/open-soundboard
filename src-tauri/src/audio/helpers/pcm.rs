//! Audio file probing and packet decoding helpers.

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Converts little-endian `f32` PCM bytes into samples.
pub fn bytes_le_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

/// Parameters extracted from an audio file.
pub struct AudioFileParams {
    pub format: Box<dyn FormatReader>,
    pub decoder: Box<dyn AudioDecoder>,
    pub track_id: u32,
    pub rate: u32,
    pub channels: usize,
    pub num_frames: Option<u64>,
    byte_buf: Vec<u8>,
}

impl AudioFileParams {
    /// Decodes the next packet for the default audio track into interleaved `f32` samples.
    pub fn next_f32_chunk(&mut self) -> Result<Option<Vec<f32>>, Box<dyn std::error::Error>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(None),
                Err(e) => return Err(format!("Packet read error: {e}").into()),
            };
            if packet.track_id != self.track_id {
                continue;
            }

            let decoded = match self.decoder.decode(&packet) {
                Ok(d) => d,
                Err(e) => {
                    log::warn!("Audio decode error: {e}");
                    continue;
                }
            };

            let byte_len = decoded.frames() * decoded.spec().channels().count() * 4;
            self.byte_buf.resize(byte_len, 0);
            decoded.copy_bytes_interleaved_as::<f32, _>(&mut self.byte_buf);
            return Ok(Some(bytes_le_to_f32(&self.byte_buf)));
        }
    }
}

/// Opens and probes an audio file.
pub fn probe_audio_file(path: &str) -> Result<AudioFileParams, Box<dyn std::error::Error>> {
    let file =
        std::fs::File::open(path).map_err(|e| format!("Cannot open audio file: {path}: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
    {
        hint.with_extension(ext);
    }

    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| format!("Unsupported audio format: {path}: {e}"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("No default track found")?;
    let codec_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("No audio codec parameters")?;
    let rate = codec_params
        .sample_rate
        .ok_or("Sample rate not found in audio file")?;
    let channels = codec_params
        .channels
        .clone()
        .ok_or("Channel count not found in audio file")?
        .count();
    let decoder = symphonia::default::get_codecs()
        .make_audio_decoder(codec_params, &AudioDecoderOptions::default())
        .map_err(|e| format!("Failed to create decoder: {path}: {e}"))?;
    let track_id = track.id;
    let num_frames = track.num_frames;

    Ok(AudioFileParams {
        format,
        decoder,
        track_id,
        rate,
        channels,
        num_frames,
        byte_buf: Vec::new(),
    })
}
