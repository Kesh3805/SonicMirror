//! Roughness in asper, after Daniel and Weber (1997).
//!
//! Sound whose level flutters 20 to 300 times a second is heard as rough: two
//! close partials beating, distortion, a rolled *r*. The model splits the
//! spectrum into 47 overlapping critical bands, measures how deeply the
//! envelope of each flutters at those rates, and adds up the bands, weighted
//! down where neighbouring bands do not flutter together.
//!
//! Tables follow the `MoSQITo` implementation (Apache-2.0). This one works on
//! the 22,050 Hz mono signal, in frames half as dense as they are long, and
//! assumes the playback level of [`super::zwicker`].

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

use super::zwicker::{CONDITIONS, FULL_SCALE_SINE_DB};
use crate::domain::AudioFeature;

/// Version of the analyzer. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "roughness/1.0.0";

/// Samples per frame: 0.19 s at 22,050 Hz, close to the 0.2 s of the model.
pub const FRAME: usize = 4096;
/// Samples from one frame to the next. Roughness is averaged over the whole
/// recording, so every other stretch is enough.
pub const HOP: usize = 2 * FRAME;

const CHANNELS: usize = 47;
/// Lower slope of the excitation, in dB per Bark.
const LOWER_SLOPE: f64 = -27.0;
/// Makes a 1 kHz tone at 60 dB, fully modulated at 70 Hz, one asper.
const CALIBRATION: f64 = 0.25;

type Table = [(f64, f64)];

/// Critical-band rate over frequency, every half Bark.
#[rustfmt::skip]
const HZ_AT_HALF_BARK: [f64; 50] = [
    0.0, 50.0, 100.0, 150.0, 200.0, 250.0, 300.0, 350.0, 400.0, 450.0,
    510.0, 570.0, 630.0, 700.0, 770.0, 840.0, 920.0, 1000.0, 1080.0, 1170.0,
    1270.0, 1370.0, 1480.0, 1600.0, 1720.0, 1850.0, 2000.0, 2150.0, 2320.0, 2500.0,
    2700.0, 2900.0, 3150.0, 3400.0, 3700.0, 4000.0, 4400.0, 4800.0, 5300.0, 5800.0,
    6400.0, 7000.0, 7700.0, 8500.0, 9500.0, 10500.0, 12000.0, 13500.0, 15500.0, 20000.0,
];
/// Transmission to the inner ear, dB over Bark.
#[rustfmt::skip]
const EAR: &Table = &[
    (0.0, 0.0), (10.0, 0.0), (12.0, 1.15), (13.0, 2.31), (14.0, 3.85), (15.0, 5.62),
    (16.0, 6.92), (16.5, 7.38), (17.0, 6.92), (18.0, 4.23), (18.5, 2.31), (19.0, 0.0),
    (20.0, -1.43), (21.0, -2.59), (21.5, -3.57), (22.0, -5.19), (22.5, -7.41), (23.0, -11.3),
    (23.5, -20.0), (24.0, -40.0), (25.0, -130.0),
];
/// Threshold in quiet, dB SPL over Bark.
#[rustfmt::skip]
const THRESHOLD: &Table = &[
    (0.0, 130.0), (0.01, 70.0), (0.17, 60.0), (0.8, 30.0), (1.0, 25.0), (1.5, 20.0),
    (2.0, 15.0), (3.3, 10.0), (4.0, 8.1), (5.0, 6.3), (6.0, 5.0), (8.0, 3.5), (10.0, 2.5),
    (12.0, 1.7), (13.3, 0.0), (15.0, -2.5), (16.0, -4.0), (17.0, -3.7), (18.0, -1.5),
    (19.0, 1.4), (20.0, 3.8), (21.0, 5.0), (22.0, 7.5), (23.0, 15.0), (24.0, 48.0),
    (24.5, 60.0), (25.0, 130.0),
];
/// Weight of each critical band, from 0 to 24 Bark (Aures).
#[rustfmt::skip]
const BAND_WEIGHT: [f64; 25] = [
    0.15, 0.26, 0.38, 0.47, 0.54, 0.65, 0.76, 0.83, 0.90, 0.98, 0.98, 0.90, 0.80,
    0.70, 0.62, 0.54, 0.49, 0.43, 0.39, 0.35, 0.30, 0.30, 0.30, 0.30, 0.30,
];
/// How much a flutter counts by its rate in Hz, per region of the Bark scale.
#[rustfmt::skip]
const H2: &Table = &[
    (0.0, 0.0), (17.0, 0.8), (23.0, 0.95), (25.0, 0.975), (32.0, 1.0), (37.0, 0.975),
    (48.0, 0.9), (67.0, 0.8), (90.0, 0.7), (114.0, 0.6), (171.0, 0.4), (206.0, 0.3),
    (247.0, 0.2), (294.0, 0.1), (358.0, 0.0),
];
#[rustfmt::skip]
const H5: &Table = &[
    (0.0, 0.0), (32.0, 0.8), (43.0, 0.95), (56.0, 1.0), (69.0, 0.975), (92.0, 0.9),
    (120.0, 0.8), (142.0, 0.7), (165.0, 0.6), (231.0, 0.4), (277.0, 0.3), (331.0, 0.2),
    (397.0, 0.1), (502.0, 0.0),
];
#[rustfmt::skip]
const H16: &Table = &[
    (0.0, 0.0), (23.5, 0.4), (34.0, 0.6), (47.0, 0.8), (56.0, 0.9), (63.0, 0.95),
    (79.0, 1.0), (100.0, 0.975), (115.0, 0.95), (135.0, 0.9), (159.0, 0.85), (172.0, 0.8),
    (194.0, 0.7), (215.0, 0.6), (244.0, 0.5), (290.0, 0.4), (348.0, 0.3), (415.0, 0.2),
    (500.0, 0.1), (645.0, 0.0),
];
#[rustfmt::skip]
const H21: &Table = &[
    (0.0, 0.0), (19.0, 0.4), (44.0, 0.8), (52.5, 0.9), (58.0, 0.95), (75.0, 1.0),
    (101.5, 0.95), (114.5, 0.9), (132.5, 0.85), (143.5, 0.8), (165.5, 0.7), (197.5, 0.6),
    (241.0, 0.5), (290.0, 0.4), (348.0, 0.3), (415.0, 0.2), (500.0, 0.1), (645.0, 0.0),
];
#[rustfmt::skip]
const H42: &Table = &[
    (0.0, 0.0), (15.0, 0.4), (41.0, 0.8), (49.0, 0.9), (53.0, 0.965), (64.0, 0.99),
    (71.0, 1.0), (88.0, 0.95), (94.0, 0.9), (106.0, 0.85), (115.0, 0.8), (137.0, 0.7),
    (180.0, 0.6), (238.0, 0.5), (290.0, 0.4), (348.0, 0.3), (415.0, 0.2), (500.0, 0.1),
    (645.0, 0.0),
];
/// Flutter faster than this is not followed.
const FASTEST_HZ: f64 = 502.0;

