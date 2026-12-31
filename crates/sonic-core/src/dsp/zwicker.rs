//! Loudness in sone and sharpness in acum, after Zwicker.
//!
//! The core is the stationary method of ISO 532-1 (DIN 45631): third-octave
//! levels become excitation in critical bands, excitation becomes specific
//! loudness over the Bark scale, and its area is the loudness. Sharpness is
//! the weighted centre of that area, per DIN 45692.
//!
//! Two things differ from a certified measurement, and results say so:
//!
//! * The method needs sound pressure, which a file does not contain. A
//!   full-scale sine is assumed to play at [`FULL_SCALE_SINE_DB`], in a free
//!   field from the front.
//! * Third-octave levels come from short Fourier frames through
//!   filters of the standard's shape, and each frame is taken as stationary. Loudness that
//!   builds up or decays within a frame is not modelled.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

use super::window::hann;
use crate::domain::AudioFeature;

/// Version of the analyzers. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "zwicker/1.0.0";

/// Assumed sound pressure level of a full-scale sine, in dB SPL. With it, an
/// RMS of −20 dB below full scale is 83 dB, the reference of SMPTE RP 200.
pub const FULL_SCALE_SINE_DB: f64 = 100.0;
/// What the numbers take for granted, stored with every one of them.
pub const CONDITIONS: &str = "free field, frontal; full-scale sine = 100 dB SPL";

/// Third-octave bands from 25 Hz to 12.5 kHz.
pub const THIRD_OCTAVES: usize = 28;
/// Points of the specific loudness pattern: 0.1 to 24 Bark.
pub const POINTS: usize = 240;
/// Frames quieter than this say nothing about sharpness.
pub const AUDIBLE_SONE: f64 = 0.1;

