//! Lining up two versions of the same recording, and the evidence that it
//! worked.
//!
//! The simplest transform is fitted: a constant lag, a constant gain, a
//! polarity and, only when asked for, a constant speed difference. It is
//! fitted on every other block and then has to hold on the blocks it has not
//! seen. Nothing is warped to make two different performances fit.
//!
//! Coherence is deliberately not the test. It stays at 1 under any
//! equalization, and says nothing about a quarter-sample error that already
//! leaves a −4 dB residue at 20 kHz. What is tested is whether the lag stays
//! put, block after block.

// Sample positions move between signed, unsigned and real numbers throughout,
// all far below 2^52.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;
use serde::Serialize;

use crate::dsp::resample::MonoResampler;
use crate::levels::Stretch;

/// Version of the method. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "alignment/1.0.0";

/// Largest lag searched, in seconds.
pub const MAX_LAG_SECONDS: f64 = 30.0;
/// Rate of the coarse search over the whole stretch.
const COARSE_RATE: u32 = 6_000;
/// How far a block may lie from the coarse lag, in seconds. Covers 100 ppm of
/// drift over five minutes.
const LOCAL_SECONDS: f64 = 0.04;
/// Two candidate lags this close in height cannot be told apart.
const AMBIGUOUS: f64 = 0.97;
/// Blocks below this level carry too little signal to judge.
const QUIET: f64 = 1e-3;
/// A block belongs to the fit when it correlates at least this much, ...
const MIN_CORRELATION: f64 = 0.5;
/// ... its cross-spectral phase agrees on one delay, ...
const MIN_PHASE_AGREEMENT: f64 = 0.35;
/// ... and that delay is this close to the model, in samples.
const MAX_LAG_ERROR: f64 = 0.5;
/// Fewest blocks that must hold on each side of the split.
const MIN_BLOCKS: usize = 3;
/// Share of the held-out blocks with signal that must hold.
const MIN_HELD_OUT: f64 = 0.5;

/// Why the recordings are not treated as aligned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Withheld {
    /// Fewer blocks with signal than a fit and its check need.
    TooShort,
    /// No lag makes the recordings resemble each other.
    Unrelated,
    /// Several lags fit equally well, as in music that repeats exactly.
    Ambiguous,
    /// One runs at a slightly different speed; correcting that is opt-in.
    Drift,
    /// The lag wanders, as between two performances.
    Unsteady,
}

/// What one block says about the model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub start_ms: f64,
    /// Not used in the fit.
    pub held_out: bool,
    /// Both recordings have signal here.
    pub audible: bool,
    pub correlation: f64,
    pub lag_error_samples: f64,
    /// Energy left after subtraction, relative to the first recording.
    pub residual_db: Option<f64>,
    /// The model holds here.
    pub holds: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Alignment {
    pub algorithm_version: &'static str,
    pub sample_rate_hz: u32,
    /// Absent when the model held where it had not been fitted.
    pub withheld: Option<Withheld>,
    /// Position in B of the moment at the start of the stretch, minus its
    /// position in A.
    pub offset_ms: f64,
    pub gain_db: f64,
    pub inverted: bool,
    /// Speed of B relative to A that was corrected for, in parts per million.
    pub drift_ppm: f64,
    /// The same, as measured, whether corrected or not.
    pub measured_drift_ppm: Option<f64>,
    /// Spread of the lag over the held-out blocks, in samples.
    pub lag_spread_samples: Option<f64>,
    /// Height of the best competing lag, relative to the chosen one.
    pub ambiguity: f64,
    /// What was examined, in A's time.
    pub examined: Stretch,
    /// Where the model holds. Empty when withheld.
    pub validated: Vec<Stretch>,
    pub validated_ms: f64,
    pub blocks: Vec<Block>,
}

/// Two mono recordings at one rate. `b` may begin before `a` does.
#[derive(Debug)]
pub struct Take<'a> {
    pub a: &'a [f32],
    pub b: &'a [f32],
    pub sample_rate: u32,
    /// Track positions of the first samples.
    pub a_start_ms: f64,
    pub b_start_ms: f64,
}