fn interpolate(table: &Table, x: f64) -> f64 {
    let i = table.partition_point(|p| p.0 <= x);
    match (i.checked_sub(1).map(|j| table[j]), table.get(i)) {
        (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0),
        (Some(a), None) => a.1,
        (None, _) => table[0].1,
    }
}

fn to_bark(hz: f64) -> f64 {
    let i = HZ_AT_HALF_BARK.partition_point(|x| *x <= hz).clamp(1, 49);
    let (a, b) = (HZ_AT_HALF_BARK[i - 1], HZ_AT_HALF_BARK[i]);
    let steps = (i - 1) as f64 + ((hz - a) / (b - a)).min(1.0);
    steps / 2.0
}

/// Centre of a channel in Bark.
fn centre(channel: usize) -> f64 {
    (channel + 1) as f64 / 2.0
}

fn weighting(channel: usize) -> &'static Table {
    match channel {
        0..=3 => H2,
        4..=14 => H5,
        15..=19 => H16,
        20..=40 => H21,
        _ => H42,
    }
}

fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// What does not change from frame to frame about one bin.
#[derive(Debug, Clone, Copy)]
struct Bin {
    /// Transmission of the ear, as a factor.
    ear: f32,
    threshold_db: f64,
    bark: f64,
    /// The channel centred at or just below the bin; −1 below the first.
    below: isize,
    /// The channel centred at or just above it.
    above: isize,
    /// How far a sound here has fallen at the centre of `below`.
    lower: f64,
    /// Constant part of the upper slope, in dB per Bark.
    slope: f64,
}

/// Streaming roughness of a mono signal at one fixed rate.
pub struct RoughnessMeter {
    fft: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    bins: Vec<Bin>,
    /// Fall of a sound from one channel to the next one down.
    lower_step: f64,
    /// Lowest audible amplitude in each channel.
    faintest: [f64; CHANNELS],
    /// Per channel, the weight of each envelope bin.
    flutter: Vec<Vec<f32>>,
    pending: Vec<f32>,
    skip: usize,
    scratch: Vec<Complex32>,
    work: Vec<Complex32>,
    excitation: Vec<Vec<Complex32>>,
    frames: u64,
    audible: u64,
    sounding: bool,
    sum: f64,
}

