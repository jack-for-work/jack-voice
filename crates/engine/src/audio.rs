use std::collections::VecDeque;

pub const SAMPLE_RATE: u32 = 24_000;
pub const FRAME_SAMPLES: usize = 960;
const CEILING: f64 = 0.98;
const LOOK_AHEAD: usize = SAMPLE_RATE as usize * 5 / 1000;
const RELEASE_SAMPLES: f64 = SAMPLE_RATE as f64 * 0.075;

pub struct Limiter {
    pending: VecDeque<f32>,
    peaks: VecDeque<(usize, f32)>,
    next: usize,
    gain: f64,
    release_step: f64,
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            pending: VecDeque::with_capacity(LOOK_AHEAD + 1),
            peaks: VecDeque::with_capacity(LOOK_AHEAD + 1),
            next: 0,
            gain: 1.0,
            release_step: 0.0,
        }
    }
}

impl Limiter {
    pub fn process(&mut self, samples: &[f32]) -> Vec<i16> {
        let mut pcm = Vec::with_capacity(samples.len());
        for &sample in samples {
            let sample = if sample.is_finite() { sample } else { 0.0 };
            self.pending.push_back(sample);
            let magnitude = sample.abs();
            // The front is the strongest peak still in the look-ahead window.
            while self
                .peaks
                .back()
                .is_some_and(|&(_, previous)| previous < magnitude)
            {
                self.peaks.pop_back();
            }
            self.peaks.push_back((self.next, magnitude));
            self.next += 1;
            if self.pending.len() > LOOK_AHEAD {
                pcm.push(self.pop().expect("a sample is pending"));
            }
        }
        pcm
    }

    pub fn finish(&mut self) -> Vec<i16> {
        std::iter::from_fn(|| self.pop()).collect()
    }

    fn pop(&mut self) -> Option<i16> {
        let index = self.next - self.pending.len();
        let sample = f64::from(self.pending.pop_front()?);
        let &(peak_index, peak) = self.peaks.front().expect("pending samples have a peak");
        let target = (CEILING / f64::from(peak)).min(1.0);
        let previous_gain = self.gain;
        if target < self.gain {
            // Reach the target by the peak sample, starting up to 5 ms earlier.
            let remaining = (peak_index - index) as f64;
            self.gain = (remaining * self.gain + target) / (remaining + 1.0);
        } else {
            self.gain = (self.gain + self.release_step).min(target);
        }
        self.gain = self.gain.min(CEILING / sample.abs());
        if self.gain < previous_gain {
            self.release_step = (1.0 - self.gain) / RELEASE_SAMPLES;
        }
        if peak_index == index {
            self.peaks.pop_front();
        }
        let value = (sample * self.gain).clamp(-CEILING, CEILING);
        Some((value * f64::from(i16::MAX)).round() as i16)
    }
}

#[cfg(test)]
fn limit_to_pcm(samples: &[f32]) -> Vec<i16> {
    let mut limiter = Limiter::default();
    let mut pcm = limiter.process(samples);
    pcm.extend(limiter.finish());
    pcm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_peaks_without_flattening_the_waveform() {
        let pcm = limit_to_pcm(&[4.0, -4.0, 2.0, -0.1, 0.0, f32::NAN, f32::INFINITY]);
        assert_eq!(pcm[..2], [32112, -32112]);
        assert!((16056..16100).contains(&pcm[2]));
        assert!(pcm[3] < 0);
        assert_eq!(pcm[4..], [0, 0, 0]);
        assert_eq!(limit_to_pcm(&[0.5, -0.5]), [16384, -16384]);
        assert_eq!(limit_to_pcm(&[f32::MAX, -f32::MAX]), [32112, -32112]);
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn a_single_spike_does_not_attenuate_the_whole_chunk() {
        let mut samples = vec![0.5; SAMPLE_RATE as usize];
        let spike = samples.len() / 2;
        samples[spike] = 5.0;
        let pcm = limit_to_pcm(&samples);
        assert_eq!(pcm[0], 16384);
        assert_eq!(pcm[spike - 240], 16384);
        assert!(pcm[spike - 60] < 16384);
        assert!(pcm[spike].unsigned_abs() <= 32112);
        assert!(pcm[spike + 240] < 16384);
        assert!(pcm[spike + 1200] < 16384);
        assert_eq!(pcm[spike + 2400], 16384);
    }
}

#[cfg(test)]
#[test]
fn look_ahead_and_release_span_synthesis_chunks() {
    let mut samples = vec![0.5; 3000];
    samples[1000] = 5.0;
    let mut limiter = Limiter::default();
    let mut pcm = limiter.process(&samples[..1000]);
    assert_eq!(pcm.len(), 1000 - LOOK_AHEAD);
    pcm.extend(limiter.process(&samples[1000..1001]));
    pcm.extend(limiter.process(&samples[1001..]));
    pcm.extend(limiter.finish());
    assert_eq!(pcm, limit_to_pcm(&samples));
}
