//! Harmonic–percussive separation by median filtering (`FitzGerald`, 2010).
//!
//! In a magnitude spectrogram a held note is a horizontal line and a hit is a
//! vertical one. A median along time keeps the first and removes the second; a
//! median along frequency does the reverse. Each cell is then shared out by
//! soft Wiener masks. What neither side clearly claims is the residual
//! (Driedger et al., 2014), so an ambiguous cell is not forced into either.
//!
//! The parts are derived estimates. They are not the instruments of the
//! recording, nor its stems.

use std::collections::VecDeque;

use rustfft::num_complex::Complex32;

use crate::domain::AudioFeature;

/// Version of the separation. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "hpss/1.0.0";

/// Median length along time, in frames: 0.72 s at the default hop.
pub const TIME_FRAMES: usize = 31;
/// Median length along frequency, in bins: 334 Hz at the default frame.
pub const FREQUENCY_BINS: usize = 31;
/// How many times larger one median must be than the other before the cell
/// goes mostly to its side.
pub const MARGIN: f32 = 2.0;

const HALF: usize = TIME_FRAMES / 2;

/// One separated frame: its spectrum, and the share of each bin that is
/// harmonic and percussive. The rest is residual.
#[derive(Debug)]
pub struct Separated<'a> {
    pub spectrum: &'a [Complex32],
    pub harmonic: &'a [f32],
    pub percussive: &'a [f32],
}

/// Streaming separator. Frames come out [`TIME_FRAMES`]` / 2` later than they
/// go in, because the filter looks both ways.
#[derive(Debug)]
pub struct Separator {
    bins: usize,
    /// Spectra still inside the filter, oldest first.
    spectra: VecDeque<Vec<Complex32>>,
    magnitudes: VecDeque<Vec<f32>>,
    /// The magnitudes of each bin over time, sorted, then [`NOTHING`].
    columns: Vec<[f32; TIME_FRAMES]>,
    pushed: u64,
    emitted: u64,
    harmonic: Vec<f32>,
    percussive: Vec<f32>,
}

impl Separator {
    /// For one-sided spectra of `bins` bins.
    pub fn new(bins: usize) -> Self {
        Self {
            bins,
            spectra: VecDeque::with_capacity(TIME_FRAMES),
            magnitudes: VecDeque::with_capacity(TIME_FRAMES),
            columns: vec![[NOTHING; TIME_FRAMES]; bins],
            pushed: 0,
            emitted: 0,
            harmonic: vec![0.0; bins],
            percussive: vec![0.0; bins],
        }
    }

    /// Frames seen so far.
    pub fn frames(&self) -> u64 {
        self.pushed
    }

