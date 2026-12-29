//! Helpers for remixing, splitting, and interleaving audio channels.

/// Remixes interleaved audio from `in_ch` channels to `out_ch` channels.
pub fn remix(input: &[f32], in_ch: usize, out_ch: usize) -> Vec<f32> {
    if in_ch == out_ch {
        return input.to_vec();
    }

    match (in_ch, out_ch) {
        (2, 1) => input
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| (c[0] + c[1]) * 0.5)
            .collect(),
        (1, 2) => input.iter().flat_map(|&s| [s, s]).collect(),
        (_, 1) => {
            let scale = 1.0 / in_ch as f32;
            input
                .chunks_exact(in_ch)
                .map(|frame| frame.iter().sum::<f32>() * scale)
                .collect()
        }
        (1, _) => input
            .iter()
            .flat_map(|&s| std::iter::repeat_n(s, out_ch))
            .collect(),
        _ => {
            let frames = input.len() / in_ch;
            let copy_ch = in_ch.min(out_ch);
            let mut out = vec![0.0f32; frames * out_ch];
            for frame in 0..frames {
                let src = &input[frame * in_ch..frame * in_ch + copy_ch];
                let dst = &mut out[frame * out_ch..frame * out_ch + copy_ch];
                dst.copy_from_slice(src);
            }
            out
        }
    }
}

/// Splits interleaved audio into per-channel buffers.
pub fn deinterleave(input: &[f32], channels: usize) -> Vec<Vec<f32>> {
    (0..channels)
        .map(|c| input.iter().skip(c).step_by(channels).copied().collect())
        .collect()
}

/// Interleaves per-channel buffers back into a single buffer.
pub fn interleave(channels: &[Vec<f32>]) -> Vec<f32> {
    let out_frames = channels.iter().map(Vec::len).min().unwrap_or(0);
    if out_frames == 0 {
        return Vec::new();
    }

    let ch_count = channels.len();
    let mut out = vec![0.0f32; out_frames * ch_count];
    for frame in 0..out_frames {
        for (ch, buf) in channels.iter().enumerate() {
            out[frame * ch_count + ch] = buf[frame];
        }
    }
    out
}