/// The fitted transform, applied to B: what it would be if it were A.
#[derive(Debug)]
pub struct Aligned {
    pub alignment: Alignment,
    /// B on A's timeline, with gain and polarity undone. Same length as A.
    pub b: Vec<f32>,
}

/// `b(n + lag + drift·n) ≈ ±gain · a(n)`, in samples.
#[derive(Debug, Clone, Copy)]
struct Model {
    lag: f64,
    drift: f64,
}

/// Align `b` to `a`. `allow_drift` lets the model include a constant speed
/// difference.
pub fn align(take: &Take, allow_drift: bool) -> Aligned {
    let rate = f64::from(take.sample_rate);
    let size = take.sample_rate as usize; // one second
    let count = take.a.len() / size;
    let between = (take.a_start_ms - take.b_start_ms) * rate / 1000.0;
    let audible: Vec<bool> = take.a.chunks_exact(size).map(loud).collect();
    let coarse = coarse_lag(take, between);
    let mut out = Alignment {
        algorithm_version: ALGORITHM_VERSION,
        sample_rate_hz: take.sample_rate,
        withheld: None,
        offset_ms: 0.0,
        gain_db: 0.0,
        inverted: false,
        drift_ppm: 0.0,
        measured_drift_ppm: None,
        lag_spread_samples: None,
        ambiguity: coarse.as_ref().map_or(0.0, |c| c.ambiguity),
        examined: Stretch {
            start_ms: take.a_start_ms,
            end_ms: take.a_start_ms + (count * size) as f64 * 1000.0 / rate,
        },
        validated: Vec::new(),
        validated_ms: 0.0,
        blocks: Vec::new(),
    };
    let withhold = |mut out: Alignment, why| {
        out.withheld = Some(why);
        Aligned {
            alignment: out,
            b: Vec::new(),
        }
    };
    if audible.iter().filter(|a| **a).count() < 2 * MIN_BLOCKS {
        return withhold(out, Withheld::TooShort);
    }
    let mut fft = Fft::new(size, (LOCAL_SECONDS * rate) as usize);
    let Some(coarse) = coarse else {
        return withhold(out, Withheld::Unrelated);
    };
    let Some(fit) = Fit::new(take, &mut fft, &audible, coarse.lag, allow_drift) else {
        return withhold(out, Withheld::Unrelated);
    };
    out.measured_drift_ppm = Some(fit.slope * 1e6);
    out.offset_ms = (fit.model.lag - between) * 1000.0 / rate;
    out.gain_db = 20.0 * fit.gain.abs().log10();
    out.inverted = fit.gain < 0.0;
    out.drift_ppm = fit.model.drift * 1e6;
    let mut moved = fit.moved;
    let undo = (1.0 / fit.gain) as f32;
    for x in &mut moved {
        *x *= undo;
    }
    out.blocks = judge(take, &mut fft, &audible, fit.model, &moved);

    // Only blocks the model has not seen decide.
    let held = || out.blocks.iter().filter(|b| b.held_out && b.audible);
    let errors: Vec<f64> = held()
        .filter(|b| b.holds)
        .map(|b| b.lag_error_samples)
        .collect();
    let needed = (MIN_HELD_OUT * held().count() as f64).max(MIN_BLOCKS as f64);
    if !errors.is_empty() {
        let mean = errors.iter().sum::<f64>() / errors.len() as f64;
        let square = errors.iter().map(|e| (e - mean).powi(2)).sum::<f64>();
        out.lag_spread_samples = Some((square / errors.len() as f64).sqrt());
    }
    if coarse.ambiguity > AMBIGUOUS {
        return withhold(out, Withheld::Ambiguous);
    }
    if (errors.len() as f64) < needed {
        let why = if !allow_drift && steady_slope(&fit.points, fit.slope, take.a.len()) {
            Withheld::Drift
        } else if fit.points.len() * 2 >= audible.iter().step_by(2).filter(|a| **a).count() {
            Withheld::Unsteady
        } else {
            Withheld::Unrelated
        };
        return withhold(out, why);
    }
    out.validated = brackets(&out.blocks, size as f64 * 1000.0 / rate);
    out.validated_ms = out.validated.iter().map(|s| s.end_ms - s.start_ms).sum();
    Aligned {
        alignment: out,
        b: moved,
    }
}