const CRITICAL_BANDS: usize = 20;
/// Level ranges and corrections for equal loudness below 300 Hz.
const RAP: [f64; 8] = [45.0, 55.0, 65.0, 71.0, 80.0, 90.0, 100.0, 120.0];
#[rustfmt::skip]
const DLL: [[f64; 11]; 8] = [
    [-32.0, -24.0, -16.0, -10.0, -5.0, 0.0, -7.0, -3.0, 0.0, -2.0, 0.0],
    [-29.0, -22.0, -15.0, -10.0, -4.0, 0.0, -7.0, -2.0, 0.0, -2.0, 0.0],
    [-27.0, -19.0, -14.0,  -9.0, -4.0, 0.0, -6.0, -2.0, 0.0, -2.0, 0.0],
    [-25.0, -17.0, -12.0,  -9.0, -3.0, 0.0, -5.0, -2.0, 0.0, -2.0, 0.0],
    [-23.0, -16.0, -11.0,  -7.0, -3.0, 0.0, -4.0, -1.0, 0.0, -1.0, 0.0],
    [-20.0, -14.0, -10.0,  -6.0, -3.0, 0.0, -4.0, -1.0, 0.0, -1.0, 0.0],
    [-18.0, -12.0,  -9.0,  -6.0, -2.0, 0.0, -3.0, -1.0, 0.0, -1.0, 0.0],
    [-15.0, -10.0,  -8.0,  -4.0, -2.0, 0.0, -3.0, -1.0, 0.0, -1.0, 0.0],
];
/// Critical-band level at the threshold in quiet.
#[rustfmt::skip]
const LTQ: [f64; CRITICAL_BANDS] = [
    30.0, 18.0, 12.0, 8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 3.0,
    3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 3.0,
];
/// Transmission of the outer and middle ear.
#[rustfmt::skip]
const A0: [f64; CRITICAL_BANDS] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    -0.5, -1.6, -3.2, -5.4, -5.6, -4.0, -1.5, 2.0, 5.0, 12.0,
];
/// From third-octave to critical-band level.
#[rustfmt::skip]
const DCB: [f64; CRITICAL_BANDS] = [
    -0.25, -0.6, -0.8, -0.8, -0.5, 0.0, 0.5, 1.1, 1.5, 1.7,
    1.8, 1.8, 1.7, 1.6, 1.4, 1.2, 0.8, 0.5, 0.0, -0.5,
];
/// Upper limits of the critical bands, in Bark.
#[rustfmt::skip]
const ZUP: [f64; CRITICAL_BANDS + 1] = [
    0.9, 1.8, 2.8, 3.5, 4.4, 5.4, 6.6, 7.9, 9.2, 10.6, 12.3,
    13.8, 15.2, 16.7, 18.1, 19.3, 20.6, 21.8, 22.7, 23.6, 24.0,
];
/// Specific loudness ranges, and the steepness of the upper slope in each.
#[rustfmt::skip]
const RNS: [f64; 18] = [
    21.5, 18.0, 15.1, 11.5, 9.0, 6.1, 4.4, 3.1, 2.13,
    1.36, 0.82, 0.42, 0.30, 0.22, 0.15, 0.10, 0.035, 0.0,
];
#[rustfmt::skip]
const USL: [[f64; 8]; 18] = [
    [13.0, 8.2, 6.3, 5.5, 5.5, 5.5, 5.5, 5.5],
    [9.0, 7.5, 6.0, 5.1, 4.5, 4.5, 4.5, 4.5],
    [7.8, 6.7, 5.6, 4.9, 4.4, 3.9, 3.9, 3.9],
    [6.2, 5.4, 4.6, 4.0, 3.5, 3.2, 3.2, 3.2],
    [4.5, 3.8, 3.6, 3.2, 2.9, 2.7, 2.7, 2.7],
    [3.7, 3.0, 2.8, 2.35, 2.2, 2.2, 2.2, 2.2],
    [2.9, 2.3, 2.1, 1.9, 1.8, 1.7, 1.7, 1.7],
    [2.4, 1.7, 1.5, 1.35, 1.3, 1.3, 1.3, 1.3],
    [1.95, 1.45, 1.3, 1.15, 1.1, 1.1, 1.1, 1.1],
    [1.5, 1.2, 0.94, 0.86, 0.82, 0.82, 0.82, 0.82],
    [0.72, 0.67, 0.64, 0.63, 0.62, 0.62, 0.62, 0.62],
    [0.59, 0.53, 0.51, 0.50, 0.42, 0.42, 0.42, 0.42],
    [0.40, 0.33, 0.26, 0.24, 0.24, 0.22, 0.22, 0.22],
    [0.27, 0.21, 0.20, 0.18, 0.17, 0.17, 0.17, 0.17],
    [0.16, 0.15, 0.14, 0.12, 0.11, 0.11, 0.11, 0.11],
    [0.12, 0.11, 0.10, 0.08, 0.08, 0.08, 0.08, 0.08],
    [0.09, 0.08, 0.07, 0.06, 0.06, 0.06, 0.06, 0.05],
    [0.06, 0.05, 0.03, 0.02, 0.02, 0.02, 0.02, 0.02],
];

/// Specific loudness over the Bark scale, in sone per Bark, and its area.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub sone: f64,
    pub specific: [f64; POINTS],
}

/// Loudness of a stationary sound from its third-octave levels in dB SPL.
pub fn loudness(levels: &[f64; THIRD_OCTAVES]) -> Pattern {
    slopes(&core_loudness(levels))
}

