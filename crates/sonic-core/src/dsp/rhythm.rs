//! What can honestly be said about the rhythm of a passage.
//!
//! No bar of four is assumed, nor any metre. A passage gets the strongest
//! description its events support:
//!
//! 1. a **cycle** that keeps its length throughout, or one the listener marked:
//!    where in it the accents fall;
//! 2. a **pattern** that repeats without a cycle that can be pinned down: which
//!    delays recur, in a form that is the same at any speed (the scale
//!    transform of the autocorrelation; Holzapfel and Stylianou, 2011);
//! 3. a **gesture** of events that do not recur: how each wait compares with
//!    the one before, and how the accents move;
//! 4. or nothing, when there are hardly any events.

use std::f64::consts::PI;

use rustfft::{FftPlanner, num_complex::Complex64};

use super::streams::ONSET_BANDS;

/// Version of everything here. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "rhythm/1.0.0";

/// Points around a cycle: divisible by 2, 3, 4, 6, 8 and 12.
pub const PHASES: usize = 48;
/// Coefficients per band of a tempo-independent pattern.
const COEFFICIENTS: usize = 80;
/// Length of a tempo-independent pattern.
pub const PATTERN: usize = COEFFICIENTS * ONSET_BANDS;
/// Shortest and longest delay considered, in seconds.
const DELAYS: (f64, f64) = (0.2, 8.0);
/// Autocorrelation below which nothing recurs.
const MIN_RECURRENCE: f64 = 0.3;
/// A cycle recurs nearly as strongly as anything does,
const CYCLE_SHARE: f64 = 0.85;
/// still does so over half the passage,
const STEADY_SHARE: f64 = 0.6;
/// and fits into it this often.
const MIN_CYCLES: f64 = 4.0;
const MIN_EVENTS: usize = 4;
const MAX_EVENTS: usize = 512;
/// Onsets weaker than this are not events, in dB of rise summed over the bands.
/// Noise and drones reach 6 by chance; strokes start well above 20.
const MIN_ONSET: f64 = 8.0;

pub type Onsets = [f32; ONSET_BANDS];

/// Accents around one cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct Cycle {
    pub seconds: f64,
    /// Marked by the listener, so that it is known where it begins.
    pub marked: bool,
    /// Mean onset strength of each band around the cycle; the strongest is 1.
    pub accents: [[f32; PHASES]; ONSET_BANDS],
}

/// One step between events that do not recur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    /// Octaves by which this wait is longer than the one before.
    pub wait: f32,
    /// Change of each band's share of the accent.
    pub accent: [f32; ONSET_BANDS],
}

