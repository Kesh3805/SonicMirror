//! Where a recording changes, and where it returns to something.
//!
//! Both compare moments by timbre, level and harmony together, at two moments a
//! second. Every value is taken relative to the recording's own average, so what
//! never changes cannot look like a repeat of itself.
//!
//! The full similarity matrix is never stored. Novelty and repeats are computed
//! from the vectors, and the matrix is only sampled when it is to be seen.

use super::streams::{RATE, Streams};

/// Version of everything here. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "structure/1.0.0";

/// Stream frames per moment, for recordings up to [`MAX_MOMENTS`] long.
const POOL: usize = 5;
/// Longer recordings are pooled further, to keep comparing all pairs quick.
const MAX_MOMENTS: usize = 8192;
/// Extent of the novelty kernel to each side, in seconds.
const KERNEL_SECONDS: f64 = 8.0;
/// Boundaries are at least this far apart, and from either end.
const MIN_SECTION_SECONDS: f64 = 4.0;
/// Novelty that a boundary needs at least; 1 is a change to something unrelated.
const MIN_NOVELTY: f32 = 0.15;
/// Shortest repeat, in seconds.
const MIN_REPEAT_SECONDS: f64 = 8.0;
/// Mean similarity of a repeat.
const MIN_SIMILARITY: f32 = 0.7;
/// Most repeats reported.
const MAX_REPEATS: usize = 6;
const TEXTURES: usize = 13;
const DIMENSIONS: usize = TEXTURES + 12;

/// Moments of a recording as vectors of at most unit length: the similarity of
/// two is their product, from −1 to 1. A moment like the average is near zero.
#[derive(Debug, Clone)]
pub struct Moments {
    vectors: Vec<[f32; DIMENSIONS]>,
    seconds: f64,
}

/// A stretch that is heard more than once.
#[derive(Debug, Clone, PartialEq)]
pub struct Repeat {
    /// Every time it starts, in seconds and in order.
    pub starts: Vec<f64>,
    /// How long it is.
    pub seconds: f64,
    /// Mean similarity with the closest return, up to 1.
    pub similarity: f32,
}

/// Subtract the mean of each dimension, and divide by its spread if `scale`
/// gives the least spread that counts; then shorten what exceeds `reach`.
fn relative<const N: usize>(rows: &mut [Option<[f32; N]>], least: Option<f32>, reach: f32) {
    let n = rows.iter().flatten().count().max(1) as f32;
    for d in 0..N {
        let mean = rows.iter().flatten().map(|r| r[d]).sum::<f32>() / n;
        let squares = rows.iter().flatten().map(|r| (r[d] - mean).powi(2));
        let spread = (squares.sum::<f32>() / n).sqrt();
        let by = least.map_or(1.0, |least| spread.max(least));
        for r in rows.iter_mut().flatten() {
            r[d] = (r[d] - mean) / by;
        }
    }
    for r in rows.iter_mut().flatten() {
        let norm = r.iter().map(|x| x * x).sum::<f32>().sqrt().max(reach);
        *r = r.map(|x| x / norm * std::f32::consts::FRAC_1_SQRT_2);
    }
}

/// Mean of the values there are in each group of `pool`.
fn pooled<const N: usize>(rows: &[Option<[f32; N]>], pool: usize) -> Vec<Option<[f32; N]>> {
    rows.chunks(pool)
        .map(|chunk| {
            let n = chunk.iter().flatten().count();
            (2 * n >= chunk.len()).then(|| {
                std::array::from_fn(|d| {
                    chunk.iter().flatten().map(|r| r[d]).sum::<f32>() / n as f32
                })
            })
        })
        .collect()
}