/// Specific loudness at the centre of each critical band, and a final zero.
fn core_loudness(levels: &[f64; THIRD_OCTAVES]) -> [f64; CRITICAL_BANDS + 1] {
    let mut intensity = [0.0; 11];
    for (i, (t, &level)) in intensity.iter_mut().zip(levels).enumerate() {
        let range = (0..RAP.len() - 1)
            .find(|&j| level <= RAP[j] - DLL[j][i])
            .unwrap_or(RAP.len() - 1);
        *t = 10f64.powf((level + DLL[range][i]) / 10.0);
    }
    let level_of = |part: &[f64]| 10.0 * part.iter().sum::<f64>().max(1e-30).log10();
    let mut bands: [f64; CRITICAL_BANDS] = std::array::from_fn(|i| levels[i + 8]);
    bands[0] = level_of(&intensity[..6]);
    bands[1] = level_of(&intensity[6..9]);
    bands[2] = level_of(&intensity[9..]);

    let mut core = [0.0; CRITICAL_BANDS + 1];
    for (i, n) in core.iter_mut().take(CRITICAL_BANDS).enumerate() {
        let excitation = bands[i] - A0[i];
        if excitation > LTQ[i] {
            let above = 10f64.powf(0.1 * (excitation - DCB[i] - LTQ[i]));
            let sum =
                0.0635 * 10f64.powf(0.025 * LTQ[i]) * ((0.75 + 0.25 * above).powf(0.25) - 1.0);
            *n = sum.max(0.0);
        }
    }
    // The threshold rises steeply within the lowest band.
    core[0] *= (0.4 + 0.32 * core[0].powf(0.2)).min(1.0);
    core
}

/// Spread each band's loudness towards higher Bark and add up the area.
fn slopes(core: &[f64; CRITICAL_BANDS + 1]) -> Pattern {
    let mut specific = [0.0; POINTS];
    let mut sone = 0.0;
    // Where the pattern has got to, and the next point to fill in.
    let (mut z1, mut n1) = (0.0f64, 0.0f64);
    let mut point = 0usize;
    let mut range = 0;
    for (band, (&top, &n)) in ZUP.iter().zip(core).enumerate() {
        let column = band.saturating_sub(1).min(7);
        while z1 < top {
            let (z2, n2, steepness);
            if n1 <= n {
                if n1 < n {
                    range = RNS.iter().position(|r| *r <= n).unwrap_or(RNS.len() - 1);
                }
                (z2, n2, steepness) = (top, n, 0.0);
                n1 = n;
            } else {
                steepness = USL[range][column];
                let target = RNS[range].max(n);
                let end = z1 + (n1 - target) / steepness;
                if end > top {
                    (z2, n2) = (top, n1 - (top - z1) * steepness);
                } else {
                    (z2, n2) = (end, target);
                }
            }
            sone += (z2 - z1) * (n1 + n2) / 2.0;
            while point < POINTS && (point + 1) as f64 / 10.0 <= z2 + 1e-9 {
                let z = (point + 1) as f64 / 10.0;
                specific[point] = (n1 - (z - z1) * steepness).max(0.0);
                point += 1;
            }
            if n2 <= RNS[range] && range < RNS.len() - 1 {
                range += 1;
            }
            (z1, n1) = (z2, n2);
        }
    }
    Pattern { sone, specific }
}

/// Sharpness in acum per DIN 45692. Only meaningful for an audible sound.
pub fn sharpness(pattern: &Pattern) -> f64 {
    let moment: f64 = pattern
        .specific
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let z = (i + 1) as f64 / 10.0;
            let weight = if z <= 15.8 {
                1.0
            } else {
                0.15 * (0.42 * (z - 15.8)).exp() + 0.85
            };
            n * weight * z * 0.1
        })
        .sum();
    0.11 * moment / pattern.sone
}

/// Share of the power that a third-octave filter lets through at a frequency
/// relative to its centre.
///
/// The shape is that of a sixth-order Butterworth filter. Its skirts matter: a
/// tone also raises the bands beside its own, as it does with the filters the
/// standard was written for. Straight edges read a 1 kHz tone 13% too quiet.
fn passed(ratio: f64) -> f64 {
    if ratio <= 0.0 {
        return 0.0;
    }
    let half = 2f64.powf(1.0 / 6.0);
    let distance = (ratio - 1.0 / ratio) / (half - 1.0 / half);
    let share = 1.0 / (1.0 + distance.powi(6));
    // Nothing further down than 80 dB can change a level.
    if share > 1e-8 { share } else { 0.0 }
}

