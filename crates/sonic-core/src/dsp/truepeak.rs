//! True peak: the highest level the waveform reaches between its samples,
//! estimated by oversampling as BS.1770-4 Annex 2 describes.
//!
//! A sample peak is only the largest stored value. The analog signal passes
//! through points in between, and can be higher there by 3 dB or more.

use super::level::to_dbfs;
use crate::domain::AudioFeature;

/// Version of the estimator. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "truepeak/1.0.0";

/// Points evaluated per input sample.
const OVERSAMPLING: usize = 4;
/// Input samples each interpolated point draws on.
const TAPS: usize = 24;

/// Interpolates between samples with a windowed sinc. The original samples are
/// one of the four phases, so the result is never below the sample peak.
#[derive(Debug, Clone)]
pub struct TruePeakMeter {
    phases: [[f32; TAPS]; OVERSAMPLING - 1],
    /// The last `TAPS` samples of each channel, written twice so that a
    /// contiguous window always exists.
    history: Vec<[f32; 2 * TAPS]>,
    cursor: usize,
    peak: f32,
    /// The most a filter can raise the largest sample in its window.
    most_gain: f32,
    /// Per channel, how many samples in a row were too small to matter.
    small: Vec<usize>,
}

impl TruePeakMeter {
    pub fn new(channels: usize) -> Self {
        let phases: [[f32; TAPS]; OVERSAMPLING - 1] =
            std::array::from_fn(|p| kernel((p + 1) as f64 / OVERSAMPLING as f64));
        let gains = phases.map(|p| p.iter().map(|h| h.abs()).sum::<f32>());
        Self {
            phases,
            // Rounded up a little, so that skipping never changes a result.
            most_gain: 1.001 * gains.iter().fold(1.0, |m, g| g.max(m)),
            small: vec![TAPS; channels.max(1)],
            history: vec![[0.0; 2 * TAPS]; channels.max(1)],
            cursor: 0,
            peak: 0.0,
        }
    }

    /// Feed interleaved samples.
    pub fn push(&mut self, interleaved: &[f32]) {
        for frame in interleaved.chunks_exact(self.history.len()) {
            let channels = self.history.iter_mut().zip(&mut self.small);
            for ((history, small), &x) in channels.zip(frame) {
                history[self.cursor] = x;
                history[self.cursor + TAPS] = x;
                *small = if x.abs() * self.most_gain <= self.peak {
                    *small + 1
                } else {
                    0
                };
                if *small >= TAPS {
                    continue;
                }
                let window = &history[self.cursor + 1..=self.cursor + TAPS];
                let mut peak = self.peak.max(x.abs());
                for phase in &self.phases {
                    let y = dot(phase, window);
                    peak = peak.max(y.abs());
                }
                self.peak = peak;
            }
            self.cursor = (self.cursor + 1) % TAPS;
        }
    }

    /// Highest absolute level so far, as a linear amplitude.
    pub fn peak(&mut self) -> f64 {
        // Let the last samples pass through the middle of the filter.
        let silence = vec![0.0; TAPS * self.history.len()];
        self.push(&silence);
        f64::from(self.peak)
    }

    /// The true peak of everything pushed so far.
    pub fn feature(&mut self) -> AudioFeature {
        const KEY: &str = "true_peak_dbtp";
        let unit = Some("dBTP");
        match to_dbfs(self.peak()) {
            Some(db) => AudioFeature::scalar(KEY, db, unit, ALGORITHM_VERSION),
            None => AudioFeature::unavailable(KEY, unit, ALGORITHM_VERSION, "digital_silence"),
        }
    }
}

/// Sum of products, added up in eight lanes so that it can be vectorized.
fn dot(a: &[f32; TAPS], b: &[f32]) -> f32 {
    let mut lanes = [0.0f32; 8];
    let (a, b) = (a.as_chunks::<8>().0, b.as_chunks::<8>().0);
    for (a, b) in a.iter().zip(b) {
        for ((lane, a), b) in lanes.iter_mut().zip(a).zip(b) {
            *lane += a * b;
        }
    }
    lanes.iter().sum()
}

/// Coefficients for the point a fraction `at` of a sample after the middle.
#[allow(clippy::cast_possible_truncation)]
fn kernel(at: f64) -> [f32; TAPS] {
    let half = TAPS as f64 / 2.0;
    let raw: [f64; TAPS] = std::array::from_fn(|i| {
        let x = i as f64 - (half - 1.0) - at;
        let sinc = if x == 0.0 {
            1.0
        } else {
            (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
        };
        // Blackman taper, zero at the ends of the support.
        let w = std::f64::consts::PI * x / half;
        sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())
    });
    let sum: f64 = raw.iter().sum();
    raw.map(|h| (h / sum) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(cycles_per_sample: f64, phase: f64) -> Vec<f32> {
        (0..4_800)
            .map(|i| {
                // Faded in and out, so only the steady part can peak.
                let n = f64::from(i);
                let edge = (n / 480.0).min((4_799.0 - n) / 480.0).min(1.0);
                #[allow(clippy::cast_possible_truncation)]
                let x =
                    ((std::f64::consts::TAU * cycles_per_sample * n + phase).sin() * edge) as f32;
                x
            })
            .collect()
    }

    fn db(signal: &[f32], channels: usize) -> f64 {
        let mut m = TruePeakMeter::new(channels);
        for part in signal.chunks(channels * 101) {
            m.push(part);
        }
        20.0 * m.peak().log10()
    }

    #[test]
    fn a_tone_that_misses_its_crests_is_read_in_full() {
        // At a quarter of the rate and 45°, every sample is 3 dB below the crest.
        let s = tone(0.25, std::f64::consts::FRAC_PI_4);
        let sample_peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((20.0 * f64::from(sample_peak).log10() + 3.01).abs() < 0.01);
        assert!(db(&s, 1).abs() < 0.1, "{}", db(&s, 1));
    }

    #[test]
    fn stays_within_the_tolerance_of_the_standard() {
        // EBU Tech 3341 allows +0.2 / −0.4 dB.
        for f in [0.01, 0.083, 1.0 / 6.0, 0.21, 0.25] {
            for phase in [0.0, 0.4, 1.1, 2.3] {
                let read = db(&tone(f, phase), 1);
                assert!((-0.4..0.2).contains(&read), "{f} at {phase}: {read}");
            }
        }
    }

    /// Leaving out stretches that cannot hold the peak must not lose it.
    #[test]
    fn skipping_quiet_stretches_changes_nothing() {
        let mut state = 1u32;
        for loud in [0.2f32, 0.5, 0.9] {
            let s: Vec<f32> = (0..20_000)
                .map(|i| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let x = (state >> 16) as f32 / 32_768.0 - 1.0;
                    x * if i / 700 % 5 == 0 { loud } else { 0.3 }
                })
                .collect();
            let mut m = TruePeakMeter::new(1);
            m.push(&s);
            let mut every = m.clone();
            every.peak = 0.0;
            every.most_gain = f32::INFINITY;
            every.push(&s);
            assert_eq!(m.peak(), every.peak());
        }
    }

    #[test]
    fn the_loudest_channel_counts_and_the_last_sample_is_not_lost() {
        let mut m = TruePeakMeter::new(2);
        m.push(&[0.0, 0.0, 0.1, -0.8]);
        assert!((m.peak() - 0.8).abs() < 0.02);
        assert!(TruePeakMeter::new(1).peak() < 1e-12);
    }
}
