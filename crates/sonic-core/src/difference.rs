//! What is different between two aligned recordings, over time and frequency.
//!
//! Two views, both only where the alignment was validated:
//!
//! * the level difference `B − A` in dB, after the constant gain between the
//!   recordings has been taken out, and
//! * what is left when one is subtracted from the other, sample by sample.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use rustfft::FftPlanner;
use rustfft::num_complex::Complex;
use serde::Serialize;

use crate::alignment::Aligned;
use crate::dsp::spectrogram::FLOOR_DB;

pub const BANDS: usize = 128;
pub const MAX_COLUMNS: usize = 1024;
const SIZE: usize = 2048;
const HOP: usize = 1024;
/// Where both recordings are below this, their ratio is noise.
const COMPARED_ABOVE_DB: f64 = -80.0;
/// A cell with no comparison.
pub const NOT_COMPARED: i8 = i8::MIN;

/// `columns × bands` cells, column-major with band 0 lowest, in half-dB steps.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    pub columns: usize,
    pub bands: usize,
    pub max_hz: f64,
    /// Time the columns span, from the start of the examined stretch.
    pub duration_ms: f64,
    pub step_db: f64,
    /// `B − A`; [`NOT_COMPARED`] outside the validated stretches and where
    /// neither recording has signal.
    pub level: Vec<i8>,
    /// Level of the subtraction residual as `floor_db + v × step_db`, relative
    /// to a full-scale sine; 0 outside the validated stretches.
    pub residual: Vec<u8>,
    pub floor_db: f64,
    /// Residual energy relative to A over all validated stretches.
    pub residual_db: f64,
}