#[derive(Debug, Clone, PartialEq)]
pub enum Rhythm {
    Cycle(Box<Cycle>),
    /// Unit length; compare by product. All patterns are fairly alike, so the
    /// product orders them by likeness but is not a share of it.
    Pattern(Vec<f32>),
    /// Seconds of the events, and the steps between them.
    Gesture {
        events: Vec<f64>,
        steps: Vec<Step>,
    },
    TooFewEvents,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RhythmReading {
    pub rhythm: Rhythm,
    /// How strongly the passage recurs at its best delay, from 0 to 1.
    pub recurrence: f64,
}

/// The rhythm of `onsets`, `rate` times a second. `marked` is the length in
/// seconds of a cycle that starts with the passage, if the listener set one.
pub fn read(onsets: &[Onsets], rate: f64, marked: Option<f64>) -> RhythmReading {
    let steady = detrend(onsets, rate);
    let events = events(onsets, &steady, rate);
    // A cycle the listener marked may well have only two strokes.
    let least = if marked.is_some() { 1 } else { MIN_EVENTS };
    if events.len() < least {
        return RhythmReading {
            rhythm: Rhythm::TooFewEvents,
            recurrence: 0.0,
        };
    }
    let r = Recurrence::new(&steady);
    let peaks = r.peaks(rate);
    let best = peaks.iter().map(|p| p.1).fold(0.0, f64::max);
    let reading = |rhythm| RhythmReading {
        rhythm,
        recurrence: best.min(1.0),
    };
    if let Some(seconds) = marked.filter(|s| *s * rate >= 2.0) {
        return reading(Rhythm::Cycle(Box::new(cycle(
            onsets,
            seconds * rate,
            rate,
            true,
        ))));
    }
    // A few events agree at some delay by chance alone, so they must agree more.
    let needed = MIN_RECURRENCE.max(2.0 / (events.len() as f64).sqrt());
    if best < needed {
        return reading(gesture(onsets, &events, rate));
    }
    let shortest = peaks.iter().find(|p| p.1 >= CYCLE_SHARE * best);
    match shortest.and_then(|p| r.steady_delay(p.0, p.1)) {
        Some(delay) => reading(Rhythm::Cycle(Box::new(cycle(onsets, delay, rate, false)))),
        None => reading(Rhythm::Pattern(r.pattern(rate))),
    }
}

/// Onsets less their mean over a second around them.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn detrend(onsets: &[Onsets], rate: f64) -> Vec<[f64; ONSET_BANDS]> {
    let half = ((rate / 2.0).round() as usize).max(1);
    let mut sums = vec![[0.0; ONSET_BANDS]];
    for o in onsets {
        let last = sums[sums.len() - 1];
        sums.push(std::array::from_fn(|b| last[b] + f64::from(o[b])));
    }
    (0..onsets.len())
        .map(|i| {
            let (low, high) = (i.saturating_sub(half), (i + half + 1).min(onsets.len()));
            std::array::from_fn(|b| {
                f64::from(onsets[i][b]) - (sums[high][b] - sums[low][b]) / (high - low) as f64
            })
        })
        .collect()
}

/// Frames at which something sets in.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn events(onsets: &[Onsets], steady: &[[f64; ONSET_BANDS]], rate: f64) -> Vec<usize> {
    let strength: Vec<f64> = steady.iter().map(|o| o.iter().sum::<f64>()).collect();
    let square = strength.iter().map(|x| x * x).sum::<f64>() / strength.len().max(1) as f64;
    let least = square.sqrt().max(MIN_ONSET);
    let reach = ((0.06 * rate).round() as usize).max(1);
    let mut out: Vec<usize> = Vec::new();
    for i in 0..onsets.len() {
        let around = &strength[i.saturating_sub(reach)..(i + reach + 1).min(strength.len())];
        let highest = around.iter().all(|x| *x <= strength[i]);
        if strength[i] >= least && highest && out.last().is_none_or(|l| i - l > reach) {
            out.push(i);
            if out.len() == MAX_EVENTS {
                break;
            }
        }
    }
    out
}

/// Autocorrelation of the bands, up to half the passage, as shares of their
/// energy together.
struct Recurrence {
    bands: [Vec<f64>; ONSET_BANDS],
    /// Of all bands together.
    values: Vec<f64>,
}

impl Recurrence {
    /// Onsets are spread over two frames to each side first. Without that, a
    /// beat of 21.5 frames would match itself only every other time, and its
    /// double would seem to be the cycle.
    fn new(onsets: &[[f64; ONSET_BANDS]]) -> Self {
        let n = onsets.len();
        let x = |i: usize, band: usize| {
            [1.0, 4.0, 6.0, 4.0, 1.0]
                .iter()
                .enumerate()
                .filter_map(|(k, w)| Some(w * onsets.get((i + k).checked_sub(2)?)?[band]))
                .sum::<f64>()
                / 16.0
        };
        let size = (n + n / 2 + 1).next_power_of_two();
        let mut planner = FftPlanner::new();
        let (forward, back) = (
            planner.plan_fft_forward(size),
            planner.plan_fft_inverse(size),
        );
        let mut bands: [Vec<f64>; ONSET_BANDS] = std::array::from_fn(|band| {
            let mut f = vec![Complex64::default(); size];
            for (i, c) in f[..n].iter_mut().enumerate() {
                c.re = x(i, band);
            }
            forward.process(&mut f);
            for c in &mut f {
                *c = Complex64::new(c.norm_sqr(), 0.0);
            }
            back.process(&mut f);
            let lags = f[..=n / 2].iter().enumerate();
            lags.map(|(lag, c)| c.re / (n - lag) as f64).collect()
        });
        let energy = bands.iter().map(|b| b[0]).sum::<f64>().max(1e-12);
        for value in bands.iter_mut().flatten() {
            *value /= energy;
        }
        let values = (0..=n / 2)
            .map(|lag| bands.iter().map(|b| b[lag]).sum())
            .collect();
        Self { bands, values }
    }