impl std::fmt::Debug for RoughnessMeter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoughnessMeter")
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl RoughnessMeter {
    #[allow(clippy::cast_possible_truncation)]
    pub fn new(sample_rate: u32) -> Self {
        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(FRAME);
        let inverse = planner.plan_fft_inverse(FRAME);
        let bin_hz = f64::from(sample_rate) / FRAME as f64;
        let turn = std::f64::consts::TAU / FRAME as f64;
        let blackman: Vec<f64> = (0..FRAME)
            .map(|i| {
                let x = turn * i as f64;
                0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos()
            })
            .collect();
        // So that the peak of a sine reads its RMS amplitude.
        let sum: f64 = blackman.iter().sum::<f64>() / std::f64::consts::SQRT_2;
        let bins = (0..FRAME / 2)
            .map(|k| {
                let hz = k as f64 * bin_hz;
                let bark = to_bark(hz);
                let below = (2.0 * bark).floor() as isize - 1;
                Bin {
                    ear: amplitude(interpolate(EAR, bark)) as f32,
                    threshold_db: interpolate(THRESHOLD, bark),
                    bark,
                    below,
                    lower: amplitude(LOWER_SLOPE * (bark - (below + 1) as f64 / 2.0)),
                    above: (2.0 * bark).ceil() as isize - 1,
                    slope: -24.0 - 230.0 / hz.max(1.0),
                }
            })
            .collect();
        let fastest = (0..FRAME / 2).take_while(|k| *k as f64 * bin_hz <= FASTEST_HZ);
        let rates: Vec<f64> = fastest.map(|k| k as f64 * bin_hz).collect();
        let flutter = (0..CHANNELS)
            .map(|c| {
                let weights = rates.iter().map(|hz| interpolate(weighting(c), *hz) as f32);
                // The model leaves out the two slowest bins.
                weights
                    .enumerate()
                    .map(|(k, w)| if k < 2 { 0.0 } else { w })
                    .collect()
            })
            .collect();
        let work = fft
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            fft,
            inverse,
            window: blackman.iter().map(|w| (w / sum) as f32).collect(),
            bins,
            lower_step: amplitude(LOWER_SLOPE / 2.0),
            faintest: std::array::from_fn(|c| amplitude(interpolate(THRESHOLD, centre(c)))),
            flutter,
            pending: Vec::new(),
            skip: 0,
            scratch: vec![Complex32::default(); FRAME],
            work: vec![Complex32::default(); work],
            excitation: vec![vec![Complex32::default(); FRAME / 2]; CHANNELS],
            frames: 0,
            audible: 0,
            sounding: false,
            sum: 0.0,
        }
    }

    pub fn push(&mut self, mut samples: &[f32]) {
        while !samples.is_empty() {
            let skipped = self.skip.min(samples.len());
            self.skip -= skipped;
            samples = &samples[skipped..];
            let taken = (FRAME - self.pending.len()).min(samples.len());
            self.pending.extend_from_slice(&samples[..taken]);
            samples = &samples[taken..];
            if self.pending.len() == FRAME {
                self.frames += 1;
                self.sounding |= self.pending.iter().any(|x| *x != 0.0);
                if let Some(asper) = self.measure() {
                    self.audible += 1;
                    self.sum += asper;
                }
                self.pending.clear();
                self.skip = HOP - FRAME;
            }
        }
    }

    /// Roughness of the pending frame, or `None` if nothing in it is audible.
    fn measure(&mut self) -> Option<f64> {
        for ((c, x), w) in self.scratch.iter_mut().zip(&self.pending).zip(&self.window) {
            *c = Complex32::new(x * w, 0.0);
        }
        self.fft
            .process_with_scratch(&mut self.scratch, &mut self.work);
        if !self.excite() {
            return None;
        }
        let envelopes = self.envelopes();
        // The model compares channels one Bark, two steps, apart.
        let alike: Vec<f64> = envelopes
            .windows(3)
            .map(|e| correlation(&e[0].1, &e[2].1))
            .collect();
        let total: f64 = envelopes
            .iter()
            .enumerate()
            .map(|(c, (depth, _))| {
                let upper = alike.get(c).copied().unwrap_or(1.0);
                let lower = c.checked_sub(2).map_or(1.0, |i| alike[i]);
                let z = centre(c);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let i = z.floor() as usize;
                let weight =
                    BAND_WEIGHT[i] + (BAND_WEIGHT[i + 1] - BAND_WEIGHT[i]) * (z - i as f64);
                weight * (depth * upper * lower).powi(2)
            })
            .sum();
        Some(CALIBRATION * total)
    }

    /// Spread every audible bin of the spectrum over the channels.
    fn excite(&mut self) -> bool {
        // An RMS of one is this many dB above 0 dB SPL.
        let full_scale = FULL_SCALE_SINE_DB - 20.0 * 0.5f64.sqrt().log10();
        #[allow(clippy::cast_possible_truncation)]
        let pressure = amplitude(full_scale) as f32;
        for channel in &mut self.excitation {
            channel.fill(Complex32::default());
        }
        let mut heard = false;
        for (k, bin) in self.bins.iter().enumerate().skip(1) {
            let x = self.scratch[k] * (pressure * bin.ear);
            let magnitude = f64::from(x.norm());
            if magnitude <= 0.0 {
                continue;
            }
            let level = 20.0 * magnitude.log10();
            if level <= bin.threshold_db {
                continue;
            }
            heard = true;
            for c in [bin.below, bin.above] {
                if let Some(e) = usize::try_from(c)
                    .ok()
                    .and_then(|c| self.excitation.get_mut(c))
                {
                    e[k] = x;
                }
            }
            // Each channel hears a bin beyond it through its nearer edge, if
            // what arrives there is above the threshold. From one channel to
            // the next the level falls by the same factor.
            let mut spread = |edge: usize, channel: usize, factor: f64| {
                if magnitude * factor > self.faintest[edge] {
                    #[allow(clippy::cast_possible_truncation)]
                    let factor = factor as f32;
                    self.excitation[channel][k] = x * factor;
                }
            };
            if let Ok(nearest) = usize::try_from(bin.below) {
                let mut factor = bin.lower;
                for channel in (0..nearest.min(CHANNELS)).rev() {
                    spread(channel + 1, channel, factor);
                    factor *= self.lower_step;
                }
            }
            let slope = (bin.slope + 0.2 * level).min(0.0);
            let first = usize::try_from(bin.above + 1).unwrap_or(0).max(1);
            let mut factor = amplitude(slope * (centre(first - 1) - bin.bark));
            let step = amplitude(slope / 2.0);
            for channel in first..CHANNELS {
                spread(channel - 1, channel, factor);
                factor *= step;
            }
        }
        heard
    }

    /// Of every channel, how deeply its envelope flutters (0 to 1), and the
    /// weighted spectrum of that flutter.
    fn envelopes(&mut self) -> Vec<(f64, Vec<Complex32>)> {
        let mut out = Vec::with_capacity(CHANNELS);
        let turn = Complex32::new(0.0, 1.0);
        for first in (0..CHANNELS).step_by(2) {
            // Two real signals share each transform.
            self.scratch.fill(Complex32::default());
            for (c, unit) in [(first, Complex32::new(1.0, 0.0)), (first + 1, turn)] {
                let Some(e) = self.excitation.get(c) else {
                    continue;
                };
                for (k, x) in e.iter().enumerate().skip(1) {
                    self.scratch[k] += x * unit;
                    self.scratch[FRAME - k] += x.conj() * unit;
                }
            }
            self.inverse
                .process_with_scratch(&mut self.scratch, &mut self.work);
            for x in &mut self.scratch {
                *x = Complex32::new(x.re.abs(), x.im.abs());
            }
            self.fft
                .process_with_scratch(&mut self.scratch, &mut self.work);
            let mean = self.scratch[0];
            for (c, mean) in [(first, mean.re), (first + 1, mean.im)] {
                let Some(weights) = self.flutter.get(c) else {
                    continue;
                };
                let spectrum: Vec<Complex32> = weights
                    .iter()
                    .enumerate()
                    .map(|(k, w)| {
                        let (a, b) = (self.scratch[k], self.scratch[(FRAME - k) % FRAME].conj());
                        let own = if c == first { a + b } else { (a - b) * -turn };
                        own * (0.5 * w)
                    })
                    .collect();
                // Parseval: the RMS of the flutter without going back to time.
                let power: f64 = spectrum.iter().map(|x| f64::from(x.norm_sqr())).sum();
                let depth = if mean > 0.0 {
                    ((2.0 * power).sqrt() / f64::from(mean)).min(1.0)
                } else {
                    0.0
                };
                out.push((depth, spectrum));
            }
        }
        out
    }

    /// Mean roughness of the audible frames.
    pub fn feature(&self) -> AudioFeature {
        const KEY: &str = "roughness_mean";
        let reason = if self.frames == 0 {
            Some("signal_shorter_than_frame")
        } else if !self.sounding {
            Some("digital_silence")
        } else if self.audible == 0 {
            Some("below_hearing_threshold")
        } else {
            None
        };
        let unit = Some("asper");
        match reason {
            Some(r) => AudioFeature::unavailable(KEY, unit, ALGORITHM_VERSION, r),
            None => {
                AudioFeature::scalar(KEY, self.sum / self.audible as f64, unit, ALGORITHM_VERSION)
            }
        }
        .with_conditions(CONDITIONS)
    }
}