/// Compare `a` with the aligned B. `None` when the alignment was withheld.
pub fn difference(a: &[f32], aligned: &Aligned) -> Option<Difference> {
    let found = &aligned.alignment;
    if found.withheld.is_some() || aligned.b.len() != a.len() || a.len() < SIZE {
        return None;
    }
    let rate = f64::from(found.sample_rate_hz);
    let index = |ms: f64| ((ms - found.examined.start_ms) * rate / 1000.0).round() as usize;
    let covered: Vec<(usize, usize)> = found
        .validated
        .iter()
        .map(|s| (index(s.start_ms), index(s.end_ms).min(a.len())))
        .collect();
    let rest: Vec<f32> = a.iter().zip(&aligned.b).map(|(x, y)| y - x).collect();

    let frames = (a.len() - SIZE) / HOP + 1;
    let per_column = frames.div_ceil(MAX_COLUMNS);
    let columns = frames.div_ceil(per_column);
    let mut level = vec![NOT_COMPARED; columns * BANDS];
    let mut residual = vec![0u8; columns * BANDS];
    let mut meter = Meter::new();
    for column in 0..columns {
        let mut power = [[0.0f64; BANDS]; 3];
        let mut used = 0.0;
        for frame in column * per_column..((column + 1) * per_column).min(frames) {
            let (from, to) = (frame * HOP, frame * HOP + SIZE);
            if !covered.iter().any(|(s, e)| *s <= from && to <= *e) {
                continue;
            }
            used += 1.0;
            for (signal, sum) in [a, &aligned.b, &rest].into_iter().zip(&mut power) {
                meter.add(&signal[from..to], sum);
            }
        }
        if used == 0.0 {
            continue;
        }
        let db = |p: f64| 10.0 * (p / used).max(1e-20).log10();
        let [in_a, in_b, in_rest] = &power;
        for (band, ((pa, pb), pr)) in in_a.iter().zip(in_b).zip(in_rest).enumerate() {
            let cell = column * BANDS + band;
            let (la, lb, lr) = (db(*pa), db(*pb), db(*pr));
            {
                if la.max(lb) > COMPARED_ABOVE_DB {
                    level[cell] = ((lb - la) * 2.0).round().clamp(-127.0, 127.0) as i8;
                }
                residual[cell] = ((lr - FLOOR_DB) * 2.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    let energy = |x: &[f32]| -> f64 {
        covered
            .iter()
            .flat_map(|(s, e)| &x[*s..*e])
            .map(|v| f64::from(*v).powi(2))
            .sum()
    };
    Some(Difference {
        columns,
        bands: BANDS,
        max_hz: rate / 2.0,
        duration_ms: (columns * per_column * HOP) as f64 * 1000.0 / rate,
        step_db: 0.5,
        level,
        residual,
        floor_db: FLOOR_DB,
        residual_db: 10.0 * (energy(&rest).max(1e-20) / energy(a).max(1e-20)).log10(),
    })
}

/// Pools windowed power spectra into equal-width bands.
struct Meter {
    fft: std::sync::Arc<dyn rustfft::Fft<f32>>,
    window: Vec<f32>,
    buffer: Vec<Complex<f32>>,
}

impl Meter {
    fn new() -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(SIZE),
            window: (0..SIZE)
                .map(|i| {
                    let turn = std::f64::consts::TAU * i as f64 / SIZE as f64;
                    (0.5 - 0.5 * turn.cos()) as f32
                })
                .collect(),
            buffer: Vec::with_capacity(SIZE),
        }
    }

    fn add(&mut self, frame: &[f32], sum: &mut [f64; BANDS]) {
        self.buffer.clear();
        self.buffer.extend(
            frame
                .iter()
                .zip(&self.window)
                .map(|(x, w)| Complex::new(x * w, 0.0)),
        );
        self.fft.process(&mut self.buffer);
        let per_band = SIZE / 2 / BANDS;
        let full_scale = (SIZE as f64 / 4.0).powi(2);
        for (band, slot) in sum.iter_mut().enumerate() {
            let bins = &self.buffer[band * per_band..(band + 1) * per_band];
            let mean = bins.iter().map(|c| f64::from(c.norm_sqr())).sum::<f64>();
            *slot += mean / per_band as f64 / full_scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alignment::{Take, align};
    use crate::dsp::synth;

    const RATE: u32 = 22_050;

    fn compare(a: &[f32], b: &[f32]) -> (Aligned, Option<Difference>) {
        let aligned = align(
            &Take {
                a,
                b,
                sample_rate: RATE,
                a_start_ms: 0.0,
                b_start_ms: 0.0,
            },
            false,
        );
        let found = difference(a, &aligned);
        (aligned, found)
    }

    #[test]
    fn an_added_tone_is_found_where_it_is_and_nowhere_else() {
        let a = synth::white_noise(RATE, 12.0, 0.1, 5);
        // From 6 s on, B has a tone at 5 kHz; B is also half as loud.
        let tone = synth::sine(RATE, 12.0, 5_000.0, 0.05);
        let start = 6 * RATE as usize;
        let b: Vec<f32> = a
            .iter()
            .enumerate()
            .map(|(i, x)| 0.5 * (x + if i >= start { tone[i] } else { 0.0 }))
            .collect();
        let (_, found) = compare(&a, &b);
        let d = found.unwrap();
        let band = (5_000.0 / d.max_hz * d.bands as f64) as usize;
        let (early, late) = (d.columns / 4, d.columns * 3 / 4);
        assert!(d.level[late * BANDS + band] > 20, "the tone stands out");
        for (column, other) in [(early, band), (early, 10), (late, 10), (late, 120)] {
            assert!(
                d.level[column * BANDS + other].abs() <= 3,
                "gain is taken out"
            );
        }
        let residual = |column: usize, band: usize| {
            d.floor_db + f64::from(d.residual[column * BANDS + band]) * d.step_db
        };
        assert!(residual(late, band) > residual(early, band) + 30.0);
    }

    #[test]
    fn nothing_is_shown_without_a_validated_alignment() {
        let a = synth::white_noise(RATE, 12.0, 0.1, 5);
        let (aligned, found) = compare(&a, &synth::white_noise(RATE, 12.0, 0.1, 6));
        assert!(aligned.alignment.withheld.is_some());
        assert_eq!(found, None);
    }

    #[test]
    fn uncovered_time_stays_blank() {
        let a = synth::white_noise(RATE, 14.0, 0.1, 5);
        let mut b = a.clone();
        let rate = RATE as usize;
        b[5 * rate..8 * rate].copy_from_slice(&synth::white_noise(RATE, 3.0, 0.1, 6));
        let (_, found) = compare(&a, &b);
        let d = found.unwrap();
        let column = |seconds: f64| (seconds / 14.0 * d.columns as f64) as usize * BANDS;
        assert_eq!(d.level[column(6.5) + 40], NOT_COMPARED);
        assert_eq!(d.residual[column(6.5) + 40], 0);
        assert_eq!(d.level[column(2.0) + 40], 0);
        assert!(d.residual_db < -80.0, "{}", d.residual_db);
    }
}