/// The transform found on the even blocks.
struct Fit {
    model: Model,
    gain: f64,
    /// Lag of each block that has a clear one, against its centre.
    points: Vec<(f64, f64)>,
    /// Slope of those lags, whether or not the model may use it.
    slope: f64,
    /// B read along the model, still at its own level.
    moved: Vec<f32>,
}

impl Fit {
    fn new(
        take: &Take,
        fft: &mut Fft,
        audible: &[bool],
        coarse: f64,
        allow_drift: bool,
    ) -> Option<Self> {
        let size = fft.size;
        let seen: Vec<usize> = (0..audible.len())
            .step_by(2)
            .filter(|i| audible[*i])
            .collect();
        let centre = |i: usize| (i as f64 + 0.5) * size as f64;
        let points: Vec<(f64, f64)> = seen
            .iter()
            .filter_map(|&i| {
                let at = i * size;
                let near = fft.search(&take.a[at..at + size], take.b, at as f64 + coarse)?;
                (near.correlation.abs() >= MIN_CORRELATION)
                    .then_some((centre(i), near.lag - at as f64))
            })
            .collect();
        if points.len() < MIN_BLOCKS {
            return None;
        }
        let slope = theil_sen(&points);
        let drift = if allow_drift { slope } else { 0.0 };
        let mut model = Model {
            lag: median(points.iter().map(|(t, d)| d - drift * t)),
            drift,
        };
        // Sharpen it on the same blocks, now below a sample.
        let mut moved = resampled(take.b, model, take.a.len());
        for _ in 0..2 {
            let errors: Vec<(f64, f64)> = seen
                .iter()
                .map(|&i| {
                    let part = i * size..(i + 1) * size;
                    (centre(i), fft.delay(&take.a[part.clone()], &moved[part]))
                })
                .filter(|(_, d)| d.agreement >= MIN_PHASE_AGREEMENT && d.samples.abs() < 1.5)
                .map(|(t, d)| (t, d.samples))
                .collect();
            if errors.len() < MIN_BLOCKS {
                break;
            }
            let more = if allow_drift { theil_sen(&errors) } else { 0.0 };
            model.drift += more;
            model.lag += median(errors.iter().map(|(t, d)| d - more * t));
            moved = resampled(take.b, model, take.a.len());
        }
        let gain = median(seen.iter().map(|&i| {
            let a = &take.a[i * size..(i + 1) * size];
            dot(a, &moved[i * size..(i + 1) * size]) / dot(a, a)
        }));
        (gain.is_finite() && gain != 0.0).then_some(Self {
            model,
            gain,
            points,
            slope,
            moved,
        })
    }
}

/// Test every block against the model. `moved` is B as the model says A is.
fn judge(take: &Take, fft: &mut Fft, audible: &[bool], model: Model, moved: &[f32]) -> Vec<Block> {
    let size = fft.size;
    // Where B has not begun or is over there is nothing to compare.
    let place = |n: usize| n as f64 * (1.0 + model.drift) + model.lag;
    let inside = |from: usize, to: usize| place(from) >= 0.0 && place(to) <= take.b.len() as f64;
    audible
        .iter()
        .enumerate()
        .map(|(i, &heard)| {
            let (from, to) = (i * size, (i + 1) * size);
            let (a, b) = (&take.a[from..to], &moved[from..to]);
            let audible = heard && inside(from, to) && loud(b);
            let (power, other, cross) = (dot(a, a), dot(b, b), dot(a, b));
            let correlation = if audible {
                cross / (power * other).sqrt()
            } else {
                0.0
            };
            let left = (power + other - 2.0 * cross).max(power * 1e-14);
            let delay = fft.delay(a, b);
            Block {
                start_ms: take.a_start_ms + from as f64 * 1000.0 / f64::from(take.sample_rate),
                held_out: i % 2 == 1,
                audible,
                correlation,
                lag_error_samples: delay.samples,
                residual_db: audible.then(|| 10.0 * (left / power).log10()),
                holds: audible
                    && correlation >= MIN_CORRELATION
                    && delay.agreement >= MIN_PHASE_AGREEMENT
                    && delay.samples.abs() <= MAX_LAG_ERROR,
            }
        })
        .collect()
}