    /// Delays in frames at which the passage resembles itself, with how much.
    fn peaks(&self, rate: f64) -> Vec<(f64, f64)> {
        (1..self.values.len().saturating_sub(1))
            .filter(|&i| (DELAYS.0..=DELAYS.1).contains(&(i as f64 / rate)))
            .filter_map(|i| self.peak(i))
            .collect()
    }

    /// The peak at frame `i`, between frames, if there is one.
    fn peak(&self, i: usize) -> Option<(f64, f64)> {
        let [y0, y1, y2] = [
            self.values[i - 1],
            *self.values.get(i)?,
            *self.values.get(i + 1)?,
        ];
        if y1 <= y0 || y1 < y2 {
            return None;
        }
        let offset = 0.5 * (y0 - y2) / (y0 - 2.0 * y1 + y2);
        Some((i as f64 + offset, y1 - 0.25 * (y0 - y2) * offset))
    }

    /// Follow a delay through its multiples, up to half the passage. Returns it
    /// more exactly, or `None` if the passage does not keep to it.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn steady_delay(&self, delay: f64, strength: f64) -> Option<f64> {
        let longest = (self.values.len() - 2) as f64;
        if longest * 2.0 < MIN_CYCLES * delay {
            return None;
        }
        let (mut exact, mut multiple) = (delay, 1.0);
        while exact * (multiple + 1.0) <= longest {
            multiple += 1.0;
            let at = (exact * multiple).round() as usize;
            let reach = ((0.04 * exact) as usize).max(1);
            let found = (at.saturating_sub(reach)..=at + reach)
                .filter(|i| (1..self.values.len() - 1).contains(i))
                .filter_map(|i| self.peak(i))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|p| p.1 >= STEADY_SHARE * strength)?;
            exact = found.0 / multiple;
        }
        Some(exact)
    }

    /// Magnitudes of the scale transform of each band: a change of speed only
    /// shifts the delays on a logarithmic axis, which leaves them as they are.
    /// The bands stay apart, as metres differ in what each of them does.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn pattern(&self, rate: f64) -> Vec<f32> {
        const POINTS: usize = 1024;
        let longest = (self.values.len() - 1) as f64 / rate;
        let (low, high) = ((DELAYS.0 / 2.0).ln(), DELAYS.1.min(longest).ln());
        let share = |k: usize| (k as f64 + 0.5) / POINTS as f64;
        // Fades at both ends, over which a change of speed moves things.
        let fades: Vec<f64> = (0..POINTS).map(|k| (PI * share(k)).sin().powi(2)).collect();
        let total: f64 = fades.iter().sum();
        let fft = FftPlanner::new().plan_fft_forward(POINTS);
        let mut out = Vec::with_capacity(PATTERN);
        for band in &self.bands {
            let values: Vec<f64> = (0..POINTS)
                .map(|k| {
                    let seconds = (low + share(k) * (high - low)).exp();
                    let at = seconds * rate;
                    let i = (at as usize).min(band.len() - 2);
                    (band[i] + (at - i as f64) * (band[i + 1] - band[i])) * seconds.sqrt()
                })
                .collect();
            // Less the mean, or the fade itself would be most of the result.
            let mean = values.iter().zip(&fades).map(|(v, f)| v * f).sum::<f64>() / total;
            let windowed = values
                .iter()
                .zip(&fades)
                .map(|(v, f)| Complex64::new((v - mean) * f, 0.0));
            let mut x: Vec<Complex64> = windowed.collect();
            fft.process(&mut x);
            out.extend(x[1..=COEFFICIENTS].iter().map(|c| c.norm()));
        }
        let norm = out.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-12);
        out.iter().map(|v| (v / norm) as f32).collect()
    }
}