impl Moments {
    pub fn new(streams: &Streams) -> Self {
        let pool = POOL.max(streams.frames().div_ceil(MAX_MOMENTS));
        let texture: Vec<Option<[f32; TEXTURES]>> = streams
            .timbre()
            .iter()
            .zip(streams.level().values())
            .map(|(t, level)| {
                let (t, level) = (t.as_ref()?, level?);
                Some(std::array::from_fn(
                    |i| if i == 0 { level } else { t[i - 1] },
                ))
            })
            .collect();
        let mut texture = pooled(&texture, pool);
        let mut harmony = pooled(&streams.chroma(), pool);
        relative(&mut texture, Some(1.0), 1.5);
        relative(&mut harmony, None, 0.2);
        let vectors = texture
            .iter()
            .zip(&harmony)
            .map(|(t, h)| {
                let (t, h) = (t.unwrap_or([0.0; TEXTURES]), h.unwrap_or([0.0; 12]));
                std::array::from_fn(|i| if i < TEXTURES { t[i] } else { h[i - TEXTURES] })
            })
            .collect();
        Self {
            vectors,
            seconds: pool as f64 / f64::from(RATE),
        }
    }

    pub fn len(&self) -> usize {
        self.vectors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.vectors.is_empty()
    }

    /// Seconds from one moment to the next.
    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    fn similarity(&self, a: usize, b: usize) -> f32 {
        self.vectors[a]
            .iter()
            .zip(&self.vectors[b])
            .map(|(x, y)| x * y)
            .sum()
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn count(&self, seconds: f64) -> usize {
        ((seconds / self.seconds).round() as usize).max(1)
    }

    /// Foote's novelty (2000) between each moment and the one before it: the
    /// likeness within what came before and within what follows, less that
    /// between the two, under a Gaussian taper.
    ///
    /// Similarities are products and the taper separates, so the checkerboard
    /// kernel comes to half the squared distance between the two tapered means.
    /// `None` too close to either end.
    pub fn novelty(&self) -> Vec<Option<f32>> {
        let half = self.count(KERNEL_SECONDS);
        let least = self.count(MIN_SECTION_SECONDS);
        let taper: Vec<f32> = (0..half)
            .map(|d| (-2.0 * ((d as f32 + 0.5) / half as f32).powi(2)).exp())
            .collect();
        let mean = |side: &mut dyn Iterator<Item = &[f32; DIMENSIONS]>| {
            let (mut sum, mut weight) = ([0.0; DIMENSIONS], 0.0);
            for (v, w) in side.zip(&taper) {
                weight += w;
                for (s, x) in sum.iter_mut().zip(v) {
                    *s += w * x;
                }
            }
            sum.map(|s| s / weight)
        };
        (0..self.len())
            .map(|i| {
                if i < least || self.len() - i < least {
                    return None;
                }
                let before = mean(&mut self.vectors[..i].iter().rev());
                let after = mean(&mut self.vectors[i..].iter());
                let squares = before.iter().zip(&after).map(|(a, b)| (a - b).powi(2));
                Some(squares.sum::<f32>() / 2.0)
            })
            .collect()
    }

    /// Seconds at which the recording clearly changes.
    pub fn boundaries(&self) -> Vec<f64> {
        let novelty = self.novelty();
        let reach = self.count(MIN_SECTION_SECONDS);
        let known: Vec<f32> = novelty.iter().flatten().copied().collect();
        let n = known.len().max(1) as f32;
        let mean = known.iter().sum::<f32>() / n;
        let spread = (known.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / n).sqrt();
        let least = (mean + spread).max(MIN_NOVELTY);
        (0..novelty.len())
            .filter(|&i| {
                let around = &novelty[i.saturating_sub(reach)..(i + reach + 1).min(novelty.len())];
                let first = i.min(reach);
                novelty[i].is_some_and(|x| {
                    x >= least
                        && around
                            .iter()
                            .enumerate()
                            .all(|(k, y)| y.is_none_or(|y| y < x || (k >= first && y <= x)))
                })
            })
            .map(|i| i as f64 * self.seconds)
            .collect()
    }

    /// Stretches that return, the most of the recording first.
    pub fn repeats(&self) -> Vec<Repeat> {
        let window = self.count(MIN_REPEAT_SECONDS);
        let n = self.len();
        // Runs along the diagonals: start, delay, length, summed similarity.
        let mut runs: Vec<(usize, usize, usize, f32)> = Vec::new();
        for delay in window..n.saturating_sub(window - 1) {
            let line: Vec<f32> = (0..n - delay)
                .map(|i| self.similarity(i, i + delay))
                .collect();
            let mut sum: f32 = line[..window].iter().sum();
            let mut start = None;
            for i in 0..=line.len() - window {
                if i > 0 {
                    sum += line[i + window - 1] - line[i - 1];
                }
                let holds = sum >= MIN_SIMILARITY * window as f32;
                if holds && start.is_none() {
                    start = Some(i);
                }
                let last = i == line.len() - window;
                if let Some(from) = start.filter(|_| !holds || last) {
                    let to = if holds { i + window } else { i - 1 + window };
                    // The window reaches over unlike moments at either end.
                    let alike = |s: &f32| *s >= MIN_SIMILARITY;
                    let first = line[from..to].iter().position(alike).unwrap_or(0);
                    let past = line[from..to].iter().rposition(alike).map_or(0, |p| p + 1);
                    // A stretch cannot run into its own return.
                    let length = past.saturating_sub(first).min(delay);
                    if length >= window {
                        let from = from + first;
                        let sum = line[from..from + length].iter().sum();
                        runs.push((from, delay, length, sum));
                    }
                    start = None;
                }
            }
            if runs.len() > 4096 {
                runs.sort_by(|a, b| b.3.total_cmp(&a.3));
                runs.truncate(1024);
            }
        }
        runs.sort_by(|a, b| b.3.total_cmp(&a.3).then(a.cmp_key().cmp(&b.cmp_key())));
        let mut covered = vec![false; n];
        let mut out = Vec::new();
        for (from, delay, length, sum) in runs {
            let taken = |start: usize| {
                covered[start..start + length]
                    .iter()
                    .filter(|c| **c)
                    .count()
                    * 4
                    > length
            };
            if taken(from) || taken(from + delay) {
                continue;
            }
            let heard = self.occurrences(from, length);
            for start in &heard {
                covered[*start..start + length].fill(true);
            }
            out.push(Repeat {
                starts: heard.iter().map(|s| *s as f64 * self.seconds).collect(),
                seconds: length as f64 * self.seconds,
                similarity: (sum / length as f32).min(1.0),
            });
            if out.len() == MAX_REPEATS {
                break;
            }
        }
        out
    }

    /// Everywhere the stretch from `from` is heard, itself included, in order
    /// and without overlap.
    fn occurrences(&self, from: usize, length: usize) -> Vec<usize> {
        let mut found: Vec<(usize, f32)> = (0..=self.len() - length)
            .filter(|s| s.abs_diff(from) >= length)
            .map(|s| {
                let like = |k| self.similarity(from + k, s + k);
                (s, (0..length).map(like).sum::<f32>())
            })
            .filter(|(_, sum)| *sum >= MIN_SIMILARITY * length as f32)
            .collect();
        found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut out = vec![from];
        for (s, _) in found {
            if out.iter().all(|o| s.abs_diff(*o) >= length) {
                out.push(s);
            }
        }
        out.sort_unstable();
        out
    }

    /// The similarity matrix at no more than `size` × `size`, row by row: 0 for
    /// unrelated or opposite moments, 255 for equal ones.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn matrix(&self, size: usize) -> (usize, Vec<u8>) {
        let n = self.len().min(size);
        let cells: Vec<[f32; DIMENSIONS]> = (0..n)
            .map(|i| {
                let part = &self.vectors[i * self.len() / n..(i + 1) * self.len() / n];
                std::array::from_fn(|d| part.iter().map(|v| v[d]).sum::<f32>() / part.len() as f32)
            })
            .collect();
        let mut out = Vec::with_capacity(n * n);
        for a in &cells {
            for b in &cells {
                let s: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
                out.push((s.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
        }
        (n, out)
    }
}

/// Ties are broken by position, so that equal input gives equal output.
trait RunKey {
    fn cmp_key(&self) -> (usize, usize);
}

impl RunKey for (usize, usize, usize, f32) {
    fn cmp_key(&self) -> (usize, usize) {
        (self.0, self.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::streams::StreamsBuilder;
    use crate::dsp::synth;
    use crate::dsp::tonal::tests::{SR, chord};

    fn moments(signal: &[f32]) -> Moments {
        let mut b = StreamsBuilder::new(SR);
        b.push(signal);
        Moments::new(&b.finish(&[], 43.0).0)
    }

    /// Eight chords of 1.5 s each, transposed by `by`.
    fn verse(by: i32) -> Vec<f32> {
        [
            [0, 4, 7],
            [9, 0, 4],
            [5, 9, 0],
            [7, 11, 2],
            [4, 7, 11],
            [2, 5, 9],
            [10, 2, 5],
            [3, 7, 10],
        ]
        .iter()
        .flat_map(|c| chord(1.5, &c.map(|n| 48 + (n + by).rem_euclid(12))))
        .collect()
    }

    #[test]
    fn a_change_of_sound_is_a_boundary_where_it_happens() {
        let mut s = verse(0);
        s.extend(synth::white_noise(SR, 12.0, 0.2, 5));
        s.extend(verse(0));
        let found = moments(&s).boundaries();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            (found[0] - 12.0).abs() <= 0.5 && (found[1] - 24.0).abs() <= 0.5,
            "{found:?}"
        );
    }

    #[test]
    fn a_verse_that_returns_is_found_with_every_return() {
        let mut s = verse(0);
        s.extend(synth::white_noise(SR, 14.0, 0.2, 5));
        s.extend(verse(0));
        s.extend(synth::chirp(SR, 14.0, 200.0, 5000.0, 0.3));
        s.extend(verse(0));
        let found = moments(&s).repeats();
        let verse = &found[0];
        assert!((verse.seconds - 12.0).abs() <= 1.5, "{found:?}");
        assert_eq!(verse.starts.len(), 3, "{found:?}");
        for (at, expected) in verse.starts.iter().zip([0.0, 26.0, 52.0]) {
            assert!((at - expected).abs() <= 1.0, "{found:?}");
        }
        assert!(verse.similarity > 0.9 && verse.similarity <= 1.0);
    }

    #[test]
    fn what_never_changes_has_neither_boundaries_nor_repeats() {
        for signal in [
            synth::silence(SR, 40.0),
            synth::sine(SR, 40.0, 220.0, 0.4),
            synth::white_noise(SR, 40.0, 0.3, 2),
            synth::sine(SR, 0.3, 220.0, 0.4),
            Vec::new(),
        ] {
            let m = moments(&signal);
            assert!(m.boundaries().is_empty(), "{:?}", m.boundaries());
            assert!(m.repeats().is_empty(), "{:?}", m.repeats());
        }
        // A sweep changes all the time and returns to nothing.
        let sweep = moments(&synth::chirp(SR, 40.0, 100.0, 8000.0, 0.4));
        assert!(sweep.repeats().is_empty(), "{:?}", sweep.repeats());
    }

    #[test]
    fn novelty_equals_the_checkerboard_kernel_on_the_matrix() {
        let mut s = verse(0);
        s.extend(verse(6));
        let m = moments(&s);
        let half = m.count(KERNEL_SECONDS);
        let taper = |d: usize| (-2.0 * ((d as f32 + 0.5) / half as f32).powi(2)).exp();
        let i = 24;
        let side = |k: usize, after: bool| if after { i + k } else { i - 1 - k };
        let block = |x: bool, y: bool| {
            let (mut sum, mut weight) = (0.0, 0.0);
            for a in (0..half).filter(|a| x && i + a < m.len() || !x && *a < i) {
                for b in (0..half).filter(|b| y && i + b < m.len() || !y && *b < i) {
                    let w = taper(a) * taper(b);
                    sum += w * m.similarity(side(a, x), side(b, y));
                    weight += w;
                }
            }
            sum / weight
        };
        let expected = f32::midpoint(block(false, false), block(true, true)) - block(false, true);
        assert!((m.novelty()[i].unwrap() - expected).abs() < 1e-4);
    }

    #[test]
    fn the_matrix_is_bounded_symmetric_and_brightest_on_its_diagonal() {
        let m = moments(&verse(0));
        let (n, cells) = m.matrix(10);
        assert_eq!((n, cells.len()), (10, 100));
        for a in 0..n {
            for b in 0..n {
                assert_eq!(cells[a * n + b], cells[b * n + a]);
                assert!(cells[a * n + b] <= cells[a * n + a].max(cells[b * n + b]));
            }
        }
        assert_eq!(moments(&[]).matrix(10), (0, Vec::new()));
    }
}