/// Whether the lags follow a line that a speed difference would explain.
fn steady_slope(points: &[(f64, f64)], slope: f64, len: usize) -> bool {
    let start = median(points.iter().map(|(t, d)| d - slope * t));
    let off = median(points.iter().map(|(t, d)| (d - start - slope * t).abs()));
    off < MAX_LAG_ERROR && slope.abs() * len as f64 > 4.0 * off.max(0.25)
}

/// Runs of consecutive blocks where the model holds.
fn brackets(blocks: &[Block], block_ms: f64) -> Vec<Stretch> {
    let mut out: Vec<Stretch> = Vec::new();
    for b in blocks.iter().filter(|b| b.holds) {
        match out.last_mut() {
            Some(last) if (last.end_ms - b.start_ms).abs() < 1e-3 => {
                last.end_ms = b.start_ms + block_ms;
            }
            _ => out.push(Stretch {
                start_ms: b.start_ms,
                end_ms: b.start_ms + block_ms,
            }),
        }
    }
    out
}

fn dot(a: &[f32], b: &[f32]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| f64::from(*x) * f64::from(*y))
        .sum()
}

fn loud(block: &[f32]) -> bool {
    dot(block, block) > QUIET * QUIET * block.len() as f64
}

fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut v: Vec<f64> = values.collect();
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    f64::midpoint(v[(n - 1) / 2], v[n / 2])
}

/// Median of the slopes between all pairs: a line that outliers cannot tilt.
fn theil_sen(points: &[(f64, f64)]) -> f64 {
    median(points.iter().enumerate().flat_map(|(i, p)| {
        points[i + 1..]
            .iter()
            .map(move |q| (q.1 - p.1) / (q.0 - p.0))
    }))
}

struct Coarse {
    /// In samples of the full rate, from the start of `b`.
    lag: f64,
    ambiguity: f64,
}

/// The lag at which the whole stretch resembles B most, by normalized
/// cross-correlation at a low rate.
fn coarse_lag(take: &Take, between: f64) -> Option<Coarse> {
    let low = |x: &[f32]| {
        let mut r = MonoResampler::new(take.sample_rate, COARSE_RATE);
        let mut out: Vec<f32> = Vec::new();
        r.push(x, &mut |b| out.extend_from_slice(b));
        r.finish(&mut |b| out.extend_from_slice(b));
        // First difference: bass would otherwise blur the peak.
        out.windows(2).map(|w| w[1] - w[0]).collect::<Vec<f32>>()
    };
    let (a, b) = (low(take.a), low(take.b));
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let n = (a.len() + b.len()).next_power_of_two();
    let mut planner = FftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(n);
    let spectrum = |x: &[f32]| {
        let mut buf: Vec<Complex<f32>> = x.iter().map(|&v| Complex::new(v, 0.0)).collect();
        buf.resize(n, Complex::new(0.0, 0.0));
        forward.process(&mut buf);
        buf
    };
    let mut cross = spectrum(&a);
    for (x, y) in cross.iter_mut().zip(spectrum(&b)) {
        *x = x.conj() * y;
    }
    planner.plan_fft_inverse(n).process(&mut cross);

    let (sum_a, sum_b) = (energy_prefix(&a), energy_prefix(&b));
    let scale = f64::from(COARSE_RATE) / f64::from(take.sample_rate);
    let middle = (between * scale).round() as i64;
    let reach = (MAX_LAG_SECONDS * f64::from(COARSE_RATE)) as i64;
    let (la, lb) = (a.len() as i64, b.len() as i64);
    let at = |lag: i64| -> f64 {
        // Overlap of a[n] with b[n + lag].
        let (from, to) = ((-lag).max(0), la.min(lb - lag));
        if to - from < la / 2 {
            return 0.0;
        }
        let part = |s: &[f64], x: i64, y: i64| s[y as usize] - s[x as usize];
        let norm = (part(&sum_a, from, to) * part(&sum_b, from + lag, to + lag)).sqrt();
        let c = f64::from(cross[lag.rem_euclid(n as i64) as usize].re) / n as f64;
        if norm > 0.0 { c / norm } else { 0.0 }
    };
    let all: Vec<(i64, f64)> = (middle - reach..=middle + reach)
        .map(|lag| (lag, at(lag).abs()))
        .collect();
    let best = all.iter().max_by(|x, y| x.1.total_cmp(&y.1))?;
    if best.1 <= 0.0 {
        return None;
    }
    let lobe = i64::from(COARSE_RATE) / 40; // 25 ms
    let rival = all
        .iter()
        .filter(|(lag, _)| (lag - best.0).abs() > lobe)
        .map(|x| x.1)
        .fold(0.0, f64::max);
    Some(Coarse {
        lag: best.0 as f64 / scale,
        ambiguity: rival / best.1,
    })
}

