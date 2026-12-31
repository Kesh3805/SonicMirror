//! Pitch classes, how they move, and which key they suggest.
//!
//! A constant-Q transform (Brown and Puckette, 1992) with three bins per
//! semitone gives the strength of each pitch from C2 to B6. The recording's own
//! tuning is read from where its spectral peaks lie between the semitones, and
//! the bins are folded to twelve pitch classes at that tuning.
//!
//! Harmonic change follows Harte, Sandler and Gasser (2006): pitch classes are
//! placed on circles of fifths, minor thirds and major thirds, and the change is
//! the distance this six-dimensional centre moves.

use std::f64::consts::{PI, TAU};

use rustfft::{FftPlanner, num_complex::Complex32};

/// Version of everything here. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "tonal/1.0.0";

pub const CLASSES: usize = 12;
/// Bins per semitone.
const FINE: usize = 3;
/// Bins of a chroma that is not yet tuned.
pub const FINE_CLASSES: usize = CLASSES * FINE;
const OCTAVES: usize = 5;
const BINS: usize = OCTAVES * FINE_CLASSES;
/// C2 at a' = 440 Hz.
const LOWEST_HZ: f64 = 65.406_391;
/// Periods within a window: enough for the response to vanish a semitone away.
const Q: f64 = 34.0;
/// Pitches weaker than this amplitude are not there (−80 dBFS).
const FLOOR: f32 = 1e-4;
/// Share of the peaks that must agree on one tuning.
const MIN_AGREEMENT: f64 = 0.5;

/// Constant-Q transform of a frame, by its spectrum.
pub struct ConstantQ {
    /// First FFT bin and conjugated weights per pitch bin.
    kernels: Vec<(usize, Vec<Complex32>)>,
}

impl std::fmt::Debug for ConstantQ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConstantQ").finish_non_exhaustive()
    }
}

impl ConstantQ {
    /// For plain (not windowed) FFTs of `frame` samples.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn new(sample_rate: u32, frame: usize) -> Self {
        let fft = FftPlanner::<f32>::new().plan_fft_forward(frame);
        let kernels = (0..BINS)
            .map(|b| {
                let hz = LOWEST_HZ * 2f64.powf((b as f64 - 1.0) / FINE_CLASSES as f64);
                let length = (Q * f64::from(sample_rate) / hz).min(frame as f64);
                let centre = frame as f64 / 2.0;
                let mut kernel = vec![Complex32::default(); frame];
                let mut sum = 0.0;
                for (n, k) in kernel.iter_mut().enumerate() {
                    let t = n as f64 - centre;
                    if t.abs() < length / 2.0 {
                        let w = 0.5 + 0.5 * (TAU * t / length).cos();
                        let phase = TAU * hz * t / f64::from(sample_rate);
                        *k = Complex32::from_polar(w as f32, phase as f32);
                        sum += w;
                    }
                }
                fft.process(&mut kernel);
                let half = &kernel[..=frame / 2];
                let peak = half.iter().map(|c| c.norm()).fold(0.0, f32::max);
                let heard = |c: &Complex32| c.norm() > 0.003 * peak;
                let first = half.iter().position(heard).unwrap_or(0);
                let last = half.iter().rposition(heard).unwrap_or(0);
                // Twice, for the half of a real tone at negative frequencies.
                let scale = (2.0 / (sum * frame as f64)) as f32;
                let weights = half[first..=last].iter().map(|c| c.conj() * scale);
                (first, weights.collect())
            })
            .collect();
        Self { kernels }
    }

    /// The amplitude at every pitch bin.
    pub fn amplitudes(&self, spectrum: &[Complex32], out: &mut Vec<f32>) {
        out.clear();
        out.extend(self.kernels.iter().map(|(first, weights)| {
            let part = &spectrum[*first..*first + weights.len()];
            let sum: Complex32 = part.iter().zip(weights).map(|(x, w)| x * w).sum();
            sum.norm()
        }));
    }
}

/// Collects pitch strength until the tuning of the whole recording is known.
#[derive(Debug, Default)]
pub struct ChromaBuilder {
    frames: Vec<Option<[f32; FINE_CLASSES]>>,
    direction: (f64, f64),
    weight: f64,
}

