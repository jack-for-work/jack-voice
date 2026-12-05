pub const SAMPLE_RATE: u32 = 24_000;
pub const FRAME_SAMPLES: usize = 960;
const CEILING: f32 = 0.98;

pub fn limit_to_pcm(samples: &[f32]) -> Vec<i16> {
    let peak = samples
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .map(f32::abs)
        .fold(CEILING, f32::max);
    let gain = CEILING / peak;
    samples
        .iter()
        .map(|&sample| {
            let value = if sample.is_finite() {
                sample * gain
            } else {
                0.0
            };
            (value.clamp(-CEILING, CEILING) * f32::from(i16::MAX)).round() as i16
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_peaks_without_flattening_the_waveform() {
        let pcm = limit_to_pcm(&[4.0, -4.0, 2.0, -0.1, 0.0, f32::NAN, f32::INFINITY]);
        assert_eq!(pcm[..3], [32112, -32112, 16056]);
        assert!(pcm[3] < 0);
        assert_eq!(pcm[4..], [0, 0, 0]);
        assert_eq!(limit_to_pcm(&[0.5, -0.5]), [16384, -16384]);
        assert_eq!(limit_to_pcm(&[f32::MAX, -f32::MAX]), [32112, -32112]);
    }
}