fn energy_prefix(x: &[f32]) -> Vec<f64> {
    let mut sum = 0.0;
    std::iter::once(0.0)
        .chain(x.iter().map(|v| {
            sum += f64::from(*v) * f64::from(*v);
            sum
        }))
        .collect()
}

struct Near {
    /// Position in `b` that matches the start of the block.
    lag: f64,
    correlation: f64,
}

/// A delay read from the cross-spectrum.
struct Delay {
    samples: f64,
    /// 1 when every frequency agrees on the delay, 0 when none do.
    agreement: f64,
}

/// Transforms and buffers for one block size.
struct Fft {
    size: usize,
    reach: usize,
    wide: usize,
    planner: FftPlanner<f64>,
    window: Vec<f64>,
}

impl Fft {
    fn new(size: usize, reach: usize) -> Self {
        Self {
            size,
            reach,
            wide: (2 * size + 2 * reach).next_power_of_two(),
            planner: FftPlanner::new(),
            window: (0..size)
                .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos())
                .collect(),
        }
    }

    /// Where in `b`, near `expected`, the block `a` fits best.
    fn search(&mut self, a: &[f32], b: &[f32], expected: f64) -> Option<Near> {
        let start = expected.round() as i64 - self.reach as i64;
        let region: Vec<f32> = (0..(self.size + 2 * self.reach) as i64)
            .map(|i| {
                usize::try_from(start + i)
                    .ok()
                    .and_then(|i| b.get(i))
                    .copied()
                    .unwrap_or(0.0)
            })
            .collect();
        let forward = self.planner.plan_fft_forward(self.wide);
        let spectrum = |x: &[f32]| {
            let mut buf: Vec<Complex<f64>> =
                x.iter().map(|&v| Complex::new(f64::from(v), 0.0)).collect();
            buf.resize(self.wide, Complex::new(0.0, 0.0));
            forward.process(&mut buf);
            buf
        };
        let mut cross = spectrum(a);
        for (x, y) in cross.iter_mut().zip(spectrum(&region)) {
            *x = x.conj() * y;
        }
        self.planner.plan_fft_inverse(self.wide).process(&mut cross);
        let energy = energy_prefix(&region);
        let own = dot(a, a);
        let value = |k: usize| {
            let norm = (own * (energy[k + self.size] - energy[k])).sqrt();
            if norm > 0.0 {
                cross[k].re / self.wide as f64 / norm
            } else {
                0.0
            }
        };
        let k = (0..=2 * self.reach).max_by(|x, y| value(*x).abs().total_cmp(&value(*y).abs()))?;
        let correlation = value(k);
        let sub = self.delay(a, &region[k..k + self.size]);
        Some(Near {
            lag: start as f64 + k as f64 + sub.samples,
            correlation,
        })
    }

    /// How much later than `a` the same sound comes in `b`, within ±1.5
    /// samples: the delay that brings the cross-spectral phase to zero over
    /// the widest range of frequencies.
    #[allow(clippy::many_single_char_names)] // the usual names in this trade
    fn delay(&mut self, a: &[f32], b: &[f32]) -> Delay {
        let forward = self.planner.plan_fft_forward(self.size);
        // Both real signals in one transform.
        let mut buf: Vec<Complex<f64>> = a
            .iter()
            .zip(b)
            .zip(&self.window)
            .map(|((x, y), w)| Complex::new(f64::from(*x) * w, f64::from(*y) * w))
            .collect();
        forward.process(&mut buf);
        let n = self.size;
        let mut total = 0.0;
        // Square-root weighting keeps bass from deciding alone.
        let cross: Vec<Complex<f64>> = (1..n / 2)
            .map(|k| {
                let (p, q) = (buf[k], buf[n - k].conj());
                let (x, y) = ((p + q) * 0.5, (p - q) * Complex::new(0.0, -0.5));
                let s = x.conj() * y;
                let magnitude = s.norm();
                if magnitude <= 0.0 {
                    return Complex::new(0.0, 0.0);
                }
                let w = magnitude.sqrt();
                total += w;
                s * (w / magnitude)
            })
            .collect();
        if total <= 0.0 {
            return Delay {
                samples: 0.0,
                agreement: 0.0,
            };
        }
        // An inverted copy agrees just as well, with the opposite sign.
        let score = |d: f64| {
            let turn = Complex::from_polar(1.0, std::f64::consts::TAU * d / n as f64);
            let mut at = turn;
            let mut sum = 0.0;
            for s in &cross {
                sum += (s * at).re;
                at *= turn;
            }
            sum.abs() / total
        };
        let step = 0.25;
        let grid: Vec<f64> = (-6..=6).map(|i| score(f64::from(i) * step)).collect();
        let peak = (0..grid.len()).fold(0, |m, i| if grid[i] > grid[m] { i } else { m });
        let mut centre = (peak as f64 - 6.0) * step;
        let mut width = step;
        for _ in 0..6 {
            let (l, c, r) = (score(centre - width), score(centre), score(centre + width));
            let bend = l - 2.0 * c + r;
            if bend < 0.0 {
                centre += (0.5 * (l - r) / bend * width).clamp(-width, width);
            }
            width *= 0.3;
        }
        Delay {
            samples: centre,
            agreement: score(centre),
        }
    }
}