impl ChromaBuilder {
    /// Add a frame of [`ConstantQ::amplitudes`].
    pub fn push(&mut self, pitches: &[f32]) {
        let loudest = pitches.iter().copied().fold(0.0, f32::max);
        if loudest < FLOOR {
            self.frames.push(None);
            return;
        }
        for (b, w) in pitches.windows(3).enumerate() {
            if w[1] < 0.1 * loudest || w[1] <= w[0] || w[1] < w[2] {
                continue;
            }
            let [y0, y1, y2] = [w[0], w[1], w[2]].map(|x| f64::from(x.max(1e-9)).ln());
            let offset = 0.5 * (y0 - y2) / (y0 - 2.0 * y1 + y2).min(-1e-9);
            // Bin 1 is the first semitone, so this peak is b semitone thirds on.
            let angle = TAU * (b as f64 + offset) / FINE as f64;
            let weight = f64::from(w[1]);
            self.direction.0 += weight * angle.cos();
            self.direction.1 += weight * angle.sin();
            self.weight += weight;
        }
        let mut folded = [0.0; FINE_CLASSES];
        for (b, p) in pitches.iter().enumerate() {
            folded[b % FINE_CLASSES] += p;
        }
        self.frames.push(Some(folded));
    }

    /// How far the recording is from a' = 440 Hz in cents, within half a
    /// semitone, or `None` if its peaks do not agree.
    pub fn tuning_cents(&self) -> Option<f64> {
        let (x, y) = self.direction;
        let agreement = x.hypot(y) / self.weight.max(1e-12);
        (agreement >= MIN_AGREEMENT).then(|| y.atan2(x) / TAU * 100.0)
    }

    /// Unit-length chroma per frame, at the recording's tuning.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn finish(self) -> Vec<Option<[f32; CLASSES]>> {
        let shift = self.tuning_cents().unwrap_or(0.0) / 100.0 * FINE as f64;
        self.frames
            .into_iter()
            .map(|frame| {
                let fine = frame?;
                let mut chroma = [0.0; CLASSES];
                for (class, c) in chroma.iter_mut().enumerate() {
                    let at = (class * FINE + 1 + FINE_CLASSES) as f64 + shift;
                    let (whole, part) = (at.floor(), at.fract() as f32);
                    let i = whole as usize;
                    *c =
                        fine[i % FINE_CLASSES] * (1.0 - part) + fine[(i + 1) % FINE_CLASSES] * part;
                }
                let norm = chroma.iter().map(|c| c * c).sum::<f32>().sqrt();
                (norm > 0.0).then(|| chroma.map(|c| c / norm))
            })
            .collect()
    }
}

/// The centre of a chroma on the circles of fifths, minor and major thirds.
#[allow(clippy::cast_possible_truncation)]
pub fn tonnetz(chroma: &[f32; CLASSES]) -> [f32; 6] {
    let total: f32 = chroma.iter().sum::<f32>().max(1e-9);
    let mut out = [0.0; 6];
    for (class, c) in chroma.iter().enumerate() {
        let circles = [
            (7.0 * PI / 6.0, 1.0),
            (1.5 * PI, 1.0),
            (2.0 * PI / 3.0, 0.5),
        ];
        for (i, (step, radius)) in circles.into_iter().enumerate() {
            let angle = class as f64 * step;
            out[2 * i] += c / total * (radius * angle.sin()) as f32;
            out[2 * i + 1] += c / total * (radius * angle.cos()) as f32;
        }
    }
    out
}