    pub fn push(&mut self, spectrum: &[Complex32], sink: &mut impl FnMut(&Separated<'_>)) {
        let magnitude: Vec<f32> = spectrum[..self.bins].iter().map(|c| c.norm()).collect();
        if self.magnitudes.len() == TIME_FRAMES {
            self.spectra.pop_front();
            let old = self.magnitudes.pop_front().unwrap_or_default();
            for ((column, old), new) in self.columns.iter_mut().zip(old).zip(&magnitude) {
                replace(column, old, *new);
            }
        } else {
            for (column, new) in self.columns.iter_mut().zip(&magnitude) {
                replace(column, NOTHING, *new);
            }
        }
        self.magnitudes.push_back(magnitude);
        self.spectra.push_back(spectrum[..self.bins].to_vec());
        self.pushed += 1;
        if self.pushed > HALF as u64 {
            self.emit(sink);
        }
    }

    /// Emit the frames still waiting for what would have come after them.
    pub fn finish(&mut self, sink: &mut impl FnMut(&Separated<'_>)) {
        while self.emitted < self.pushed {
            // The next frame's window starts one later, once it is full.
            if self.emitted > HALF as u64 {
                self.drop_oldest();
            }
            self.emit(sink);
        }
    }

    fn drop_oldest(&mut self) {
        self.spectra.pop_front();
        if let Some(old) = self.magnitudes.pop_front() {
            for (column, old) in self.columns.iter_mut().zip(old) {
                replace(column, old, NOTHING);
            }
        }
    }

    fn emit(&mut self, sink: &mut impl FnMut(&Separated<'_>)) {
        let held = self.magnitudes.len();
        #[allow(clippy::cast_possible_truncation)]
        let at = self.emitted.min(HALF as u64) as usize;
        for (h, column) in self.harmonic.iter_mut().zip(&self.columns) {
            *h = middle(&column[..held]);
        }
        median_filter(&self.magnitudes[at], &mut self.percussive);
        for (h, p) in self.harmonic.iter_mut().zip(&mut self.percussive) {
            (*h, *p) = shares(*h, *p);
        }
        self.emitted += 1;
        sink(&Separated {
            spectrum: &self.spectra[at],
            harmonic: &self.harmonic,
            percussive: &self.percussive,
        });
    }
}

/// Soft masks from the two medians. They never add up to more than one.
fn shares(harmonic: f32, percussive: f32) -> (f32, f32) {
    let largest = harmonic.max(percussive);
    if largest <= 0.0 {
        return (0.0, 0.0);
    }
    // Scaled first, so that squares of tiny magnitudes do not vanish.
    let (h, p) = ((harmonic / largest).powi(2), (percussive / largest).powi(2));
    let margin = MARGIN * MARGIN;
    (h / (h + margin * p), p / (p + margin * h))
}

/// Fills the unused end of a window. Larger than any magnitude, so it stays
/// there when the window is sorted.
const NOTHING: f32 = f32::INFINITY;

/// Swap one value of a sorted window for another; either may be [`NOTHING`].
///
/// Every element is computed the same way, without branches, which lets the
/// compiler work on several at once. This runs for every bin of every frame.
fn replace<const N: usize>(sorted: &mut [f32; N], old: f32, new: f32) {
    // Without `old`: everything from its place on moves down by one.
    let mut without = [NOTHING; N];
    for i in 0..N - 1 {
        without[i] = if sorted[i] < old {
            sorted[i]
        } else {
            sorted[i + 1]
        };
    }
    // With `new`: everything above its place moves up by one.
    sorted[0] = if without[0] < new { without[0] } else { new };
    for i in 1..N {
        let capped = if without[i] < new { without[i] } else { new };
        sorted[i] = if without[i - 1] > capped {
            without[i - 1]
        } else {
            capped
        };
    }
}

fn middle(sorted: &[f32]) -> f32 {
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        f32::midpoint(sorted[n / 2 - 1], sorted[n / 2])
    }
}

/// Median over [`FREQUENCY_BINS`], shorter where it would leave the spectrum.
fn median_filter(values: &[f32], out: &mut [f32]) {
    let half = FREQUENCY_BINS / 2;
    let mut window = [NOTHING; FREQUENCY_BINS];
    for &x in values.iter().take(half) {
        replace(&mut window, NOTHING, x);
    }
    for (k, y) in out.iter_mut().enumerate() {
        let first = k.saturating_sub(half);
        let left = if k > half { values[first - 1] } else { NOTHING };
        let entering = values.get(k + half).copied().unwrap_or(NOTHING);
        replace(&mut window, left, entering);
        *y = middle(&window[..(k + half + 1).min(values.len()) - first]);
    }
}

/// How a recording's energy divides between the three parts.
#[derive(Debug, Clone, Copy, Default)]
pub struct EnergyShares {
    harmonic: f64,
    percussive: f64,
    total: f64,
    frames: u64,
}

impl EnergyShares {
    pub fn push(&mut self, frame: &Separated<'_>) {
        let masks = frame.harmonic.iter().zip(frame.percussive);
        for (c, (&h, &p)) in frame.spectrum.iter().zip(masks) {
            let power = f64::from(c.norm_sqr());
            self.harmonic += power * f64::from(h);
            self.percussive += power * f64::from(p);
            self.total += power;
        }
        self.frames += 1;
    }

    /// Three shares that add up to one, or the reason there are none.
    pub fn features(&self) -> Vec<AudioFeature> {
        const KEYS: [&str; 3] = [
            "harmonic_energy_ratio",
            "percussive_energy_ratio",
            "residual_energy_ratio",
        ];
        let v = ALGORITHM_VERSION;
        let reason = if self.frames < TIME_FRAMES as u64 {
            Some("signal_shorter_than_separation_window")
        } else if self.total <= super::spectral::SILENT_FRAME_POWER * self.frames as f64 {
            Some("digital_silence")
        } else {
            None
        };
        if let Some(reason) = reason {
            return KEYS
                .map(|key| AudioFeature::unavailable(key, Some("ratio"), v, reason))
                .to_vec();
        }
        let (h, p) = (self.harmonic / self.total, self.percussive / self.total);
        let values = [h, p, (1.0 - h - p).max(0.0)];
        KEYS.iter()
            .zip(values)
            .map(|(key, x)| AudioFeature::scalar(*key, x, Some("ratio"), v))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn separate(frames: &[Vec<f32>]) -> Vec<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let mut out = Vec::new();
        let mut s = Separator::new(frames[0].len());
        let mut keep = |f: &Separated<'_>| {
            let magnitudes = f.spectrum.iter().map(|c| c.re).collect();
            out.push((magnitudes, f.harmonic.to_vec(), f.percussive.to_vec()));
        };
        for frame in frames {
            let spectrum: Vec<Complex32> = frame.iter().map(|m| Complex32::new(*m, 0.0)).collect();
            s.push(&spectrum, &mut keep);
        }
        s.finish(&mut keep);
        out
    }

    /// A slow but obvious implementation to compare with.
    fn by_definition(frames: &[Vec<f32>], t: usize, k: usize) -> (f32, f32) {
        let median = |mut v: Vec<f32>| {
            v.sort_by(f32::total_cmp);
            middle(&v)
        };
        let around = |at: usize, len: usize| at.saturating_sub(15)..(at + 16).min(len);
        let h = median(around(t, frames.len()).map(|i| frames[i][k]).collect());
        let p = median(frames[t][around(k, frames[t].len())].to_vec());
        shares(h, p)
    }

    #[test]
    fn streaming_medians_equal_the_definition_for_any_length() {
        for count in [1, 9, 16, 17, 31, 32, 70] {
            let mut state = 7u32;
            let frames: Vec<Vec<f32>> = (0..count)
                .map(|_| {
                    (0..50)
                        .map(|_| {
                            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            // Few distinct values, so ties and zeros occur.
                            (state >> 28) as f32
                        })
                        .collect()
                })
                .collect();
            let out = separate(&frames);
            assert_eq!(out.len(), count);
            for (t, (spectrum, h, p)) in out.iter().enumerate() {
                assert_eq!(spectrum, &frames[t], "frame {t} of {count}");
                for k in 0..50 {
                    assert_eq!((h[k], p[k]), by_definition(&frames, t, k), "{t}, {k}");
                }
            }
        }
    }

    #[test]
    fn masks_share_and_never_exceed_the_whole() {
        assert_eq!(shares(1.0, 0.0), (1.0, 0.0));
        assert_eq!(shares(0.0, 1e-20), (0.0, 1.0));
        assert_eq!(shares(0.0, 0.0), (0.0, 0.0));
        let (h, p) = shares(3.0, 3.0);
        assert!((h - 0.2).abs() < 1e-6 && (p - 0.2).abs() < 1e-6);
    }
}