/// Half-width of the interpolation kernel, in samples.
const HALF: usize = 32;
/// Tabulated positions between two samples.
const PHASES: usize = 1024;

/// `b` read along the model, `len` samples from the model's origin.
fn resampled(b: &[f32], model: Model, len: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; len];
    // Independent stretches, so the work splits evenly.
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let part = len.div_ceil(workers).max(1);
    if model.drift == 0.0 {
        // Every sample falls between two others in the same way.
        let kernel = kernel(model.lag - model.lag.floor());
        let whole = model.lag.floor() as i64;
        std::thread::scope(|s| {
            for (i, chunk) in out.chunks_mut(part).enumerate() {
                let kernel = &kernel;
                s.spawn(move || {
                    for (n, slot) in chunk.iter_mut().enumerate() {
                        *slot = apply(kernel, b, whole + (i * part + n) as i64);
                    }
                });
            }
        });
        return out;
    }
    let table: Vec<Kernel> = (0..=PHASES)
        .map(|p| kernel(p as f64 / PHASES as f64))
        .collect();
    std::thread::scope(|s| {
        for (i, chunk) in out.chunks_mut(part).enumerate() {
            let table = &table;
            s.spawn(move || {
                for (n, slot) in chunk.iter_mut().enumerate() {
                    let at = (i * part + n) as f64 * (1.0 + model.drift) + model.lag;
                    let whole = at.floor();
                    let phase = (at - whole) * PHASES as f64;
                    let row = (phase as usize).min(PHASES - 1);
                    let mix = (phase - row as f64) as f32;
                    let near = apply(&table[row], b, whole as i64);
                    let next = apply(&table[row + 1], b, whole as i64);
                    *slot = near + (next - near) * mix;
                }
            });
        }
    });
    out
}

type Kernel = [f32; 2 * HALF];