/// How fast the harmony moves at each frame: the distance between the smoothed
/// centres one frame before and one after. `None` beside silence.
pub fn harmonic_change(chroma: &[Option<[f32; CLASSES]>]) -> Vec<Option<f32>> {
    // Gaussian of two frames, over four to each side.
    let taper: Vec<f32> = (-4i16..=4)
        .map(|d| (-0.5 * (f32::from(d) / 2.0).powi(2)).exp())
        .collect();
    let centres: Vec<_> = chroma.iter().map(|c| c.as_ref().map(tonnetz)).collect();
    let smooth: Vec<Option<[f32; 6]>> = (0..centres.len())
        .map(|i| {
            centres[i]?;
            let (mut sum, mut weight) = ([0.0; 6], 0.0);
            for (k, w) in taper.iter().enumerate() {
                let at = (i + k).checked_sub(4).and_then(|j| centres.get(j));
                if let Some(Some(c)) = at {
                    weight += w;
                    for (s, x) in sum.iter_mut().zip(c) {
                        *s += w * x;
                    }
                }
            }
            Some(sum.map(|s| s / weight))
        })
        .collect();
    (0..smooth.len())
        .map(|i| {
            let before = smooth.get(i.checked_sub(1)?)?.as_ref()?;
            let after = smooth.get(i + 1)?.as_ref()?;
            let squares = before.iter().zip(after).map(|(a, b)| (a - b).powi(2));
            Some(squares.sum::<f32>().sqrt())
        })
        .collect()
}

/// A major or minor key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// 0 is C, 11 is B.
    pub tonic: u8,
    pub minor: bool,
}

/// Krumhansl and Kessler's probe-tone ratings, major and minor.
const KRUMHANSL: [[f64; CLASSES]; 2] = [
    [
        6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
    ],
    [
        6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
    ],
];
/// Temperley's counts from the Kostka–Payne corpus, major and minor.
const TEMPERLEY: [[f64; CLASSES]; 2] = [
    [
        0.748, 0.060, 0.488, 0.082, 0.670, 0.460, 0.096, 0.715, 0.104, 0.366, 0.057, 0.400,
    ],
    [
        0.712, 0.084, 0.474, 0.618, 0.049, 0.460, 0.105, 0.747, 0.404, 0.067, 0.133, 0.330,
    ],
];
/// Correlation below which no key fits.
const MIN_FIT: f64 = 0.6;

fn correlation(a: &[f64; CLASSES], b: &[f64; CLASSES]) -> f64 {
    let mean = |v: &[f64; CLASSES]| v.iter().sum::<f64>() / CLASSES as f64;
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        ab += (x - ma) * (y - mb);
        aa += (x - ma).powi(2);
        bb += (y - mb).powi(2);
    }
    if aa * bb > 0.0 {
        ab / (aa * bb).sqrt()
    } else {
        0.0
    }
}