/// Average the passage over cycles of `frames`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn cycle(onsets: &[Onsets], frames: f64, rate: f64, marked: bool) -> Cycle {
    let mut sums = [[0.0f64; PHASES]; ONSET_BANDS];
    let mut counts = [0.0f64; PHASES];
    let step = frames / PHASES as f64;
    let mut k = 0usize;
    // Each phase takes in all frames nearer to it than to its neighbours, so no
    // onset falls between two of them in a long cycle.
    let within = (step.ceil() as usize).max(1);
    while ((k + 1) as f64) * step <= onsets.len() as f64 + 1e-6 {
        for part in 0..within {
            let at = (k as f64 - 0.5 + (part as f64 + 0.5) / within as f64) * step;
            let at = at.clamp(0.0, (onsets.len() - 1) as f64);
            let (i, share) = (at as usize, at.fract());
            let next = (i + 1).min(onsets.len() - 1);
            for (sum, (a, b)) in sums.iter_mut().zip(onsets[i].iter().zip(&onsets[next])) {
                sum[k % PHASES] += f64::from(*a) * (1.0 - share) + f64::from(*b) * share;
            }
            counts[k % PHASES] += 1.0;
        }
        k += 1;
    }
    for sum in &mut sums {
        for (s, n) in sum.iter_mut().zip(&counts) {
            *s /= n.max(1.0);
        }
    }
    let top = sums.iter().flatten().copied().fold(1e-9, f64::max);
    Cycle {
        seconds: frames / rate,
        marked,
        accents: sums.map(|band| band.map(|x| (x / top) as f32)),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn gesture(onsets: &[Onsets], events: &[usize], rate: f64) -> Rhythm {
    let share = |i: usize| {
        let total = onsets[i].iter().sum::<f32>().max(1e-9);
        onsets[i].map(|x| x / total)
    };
    let steps = events
        .windows(3)
        .map(|e| {
            let (before, after) = (share(e[1]), share(e[2]));
            Step {
                wait: ((e[2] - e[1]) as f64 / (e[1] - e[0]) as f64).log2() as f32,
                accent: std::array::from_fn(|b| after[b] - before[b]),
            }
        })
        .collect();
    Rhythm::Gesture {
        events: events.iter().map(|e| *e as f64 / rate).collect(),
        steps,
    }
}

/// How alike two cycles are, from −1 to 1. Unless both beginnings are known,
/// the best rotation counts, since where a cycle begins is a guess.
pub fn cycle_similarity(a: &Cycle, b: &Cycle) -> f64 {
    // Accents a phase apart still count as nearly the same, and what a band does
    // all the time says nothing about the cycle.
    let level = |c: &Cycle| {
        c.accents.map(|band| {
            let mean = band.iter().map(|x| f64::from(*x)).sum::<f64>() / PHASES as f64;
            std::array::from_fn(|i| {
                let near = |d: usize| f64::from(band[(i + PHASES + d - 2) % PHASES]) - mean;
                (near(0) + 4.0 * near(1) + 6.0 * near(2) + 4.0 * near(3) + near(4)) / 16.0
            })
        })
    };
    let (x, y) = (level(a), level(b));
    let energy = |v: &[[f64; PHASES]; ONSET_BANDS]| v.iter().flatten().map(|x| x * x).sum::<f64>();
    let norm = (energy(&x) * energy(&y)).sqrt().max(1e-12);
    let turns = if a.marked && b.marked { 1 } else { PHASES };
    (0..turns)
        .map(|turn| {
            let product = |(p, q): (&[f64; PHASES], &[f64; PHASES])| -> f64 {
                (0..PHASES).map(|i| p[i] * q[(i + turn) % PHASES]).sum()
            };
            x.iter().zip(&y).map(product).sum::<f64>() / norm
        })
        .fold(-1.0, f64::max)
}

/// Mean cost per step of the cheapest alignment of two gestures (dynamic time
/// warping): 0 for the same gesture at any speed.
pub fn gesture_distance(a: &[Step], b: &[Step]) -> Option<f64> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let cost = |p: &Step, q: &Step| {
        let accent = p.accent.iter().zip(&q.accent).map(|(x, y)| (x - y).powi(2));
        f64::from((p.wait - q.wait).powi(2) + accent.sum::<f32>()).sqrt()
    };
    // Cost so far and steps taken, for the row before and this one.
    let mut before = vec![(f64::INFINITY, 0.0); b.len() + 1];
    before[0] = (0.0, 0.0);
    for p in a {
        let mut row = vec![(f64::INFINITY, 0.0); b.len() + 1];
        for (j, q) in b.iter().enumerate() {
            let from = [before[j], before[j + 1], row[j]];
            let least = from
                .into_iter()
                .fold((f64::INFINITY, 0.0), |m, x| if x.0 < m.0 { x } else { m });
            row[j + 1] = (least.0 + cost(p, q), least.1 + 1.0);
        }
        before = row;
    }
    let (total, steps) = before[b.len()];
    Some(total / steps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::spectral::{SpectralAnalyzer, SpectralConfig};
    use crate::dsp::synth;

    const SR: u32 = 22_050;

    fn heard(signal: &[f32]) -> (Vec<Onsets>, f64) {
        let mut a = SpectralAnalyzer::new(SpectralConfig::default());
        a.push(signal);
        (a.band_onsets().to_vec(), a.frame_rate())
    }

    /// A stroke at each time: `l`ow, `m`iddle or `h`igh.
    fn strokes(seconds: f64, at: &[(f64, char)]) -> Vec<f32> {
        let mut out = synth::white_noise(SR, seconds, 0.000_5, 9);
        for (t, kind) in at {
            let hz = match kind {
                'l' => 70.0,
                'm' => 900.0,
                _ => 7000.0,
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let start = (t * f64::from(SR)) as usize;
            for (i, x) in out.iter_mut().skip(start).take(3000).enumerate() {
                let s = i as f64 / f64::from(SR);
                #[allow(clippy::cast_possible_truncation)]
                let stroke = (0.5 * (-s * 30.0).exp() * (2.0 * PI * hz * s).sin()) as f32;
                *x += stroke;
            }
        }
        out
    }

    /// One stroke per beat of a cycle; a dot is a rest.
    fn metre(pattern: &str, beat: f64, seconds: f64) -> Vec<f32> {
        let kinds: Vec<char> = pattern.chars().collect();
        let at: Vec<(f64, char)> = (0..1000usize)
            .map(|i| (i as f64 * beat, kinds[i % kinds.len()]))
            .filter(|(t, kind)| *t < seconds && *kind != '.')
            .collect();
        strokes(seconds, &at)
    }

    fn reading(signal: &[f32]) -> RhythmReading {
        let (onsets, rate) = heard(signal);
        read(&onsets, rate, None)
    }

    fn cycle_of(signal: &[f32]) -> Cycle {
        match reading(signal).rhythm {
            Rhythm::Cycle(c) => *c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn cycles_of_seven_five_and_three_keep_their_own_length() {
        // As Misra Chapu (3+2+2), Khanda Chapu (2+3) and Rupaka are counted.
        // And a single beat of 21.5 frames is not taken for two.
        let single = ("m", 0.5);
        for (pattern, beat) in [("lhhmhmh", 0.27), ("lhmhh", 0.31), ("lmh", 0.4), single] {
            let c = cycle_of(&metre(pattern, beat, 30.0));
            let expected = beat * pattern.len() as f64;
            assert!(
                (c.seconds - expected).abs() < 0.01,
                "{pattern}: {}",
                c.seconds
            );
            assert!(!c.marked);
        }
    }

    #[test]
    fn a_cycle_is_recognized_at_another_speed_and_told_from_another_metre() {
        let seven = cycle_of(&metre("lhhmhmh", 0.27, 30.0));
        let faster = cycle_of(&metre("lhhmhmh", 0.21, 30.0));
        let grouped = cycle_of(&metre("lhmhmhh", 0.27, 30.0));
        let five = cycle_of(&metre("lhmhh", 0.31, 30.0));
        let same = cycle_similarity(&seven, &faster);
        assert!(same > 0.8, "{same}");
        for other in [&five, &grouped] {
            let s = cycle_similarity(&seven, other);
            assert!(s < same - 0.1, "{s} against {same}");
        }
    }

    #[test]
    fn a_pattern_is_closest_to_itself_at_another_speed() {
        let pattern = |signal: &[f32]| {
            let (onsets, rate) = heard(signal);
            Recurrence::new(&detrend(&onsets, rate)).pattern(rate)
        };
        let like = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        let metres = ["lhmhh", "lhhmhmh", "lhhmhhhmh", "l.hhm.h.", "lhmhhm.h.h."];
        let all = |beat| metres.map(|m| pattern(&metre(m, beat, 30.0)));
        let (slow, fast) = (all(0.23), all(0.19));
        for (i, a) in slow.iter().enumerate() {
            let order = |x: &usize, y: &usize| like(a, &fast[*x]).total_cmp(&like(a, &fast[*y]));
            let nearest = (0..metres.len()).max_by(order).unwrap();
            assert_eq!(metres[nearest], metres[i]);
        }
    }

    /// Waits that never recur, and the same gesture slower.
    fn irregular(speed: f64) -> Vec<f32> {
        let waits = [
            0.31, 0.83, 0.47, 1.31, 0.23, 0.67, 1.73, 0.37, 1.09, 0.53, 0.29, 1.51,
        ];
        let mut t = 0.3;
        let at: Vec<(f64, char)> = waits
            .iter()
            .zip("lhmhlmhlhmlh".chars())
            .map(|(w, c)| {
                t += w * speed;
                (t, c)
            })
            .collect();
        strokes(t + 1.0, &at)
    }

    #[test]
    fn events_that_do_not_recur_are_a_gesture_at_any_speed() {
        let steps = |signal: &[f32]| match reading(signal).rhythm {
            Rhythm::Gesture { events, steps } => {
                assert_eq!(events.len(), 12, "{events:?}");
                steps
            }
            other => panic!("{other:?}"),
        };
        let (a, slower) = (steps(&irregular(1.0)), steps(&irregular(1.3)));
        let mut backwards = a.clone();
        backwards.reverse();
        let same = gesture_distance(&a, &slower).unwrap();
        assert!(same < 0.25, "{same}");
        assert!(gesture_distance(&a, &backwards).unwrap() > 2.0 * same);
        assert_eq!(gesture_distance(&a, &[]), None);
    }

    #[test]
    fn a_marked_cycle_is_taken_as_given_and_starts_where_it_was_marked() {
        let (onsets, rate) = heard(&metre("hhhl", 0.5, 20.0));
        let RhythmReading {
            rhythm: Rhythm::Cycle(c),
            ..
        } = read(&onsets, rate, Some(2.0))
        else {
            panic!("no cycle");
        };
        assert!(c.marked && (c.seconds - 2.0).abs() < 1e-9);
        let low = &c.accents[0];
        let strongest = (0..PHASES)
            .max_by(|a, b| low[*a].total_cmp(&low[*b]))
            .unwrap();
        assert!(strongest.abs_diff(36) <= 2, "{strongest}");
    }

    #[test]
    fn silence_noise_and_a_held_tone_have_no_rhythm() {
        for signal in [
            synth::silence(SR, 20.0),
            synth::sine(SR, 20.0, 440.0, 0.5),
            synth::white_noise(SR, 20.0, 0.5, 4),
            synth::chirp(SR, 20.0, 100.0, 8000.0, 0.5),
            Vec::new(),
        ] {
            assert_eq!(reading(&signal).rhythm, Rhythm::TooFewEvents);
        }
    }

    #[test]
    fn a_tempo_that_drifts_is_not_given_one_cycle() {
        let mut t = 0.0;
        let at: Vec<(f64, char)> = "lhhmhmh"
            .chars()
            .cycle()
            .take(120)
            .enumerate()
            .map(|(i, c)| {
                t += 0.2 + 0.001_5 * i as f64;
                (t, c)
            })
            .collect();
        let r = reading(&strokes(t + 1.0, &at));
        assert!(!matches!(r.rhythm, Rhythm::Cycle(_)), "{r:?}");
    }
}