/// The kernel's sum over the samples around `whole`; outside `b` is silence.
fn apply(kernel: &Kernel, b: &[f32], whole: i64) -> f32 {
    let start = whole - (HALF as i64 - 1);
    if let Some(near) = usize::try_from(start)
        .ok()
        .and_then(|s| b.get(s..s + 2 * HALF))
    {
        // Eight running sums, which the compiler turns into vector code.
        let mut sums = [0.0f32; 8];
        for (x, k) in near
            .as_chunks::<8>()
            .0
            .iter()
            .zip(kernel.as_chunks::<8>().0)
        {
            for ((sum, x), k) in sums.iter_mut().zip(x).zip(k) {
                *sum += x * k;
            }
        }
        return sums.iter().sum();
    }
    (start..)
        .zip(kernel)
        .filter_map(|(at, k)| Some(b.get(usize::try_from(at).ok()?)? * k))
        .sum()
}

/// Windowed sinc for a position `frac` of the way between two samples.
fn kernel(frac: f64) -> Kernel {
    let mut row: [f64; 2 * HALF] = std::array::from_fn(|i| {
        let x = i as f64 - (HALF as f64 - 1.0) - frac;
        let sinc = if x.abs() < 1e-12 {
            1.0
        } else {
            (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
        };
        let r = (x / HALF as f64).clamp(-1.0, 1.0);
        sinc * bessel_i0(9.0 * (1.0 - r * r).sqrt())
    });
    let sum: f64 = row.iter().sum();
    for h in &mut row {
        *h /= sum;
    }
    row.map(|h| h as f32)
}

fn bessel_i0(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..40 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::synth;

    const RATE: u32 = 22_050;

    /// Notes and hits at irregular times: something with a shape to align.
    /// `wobble` moves each note by up to that many seconds.
    fn music(seconds: f64, wobble: f64, noise_seed: u64) -> Vec<f32> {
        let rate = f64::from(RATE);
        let mut out = synth::white_noise(RATE, seconds, 0.004, noise_seed);
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut roll = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 10_000) as f64 / 10_000.0
        };
        let mut other: u64 = noise_seed | 1;
        let mut shift = || {
            other ^= other << 13;
            other ^= other >> 7;
            other ^= other << 17;
            (other % 10_000) as f64 / 5_000.0 - 1.0
        };
        let mut t = 0.1;
        while t < seconds - 0.5 {
            let (hz, level) = (110.0 * 2f64.powf(roll() * 5.0), 0.05 + 0.15 * roll());
            let start = ((t + wobble * shift()).max(0.0) * rate) as usize;
            for i in 0..(0.4 * rate) as usize {
                let Some(slot) = out.get_mut(start + i) else {
                    break;
                };
                let s = i as f64 / rate;
                let tone = (std::f64::consts::TAU * hz * s).sin()
                    + 0.4 * (std::f64::consts::TAU * hz * 3.01 * s).sin();
                *slot += (tone * level * (-s * 9.0).exp()) as f32;
            }
            t += 0.05 + 0.2 * roll();
        }
        out
    }

    fn run(a: &[f32], b: &[f32], drift: bool) -> Aligned {
        align(
            &Take {
                a,
                b,
                sample_rate: RATE,
                a_start_ms: 0.0,
                b_start_ms: 0.0,
            },
            drift,
        )
    }

    /// `b` such that `b(n + lag + drift·n) = gain · a(n)`.
    fn transformed(a: &[f32], lag: f64, drift: f64, gain: f32) -> Vec<f32> {
        let inverse = Model {
            lag: -lag / (1.0 + drift),
            drift: 1.0 / (1.0 + drift) - 1.0,
        };
        let len = a.len() + lag.max(0.0) as usize;
        let mut b = resampled(a, inverse, len);
        for x in &mut b {
            *x *= gain;
        }
        b
    }

    fn residual(a: &[f32], x: &Aligned) -> f64 {
        let rate = f64::from(RATE) / 1000.0;
        let (mut left, mut whole) = (0.0, 0.0);
        for s in &x.alignment.validated {
            let part = (s.start_ms * rate) as usize..(s.end_ms * rate) as usize;
            for (p, q) in a[part.clone()].iter().zip(&x.b[part]) {
                left += f64::from(p - q).powi(2);
                whole += f64::from(*p).powi(2);
            }
        }
        10.0 * (left / whole).log10()
    }

    #[test]
    fn a_shifted_quieter_inverted_copy_cancels() {
        let a = music(16.0, 0.0, 5);
        for (lag, gain) in [(0.0, 1.0f32), (12_345.37, -0.4), (-3_210.81, 0.7)] {
            let found = run(&a, &transformed(&a, lag, 0.0, gain), false);
            let m = &found.alignment;
            assert_eq!(m.withheld, None, "{lag}: {m:?}");
            let read = m.offset_ms * f64::from(RATE) / 1000.0;
            assert!((read - lag).abs() < 0.02, "lag {read} for {lag}");
            assert!((m.gain_db - 20.0 * f64::from(gain.abs()).log10()).abs() < 0.02);
            assert_eq!(m.inverted, gain < 0.0);
            assert!(m.validated_ms >= 13_000.0, "{:?}", m.validated);
            assert!(residual(&a, &found) < -40.0, "{}", residual(&a, &found));
        }
    }

    #[test]
    fn another_performance_of_the_same_notes_is_withheld() {
        let a = music(20.0, 0.0, 5);
        let found = run(&a, &music(20.0, 0.03, 77), false);
        let why = found.alignment.withheld;
        assert!(
            matches!(why, Some(Withheld::Unsteady | Withheld::Unrelated)),
            "{why:?}"
        );
        assert!(found.b.is_empty() && found.alignment.validated.is_empty());
        let noise = synth::white_noise(RATE, 20.0, 0.2, 9);
        assert_eq!(
            run(&a, &noise, true).alignment.withheld,
            Some(Withheld::Unrelated)
        );
    }

    #[test]
    fn a_speed_difference_is_named_and_corrected_only_when_asked() {
        let a = music(24.0, 0.0, 5);
        let b = transformed(&a, 400.0, 60e-6, 0.8);
        let plain = run(&a, &b, false).alignment;
        assert_eq!(plain.withheld, Some(Withheld::Drift), "{plain:?}");
        assert!((plain.measured_drift_ppm.unwrap() - 60.0).abs() < 5.0);
        let found = run(&a, &b, true);
        assert_eq!(found.alignment.withheld, None);
        assert!((found.alignment.drift_ppm - 60.0).abs() < 1.0);
        assert!(residual(&a, &found) < -35.0, "{}", residual(&a, &found));
    }

    #[test]
    fn a_different_section_is_left_out_of_the_coverage() {
        let a = music(24.0, 0.0, 5);
        let mut b = transformed(&a, 1_000.0, 0.0, 0.9);
        // Four seconds of B were replaced.
        let rate = RATE as usize;
        b[10 * rate..14 * rate].copy_from_slice(&synth::white_noise(RATE, 4.0, 0.1, 3));
        let m = run(&a, &b, false).alignment;
        assert_eq!(m.withheld, None);
        assert_eq!(m.validated.len(), 2, "{:?}", m.validated);
        assert!((17_000.0..=20_000.0).contains(&m.validated_ms));
        assert!((m.examined.end_ms - 24_000.0).abs() < 1.0);
    }

    #[test]
    fn equalization_does_not_hide_an_alignment() {
        let a = music(16.0, 0.0, 5);
        // One-pole low shelf: a different tone, the same timing.
        let mut state = 0.0f32;
        let b: Vec<f32> = a
            .iter()
            .map(|x| {
                state += 0.15 * (x - state);
                x + 0.6 * state
            })
            .collect();
        let found = run(&a, &b, false);
        assert_eq!(found.alignment.withheld, None, "{:?}", found.alignment);
        // The difference between the two is what is left.
        assert!(residual(&a, &found) > -30.0);
    }

    #[test]
    fn exact_repetition_and_silence_are_not_guessed() {
        let bar = music(2.0, 0.0, 5);
        let looped: Vec<f32> = bar.iter().copied().cycle().take(bar.len() * 8).collect();
        let m = run(&looped, &looped[bar.len()..], false).alignment;
        assert_eq!(m.withheld, Some(Withheld::Ambiguous), "{}", m.ambiguity);
        let quiet = synth::silence(RATE, 16.0);
        assert_eq!(
            run(&quiet, &quiet, false).alignment.withheld,
            Some(Withheld::TooShort)
        );
        assert_eq!(
            run(&bar, &bar, false).alignment.withheld,
            Some(Withheld::TooShort)
        );
    }
}