/// The key a stretch of chroma suggests, or `None` when two independent sets of
/// key profiles disagree or neither fits. Music need not have one.
pub fn key(chroma: &[Option<[f32; CLASSES]>]) -> Option<Key> {
    let mut sum = [0.0; CLASSES];
    for c in chroma.iter().flatten() {
        for (s, x) in sum.iter_mut().zip(c) {
            *s += f64::from(*x);
        }
    }
    let best = |profiles: &[[f64; CLASSES]; 2]| {
        (0u8..24)
            .map(|k| {
                let key = Key {
                    tonic: k % 12,
                    minor: k >= 12,
                };
                let mut turned = sum;
                turned.rotate_left(usize::from(key.tonic));
                (key, correlation(&turned, &profiles[usize::from(key.minor)]))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, fit)| *fit >= MIN_FIT)
            .map(|(key, _)| key)
    };
    let first = best(&KRUMHANSL)?;
    (best(&TEMPERLEY)? == first).then_some(first)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::dsp::streams::StreamsBuilder;
    use crate::dsp::synth;

    pub(crate) const SR: u32 = 22_050;

    /// Notes with four harmonics each, by semitone above C−1 (60 is C4).
    pub(crate) fn chord(seconds: f64, notes: &[i32]) -> Vec<f32> {
        tuned_chord(seconds, notes, 0.0)
    }

    fn tuned_chord(seconds: f64, notes: &[i32], cents: f64) -> Vec<f32> {
        let mut out = synth::silence(SR, seconds);
        for n in notes {
            let hz = 440.0 * 2f64.powf((f64::from(*n) - 69.0 + cents / 100.0) / 12.0);
            for h in 1..=4u8 {
                let tone = synth::sine(SR, seconds, hz * f64::from(h), 0.1 / f32::from(h));
                for (o, t) in out.iter_mut().zip(tone) {
                    *o += t;
                }
            }
        }
        out
    }

    type Chroma = Vec<Option<[f32; CLASSES]>>;

    fn chroma(signal: &[f32]) -> Chroma {
        let mut b = StreamsBuilder::new(SR);
        b.push(signal);
        b.finish(&[], 43.0).0.chroma()
    }

    fn tuning(signal: &[f32]) -> Option<f64> {
        let mut b = StreamsBuilder::new(SR);
        b.push(signal);
        match b.finish(&[], 43.0).1[0].value {
            Some(crate::domain::FeatureValue::Scalar(v)) => Some(v),
            _ => None,
        }
    }

    fn progression(chords: &[[i32; 3]], by: i32) -> Vec<f32> {
        let one = |c: &[i32; 3]| chord(2.0, &c.map(|n| 48 + (n + by).rem_euclid(12)));
        chords.iter().flat_map(one).collect()
    }

    const CADENCE: [[i32; 3]; 4] = [[0, 4, 7], [5, 9, 0], [7, 11, 2], [0, 4, 7]];

    #[test]
    fn a_note_is_its_own_pitch_class_in_every_octave() {
        for note in [36, 45, 59, 64, 82] {
            let hz = 440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0);
            let c = chroma(&synth::sine(SR, 2.0, hz, 0.3))[10].unwrap();
            let class = usize::try_from(note % 12).unwrap();
            assert!(c[class] > 0.9, "{note}: {c:?}");
        }
    }

    #[test]
    fn the_tuning_is_found_and_corrected() {
        for cents in [-40.0, -15.0, 0.0, 25.0, 45.0] {
            let s = tuned_chord(3.0, &[60, 64, 67], cents);
            let found = tuning(&s).unwrap();
            assert!((found - cents).abs() < 4.0, "{found} for {cents}");
            let c = chroma(&s)[15].unwrap();
            let least = c[0].min(c[4]).min(c[7]);
            let others = [1, 2, 3, 5, 6, 8, 9, 10, 11].map(|i| c[i]);
            assert!(others.iter().all(|o| *o < 0.7 * least), "{cents}: {c:?}");
        }
        // Tones spread evenly between the semitones agree on nothing.
        let sweep = synth::chirp(SR, 20.0, 100.0, 1800.0, 0.3);
        assert_eq!(tuning(&sweep), None);
    }

    #[test]
    fn harmony_changes_where_the_chords_do() {
        let change = harmonic_change(&chroma(&progression(&CADENCE, 0)));
        let at = |i: usize| change[i].unwrap();
        for boundary in [20, 40, 60] {
            let near = (boundary - 2..boundary + 2).map(at).fold(0.0, f32::max);
            assert!(near > 5.0 * at(boundary - 10), "{boundary}: {near}");
        }
    }

    #[test]
    fn a_progression_suggests_its_key_and_follows_a_modulation() {
        let major = |tonic| {
            Some(Key {
                tonic,
                minor: false,
            })
        };
        assert_eq!(key(&chroma(&progression(&CADENCE, 0))), major(0));
        assert_eq!(key(&chroma(&progression(&CADENCE, 6))), major(6));
        let minor = [[9, 0, 4], [2, 5, 9], [4, 8, 11], [9, 0, 4]];
        let expected = Key {
            tonic: 9,
            minor: true,
        };
        assert_eq!(key(&chroma(&progression(&minor, 0))), Some(expected));

        let mut both = progression(&CADENCE, 0);
        both.extend(progression(&CADENCE, 6));
        let c = chroma(&both);
        assert_eq!((key(&c[..80]), key(&c[80..])), (major(0), major(6)));
    }

    #[test]
    fn noise_and_silence_have_no_key() {
        assert_eq!(key(&chroma(&synth::white_noise(SR, 10.0, 0.3, 8))), None);
        let silent = chroma(&synth::silence(SR, 5.0));
        assert!(silent.iter().all(Option::is_none));
        assert_eq!(key(&silent), None);
        assert!(harmonic_change(&silent).iter().all(Option::is_none));
    }
}
