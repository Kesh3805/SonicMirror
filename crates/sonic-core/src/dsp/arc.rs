//! The arc of a passage in 32 bytes: how it changes from beginning to end.
//!
//! Four trajectories are averaged over eight equal stretches of time and Haar
//! transformed: one mean and seven signed contrasts at three scales. A contrast
//! is later minus earlier, so a rise and the same rise played backwards have
//! opposite signs, which averages over a passage cannot tell apart.

pub const ARC_VERSION: &str = "arc/1.0.0";

/// Equal stretches of time a passage is divided into.
pub const BINS: usize = 8;
/// Level, onset activity, spectral tilt and harmonic change, in this order.
pub const LANES: usize = 4;

/// Mean; second half minus first; the same within each half; within each quarter.
pub type Coefficients = [f32; BINS];

/// The mean of `values` in each stretch, or `None` if there are too few values
/// to fill them or one is not a number. A value across a boundary counts
/// towards both sides by its share, so that the stretches are exactly equal.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn bins(values: &[f32]) -> Option<[f32; BINS]> {
    let n = values.len();
    if n < BINS || values.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let mut out = [0.0; BINS];
    for (i, bin) in out.iter_mut().enumerate() {
        // In eighths of a value, where every boundary is a whole number.
        let (from, to) = (i * n, (i + 1) * n);
        let mut sum = 0.0;
        for (k, v) in values
            .iter()
            .enumerate()
            .take(to.div_ceil(BINS))
            .skip(from / BINS)
        {
            let share = to.min((k + 1) * BINS) - from.max(k * BINS);
            sum += f64::from(*v) * share as f64;
        }
        *bin = (sum / n as f64) as f32;
    }
    Some(out)
}

/// Orthonormal Haar transform, coarse to fine.
fn haar(mut x: [f32; BINS]) -> Coefficients {
    let mut out = [0.0; BINS];
    let mut n = BINS;
    while n > 1 {
        let half = n / 2;
        for i in 0..half {
            let (a, b) = (x[2 * i], x[2 * i + 1]);
            out[half + i] = (b - a) * std::f32::consts::FRAC_1_SQRT_2;
            x[i] = (a + b) * std::f32::consts::FRAC_1_SQRT_2;
        }
        n = half;
    }
    out[0] = x[0];
    out
}

/// The unquantized arc of one passage, or `None` if any trajectory is missing.
pub fn arc(lanes: [&[f32]; LANES]) -> Option<[Coefficients; LANES]> {
    let mut out = [[0.0; BINS]; LANES];
    for (o, lane) in out.iter_mut().zip(lanes) {
        *o = haar(bins(lane)?);
    }
    Some(out)
}

/// What one step of a byte is worth, per lane. The mean and the contrasts share
/// it: the transform is orthonormal, so distances between bytes then follow
/// distances between trajectories, and a negligible difference stays small.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcScale {
    centre: [f32; LANES],
    step: [f32; LANES],
}

impl ArcScale {
    /// The scale that spans a reference cohort. `None` for an empty one.
    pub fn from_cohort(cohort: &[[Coefficients; LANES]]) -> Option<Self> {
        if cohort.is_empty() {
            return None;
        }
        let mut scale = Self {
            centre: [0.0; LANES],
            step: [0.0; LANES],
        };
        for lane in 0..LANES {
            let means = || cohort.iter().map(|a| a[lane][0]);
            let low = means().fold(f32::INFINITY, f32::min);
            let high = means().fold(f32::NEG_INFINITY, f32::max);
            let contrast = cohort
                .iter()
                .flat_map(|a| &a[lane][1..])
                .fold(0.0f32, |m, c| m.max(c.abs()));
            scale.centre[lane] = f32::midpoint(low, high);
            scale.step[lane] = contrast.max((high - low) / 2.0) / 127.0;
        }
        Some(scale)
    }

    /// 32 bytes, lane by lane. Values beyond the cohort are held at its edge.
    pub fn quantize(&self, arc: &[Coefficients; LANES]) -> [i8; LANES * BINS] {
        let mut out = [0; LANES * BINS];
        for (i, byte) in out.iter_mut().enumerate() {
            let (lane, k) = (i / BINS, i % BINS);
            let centre = if k == 0 { self.centre[lane] } else { 0.0 };
            let (value, step) = (arc[lane][k] - centre, self.step[lane]);
            // A cohort without spread in a lane says nothing about it.
            if step > 0.0 {
                #[allow(clippy::cast_possible_truncation)]
                {
                    *byte = (value / step).round().clamp(-127.0, 127.0) as i8;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// First contrast: second half minus first.
    const COARSEST: usize = 1;

    fn ramp() -> Vec<f32> {
        (0..100).map(|i| i as f32 / 99.0).collect()
    }

    fn swell() -> Vec<f32> {
        ramp().iter().map(|x| 1.0 - (2.0 * x - 1.0).abs()).collect()
    }

    fn reversed(v: &[f32]) -> Vec<f32> {
        v.iter().rev().copied().collect()
    }

    fn of(v: &[f32]) -> [Coefficients; LANES] {
        arc([v; LANES]).unwrap()
    }

    fn distance(a: &[i8], b: &[i8]) -> i64 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (i64::from(*x) - i64::from(*y)).pow(2))
            .sum()
    }

    #[test]
    fn a_reversed_trajectory_has_the_opposite_coarsest_sign_and_the_same_mean() {
        let (up, down) = (of(&ramp())[0], of(&reversed(&ramp()))[0]);
        assert!(up[COARSEST] > 0.5, "{up:?}");
        assert!((up[COARSEST] + down[COARSEST]).abs() < 1e-3);
        assert!((up[0] - down[0]).abs() < 1e-3);
    }

    #[test]
    fn a_rise_ranks_a_symmetric_swell_before_its_own_reversal() {
        let arcs = [of(&ramp()), of(&reversed(&ramp())), of(&swell())];
        let scale = ArcScale::from_cohort(&arcs).unwrap();
        let [up, down, swell] = arcs.map(|a| scale.quantize(&a));
        assert!(swell[COARSEST].abs() <= 1, "{swell:?}");
        assert_eq!(i16::from(up[COARSEST]), -i16::from(down[COARSEST]));
        assert!(distance(&up, &swell) < distance(&up, &down));
        assert_eq!(distance(&up, &up), 0);
    }

    #[test]
    fn the_transform_keeps_the_energy() {
        let x = [3.0, -1.0, 0.5, 2.0, 7.0, -4.0, 0.0, 1.0f32];
        let energy = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
        assert!((energy(&x) - energy(&haar(x))).abs() < 1e-3);
    }

    #[test]
    fn what_cannot_be_measured_is_missing_not_zero() {
        let (ok, short) = (ramp(), vec![0.0; BINS - 1]);
        assert!(arc([&ok, &ok, &short, &ok]).is_none());
        let mut broken = ramp();
        broken[4] = f32::NAN;
        assert!(arc([&broken, &ok, &ok, &ok]).is_none());
        assert!(ArcScale::from_cohort(&[]).is_none());
    }
}