/// How much two channels flutter together, from −1 to 1.
fn correlation(a: &[Complex32], b: &[Complex32]) -> f64 {
    let power = |x: &[Complex32]| x.iter().map(|c| f64::from(c.norm_sqr())).sum::<f64>();
    let scale = (power(a) * power(b)).sqrt();
    if scale <= 0.0 {
        return 0.0;
    }
    let shared: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| f64::from((x * y.conj()).re))
        .sum();
    shared / scale
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;
    use crate::domain::FeatureValue;
    use crate::dsp::synth;

    const RATE: u32 = 22_050;

    /// A tone at `db` SPL whose level swings by `depth`, `rate` times a second.
    #[allow(clippy::cast_possible_truncation)]
    fn fluttering(hz: f64, db: f64, rate: f64, depth: f64) -> Vec<f32> {
        // The level is that of the whole sound, sidebands included.
        let peak = amplitude(db - FULL_SCALE_SINE_DB) / (1.0 + depth * depth / 2.0).sqrt();
        (0..RATE * 2)
            .map(|i| {
                let t = f64::from(i) / f64::from(RATE);
                (peak * (1.0 + depth * (TAU * rate * t).sin()) * (TAU * hz * t).sin()) as f32
            })
            .collect()
    }

    fn feature(signal: &[f32]) -> AudioFeature {
        let mut m = RoughnessMeter::new(RATE);
        for part in signal.chunks(777) {
            m.push(part);
        }
        m.feature()
    }

    fn asper(signal: &[f32]) -> f64 {
        match feature(signal).value {
            Some(FeatureValue::Scalar(v)) => v,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_reference_sound_is_one_asper() {
        let r = asper(&fluttering(1000.0, 60.0, 70.0, 1.0));
        assert!((r - 1.0).abs() < 0.17, "{r}");
    }

    #[test]
    fn a_steady_tone_is_smooth() {
        for hz in [200.0, 1000.0, 4000.0] {
            let r = asper(&fluttering(hz, 70.0, 70.0, 0.0));
            assert!(r < 0.02, "{hz} Hz: {r}");
        }
    }

    #[test]
    fn rises_with_depth_and_peaks_near_seventy_hertz() {
        let depth = [0.2, 0.5, 1.0].map(|m| asper(&fluttering(1000.0, 60.0, 70.0, m)));
        assert!(depth[0] < depth[1] && depth[1] < depth[2], "{depth:?}");
        let rate = [20.0, 70.0, 200.0].map(|f| asper(&fluttering(1000.0, 60.0, f, 1.0)));
        assert!(rate[1] > 2.0 * rate[0].max(rate[2]), "{rate:?}");
    }

    #[test]
    fn beating_partials_are_rougher_than_distant_ones() {
        let pair = |a: f64, b: f64| -> Vec<f32> {
            let (x, y) = (
                synth::sine(RATE, 2.0, a, 0.02),
                synth::sine(RATE, 2.0, b, 0.02),
            );
            x.iter().zip(&y).map(|(x, y)| x + y).collect()
        };
        let (close, far) = (asper(&pair(1000.0, 1070.0)), asper(&pair(1000.0, 2000.0)));
        assert!(close > 10.0 * far, "{close} and {far}");
    }

    #[test]
    fn unavailable_with_a_reason() {
        for (signal, reason) in [
            (synth::silence(RATE, 1.0), "digital_silence"),
            (
                synth::sine(RATE, 1.0, 1000.0, 1e-6),
                "below_hearing_threshold",
            ),
            (
                synth::sine(RATE, 0.1, 1000.0, 0.5),
                "signal_shorter_than_frame",
            ),
        ] {
            let f = feature(&signal);
            assert_eq!(f.value, None);
            assert_eq!(f.diagnostic_code.as_deref(), Some(reason));
            assert_eq!(f.conditions.as_deref(), Some(CONDITIONS));
        }
    }
}