/// Streams a recording through the method, one frame at a time.
///
/// The power of all channels is averaged, so channels in opposite phase do not
/// cancel, as they would in a mono mix.
pub struct ZwickerMeter {
    channels: usize,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    pending: Vec<f32>,
    scratch: Vec<Complex32>,
    work: Vec<Complex32>,
    power: Vec<f64>,
    /// For each band, its first bin and how much of each bin passes.
    bands: Vec<(usize, Vec<f64>)>,
    /// Loudness of every frame.
    sone: Vec<f32>,
    specific: Vec<f64>,
    sharpness: f64,
    audible: u64,
    sounding: bool,
}

impl std::fmt::Debug for ZwickerMeter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZwickerMeter")
            .field("channels", &self.channels)
            .field("frames", &self.sone.len())
            .finish_non_exhaustive()
    }
}

impl ZwickerMeter {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        // About 0.17 s: long enough to tell the lowest bands apart.
        let frame = (sample_rate as usize / 6).next_power_of_two().max(64);
        let fft = FftPlanner::new().plan_fft_forward(frame);
        let bin_hz = f64::from(sample_rate) / frame as f64;
        let bins = frame / 2 + 1;
        let bands = (0..THIRD_OCTAVES)
            .map(|b| {
                let centre = 1000.0 * 2f64.powf((b as f64 - 16.0) / 3.0);
                let weights: Vec<f64> = (0..bins)
                    .map(|k| passed(k as f64 * bin_hz / centre))
                    .collect();
                let first = weights.iter().position(|w| *w > 0.0).unwrap_or(bins);
                let last = weights.iter().rposition(|w| *w > 0.0).unwrap_or(0);
                (
                    first,
                    weights.get(first..=last).unwrap_or_default().to_vec(),
                )
            })
            .collect();
        Self {
            channels,
            window: hann(frame),
            pending: Vec::new(),
            scratch: vec![Complex32::default(); frame],
            work: vec![Complex32::default(); fft.get_inplace_scratch_len()],
            power: vec![0.0; bins],
            fft,
            bands,
            sone: Vec::new(),
            specific: vec![0.0; POINTS],
            sharpness: 0.0,
            audible: 0,
            sounding: false,
        }
    }

    /// Feed interleaved samples at the native rate.
    pub fn push(&mut self, interleaved: &[f32]) {
        self.pending.extend_from_slice(interleaved);
        let frame = self.window.len() * self.channels;
        let mut start = 0;
        while self.pending.len() - start >= frame {
            self.measure(start);
            start += frame / 2;
        }
        self.pending.drain(..start);
    }

    fn measure(&mut self, start: usize) {
        let n = self.window.len();
        let frame = &self.pending[start..start + n * self.channels];
        self.power.fill(0.0);
        for first in (0..self.channels).step_by(2) {
            // Two channels share one transform, as its real and imaginary part.
            let pair = first + 1 < self.channels;
            for ((c, x), &w) in self
                .scratch
                .iter_mut()
                .zip(frame.chunks_exact(self.channels))
                .zip(&self.window)
            {
                *c = Complex32::new(x[first] * w, if pair { x[first + 1] * w } else { 0.0 });
            }
            self.fft
                .process_with_scratch(&mut self.scratch, &mut self.work);
            for (k, p) in self.power.iter_mut().enumerate() {
                let mirrored = self.scratch[(n - k) % n];
                *p += f64::from(self.scratch[k].norm_sqr() + mirrored.norm_sqr()) / 2.0;
            }
        }
        self.sounding |= self.power.iter().any(|p| *p > 0.0);
        let energy: f64 = self.window.iter().map(|w| f64::from(w * w)).sum();
        // Mean square per bin, counting the mirrored half of the spectrum.
        let scale = 2.0 / (n as f64 * energy * self.channels as f64);
        // A full-scale sine has a mean square of one half.
        let offset = FULL_SCALE_SINE_DB - 10.0 * 0.5f64.log10();
        let mut levels = [0.0; THIRD_OCTAVES];
        for (level, (first, weights)) in levels.iter_mut().zip(&self.bands) {
            let bins = self.power.iter().skip(*first);
            let power: f64 = bins.zip(weights).map(|(p, w)| p * w).sum();
            *level = 10.0 * (power * scale).max(1e-30).log10() + offset;
        }
        let pattern = loudness(&levels);
        #[allow(clippy::cast_possible_truncation)]
        self.sone.push(pattern.sone as f32);
        for (sum, n) in self.specific.iter_mut().zip(&pattern.specific) {
            *sum += n;
        }
        if pattern.sone >= AUDIBLE_SONE {
            self.audible += 1;
            self.sharpness += sharpness(&pattern);
        }
    }

    /// Loudness exceeded 5% of the time, mean specific loudness of each Bark,
    /// and mean sharpness of the audible frames.
    pub fn features(&self) -> Vec<AudioFeature> {
        const KEYS: [(&str, &str); 3] = [
            ("loudness_n5", "sone"),
            ("specific_loudness_mean", "sone/Bark"),
            ("sharpness_mean", "acum"),
        ];
        let v = ALGORITHM_VERSION;
        let reason = if self.sone.is_empty() {
            Some("signal_shorter_than_frame")
        } else if !self.sounding {
            Some("digital_silence")
        } else if self.audible == 0 {
            Some("below_hearing_threshold")
        } else {
            None
        };
        let features = if let Some(reason) = reason {
            KEYS.map(|(key, unit)| AudioFeature::unavailable(key, Some(unit), v, reason))
        } else {
            let mut sorted = self.sone.clone();
            sorted.sort_by(|a, b| b.total_cmp(a));
            let n5 = f64::from(sorted[(sorted.len() - 1) / 20]);
            let frames = self.sone.len() as f64;
            let per_bark = self
                .specific
                .chunks(10)
                .map(|bark| bark.iter().sum::<f64>() / (bark.len() as f64 * frames))
                .collect();
            [
                AudioFeature::scalar(KEYS[0].0, n5, Some(KEYS[0].1), v),
                AudioFeature::vector(KEYS[1].0, per_bark, Some(KEYS[1].1), v),
                AudioFeature::scalar(
                    KEYS[2].0,
                    self.sharpness / self.audible as f64,
                    Some(KEYS[2].1),
                    v,
                ),
            ]
        };
        features.map(|f| f.with_conditions(CONDITIONS)).to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::FeatureValue;
    use crate::dsp::synth;

    const RATE: u32 = 48_000;

    /// Peak amplitude of a sine that plays at `db` SPL.
    #[allow(clippy::cast_possible_truncation)]
    fn amplitude(db: f64) -> f32 {
        10f64.powf((db - FULL_SCALE_SINE_DB) / 20.0) as f32
    }

    fn measure(signal: &[f32], channels: usize) -> Vec<AudioFeature> {
        let mut m = ZwickerMeter::new(RATE, channels);
        for part in signal.chunks(channels * 1009) {
            m.push(part);
        }
        m.features()
    }

    fn scalar(features: &[AudioFeature], key: &str) -> f64 {
        match features.iter().find(|f| f.key == key).map(|f| &f.value) {
            Some(Some(FeatureValue::Scalar(v))) => *v,
            other => panic!("{key}: {other:?}"),
        }
    }

    /// Scale a signal to an RMS level in dB SPL.
    #[allow(clippy::cast_possible_truncation)]
    fn at_level(mut signal: Vec<f32>, db: f64) -> Vec<f32> {
        let mean: f64 = signal.iter().map(|x| f64::from(x * x)).sum::<f64>() / signal.len() as f64;
        let gain = (f64::from(amplitude(db)) * 0.5f64.sqrt() / mean.sqrt()) as f32;
        for x in &mut signal {
            *x *= gain;
        }
        signal
    }

    /// Noise made of many sines, with equal power at every step in `at`.
    #[allow(clippy::cast_possible_truncation)]
    fn noise(frequencies: impl Iterator<Item = f64>) -> Vec<f32> {
        let mut out = vec![0.0f64; RATE as usize * 3];
        // Phases without a pattern, or the sines would line up into a sweep.
        let phases = synth::white_noise(1000, 1.0, std::f32::consts::PI, 5);
        for (f, phase) in frequencies.zip(phases) {
            let phase = f64::from(phase);
            for (t, x) in out.iter_mut().enumerate() {
                *x += (std::f64::consts::TAU * f * t as f64 / f64::from(RATE) + phase).sin();
            }
        }
        out.into_iter().map(|x| x as f32).collect()
    }

    /// ISO 532-1, Annex B.2: a machine noise given as third-octave levels.
    #[test]
    fn third_octave_example_of_the_standard() {
        let levels = [
            -60.0, -60.0, 78.0, 79.0, 89.0, 72.0, 80.0, 89.0, 75.0, 87.0, 85.0, 79.0, 86.0, 80.0,
            71.0, 70.0, 72.0, 71.0, 72.0, 74.0, 69.0, 65.0, 67.0, 77.0, 68.0, 58.0, 45.0, 30.0,
        ];
        let p = loudness(&levels);
        assert!((p.sone - 83.296).abs() < 0.05, "{}", p.sone);
        // The sampled pattern describes the same area.
        let area: f64 = p.specific.iter().sum::<f64>() * 0.1;
        assert!((area / p.sone - 1.0).abs() < 0.01, "{area}");
    }

    /// ISO 532-1, Annex B.3: 5% or 0.1 sone is allowed.
    #[test]
    fn tones_of_the_standard_through_the_whole_meter() {
        for (hz, db, expected) in [
            (250.0, 80.0, 14.655),
            (1000.0, 60.0, 4.019),
            (4000.0, 40.0, 1.549),
        ] {
            let n = scalar(
                &measure(&synth::sine(RATE, 2.0, hz, amplitude(db)), 1),
                "loudness_n5",
            );
            assert!(
                (n - expected).abs() < 0.1 + 0.05 * expected,
                "{hz} Hz at {db} dB: {n} instead of {expected}"
            );
        }
    }

    /// DIN 45692: noise one critical band wide at 60 dB; 5% or 0.05 allowed.
    #[test]
    fn sharpness_of_the_standard() {
        for (low, high, expected) in [
            (200.0, 300.0, 0.38),
            (920.0, 1080.0, 1.00),
            (2320.0, 2700.0, 1.78),
            (3700.0, 4400.0, 2.82),
            (7700.0, 9500.0, 6.81),
        ] {
            let step = (high - low) / 40.0;
            let s = noise((0..40).map(|i| low + step * (f64::from(i) + 0.5)));
            let acum = scalar(&measure(&at_level(s, 60.0), 1), "sharpness_mean");
            assert!(
                (acum - expected).abs() < (0.05 * expected).max(0.05),
                "{low}–{high} Hz: {acum} instead of {expected}"
            );
        }
    }

    #[test]
    fn channels_are_averaged_by_power_and_never_cancel() {
        let tone = synth::sine(RATE, 1.0, 500.0, amplitude(70.0));
        let mono = measure(&tone, 1);
        for side in [1.0f32, -1.0] {
            let both: Vec<f32> = tone.iter().flat_map(|x| [*x, side * *x]).collect();
            let n = scalar(&measure(&both, 2), "loudness_n5");
            assert!((n - scalar(&mono, "loudness_n5")).abs() < 1e-3, "{n}");
        }
    }

    #[test]
    fn unavailable_with_a_reason_and_the_assumed_level() {
        let reason = |signal: &[f32]| {
            let f = measure(signal, 1);
            assert_eq!(f.len(), 3);
            assert!(f.iter().all(|x| x.value.is_none()));
            assert!(
                f.iter()
                    .all(|x| x.conditions.as_deref() == Some(CONDITIONS))
            );
            f[0].diagnostic_code.clone().unwrap()
        };
        assert_eq!(reason(&synth::silence(RATE, 1.0)), "digital_silence");
        assert_eq!(
            reason(&synth::sine(RATE, 1.0, 1000.0, amplitude(-10.0))),
            "below_hearing_threshold"
        );
        assert_eq!(
            reason(&synth::sine(RATE, 0.05, 1000.0, 0.5)),
            "signal_shorter_than_frame"
        );
    }
}
