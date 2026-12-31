//! Octave-based spectral contrast (Jiang et al., 2002).
//!
//! In each octave band the strongest and weakest fraction of the bins are
//! averaged. Their distance in dB is large where partials stand out from what
//! lies between them and small where energy is spread evenly: detail that the
//! wide mel bands behind the MFCCs smooth away.

use crate::domain::AudioFeature;

/// Version of the analyzer. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "contrast/1.0.0";

/// Upper edges in Hz of all bands but the last, which ends at half the
/// analysis rate. The first band starts just above 0 Hz.
pub const EDGES_HZ: [f64; 6] = [200.0, 400.0, 800.0, 1600.0, 3200.0, 6400.0];
pub const BANDS: usize = EDGES_HZ.len() + 1;
/// Share of a band's bins that make up its peak, and its valley.
pub const NEIGHBOURHOOD: f64 = 0.02;
/// Valleys are not followed below this level, relative to a full-scale sine:
/// what lies there is dither, or nothing at all.
pub const FLOOR_DB: f64 = -100.0;

/// Streaming mean of the contrast in each band.
#[derive(Debug, Clone)]
pub struct SpectralContrast {
    /// Bins of each band.
    ranges: [(usize, usize); BANDS],
    reference_power: f64,
    sums: [f64; BANDS],
    counts: [u64; BANDS],
    sorted: Vec<f64>,
}

impl SpectralContrast {
    /// For one-sided power spectra of Hann-windowed frames of `frame_size`.
    pub fn new(sample_rate: u32, frame_size: usize) -> Self {
        let bin_hz = f64::from(sample_rate) / frame_size as f64;
        let bins = frame_size / 2 + 1;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bin = |hz: f64| ((hz / bin_hz).ceil() as usize).min(bins);
        let reference = frame_size as f64 / 4.0;
        Self {
            ranges: std::array::from_fn(|b| {
                let start = if b == 0 { 1 } else { bin(EDGES_HZ[b - 1]) };
                (start, EDGES_HZ.get(b).map_or(bins, |&hz| bin(hz)))
            }),
            reference_power: reference * reference,
            sums: [0.0; BANDS],
            counts: [0; BANDS],
            sorted: Vec::with_capacity(bins),
        }
    }

    /// Add one frame. A band with nothing above the floor has no contrast to
    /// measure and is left out rather than counted as zero.
    pub fn push(&mut self, power: &[f64]) {
        let floor = self.reference_power * 10f64.powf(FLOOR_DB / 10.0);
        for (b, &(start, end)) in self.ranges.iter().enumerate() {
            if start >= end {
                continue;
            }
            self.sorted.clear();
            self.sorted.extend_from_slice(&power[start..end]);
            let n = self.sorted.len();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let count = ((n as f64 * NEIGHBOURHOOD).round() as usize).clamp(1, n);
            let mean = |part: &[f64]| part.iter().sum::<f64>() / part.len() as f64;
            self.sorted
                .select_nth_unstable_by(n - count, f64::total_cmp);
            let peak = mean(&self.sorted[n - count..]);
            if peak <= floor {
                continue;
            }
            self.sorted
                .select_nth_unstable_by(count - 1, f64::total_cmp);
            let valley = mean(&self.sorted[..count]).max(floor);
            self.sums[b] += 10.0 * (peak / valley).log10();
            self.counts[b] += 1;
        }
    }

    /// Mean contrast per band, or why there is none.
    pub fn feature(&self) -> AudioFeature {
        const KEY: &str = "spectral_contrast_mean";
        if self.counts.iter().all(|n| *n == 0) {
            return AudioFeature::unavailable(
                KEY,
                Some("dB"),
                ALGORITHM_VERSION,
                "digital_silence",
            );
        }
        if self.counts.contains(&0) {
            return AudioFeature::unavailable(
                KEY,
                Some("dB"),
                ALGORITHM_VERSION,
                "band_without_energy",
            );
        }
        let means = self.sums.iter().zip(&self.counts);
        AudioFeature::vector(
            KEY,
            means.map(|(sum, n)| sum / *n as f64).collect(),
            Some("dB"),
            ALGORITHM_VERSION,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::FeatureValue;

    const BINS: usize = 1025;

    fn of(frame: &[f64]) -> AudioFeature {
        let mut c = SpectralContrast::new(22_050, 2048);
        c.push(frame);
        c.push(frame);
        c.feature()
    }

    fn values(f: &AudioFeature) -> Vec<f64> {
        match &f.value {
            Some(FeatureValue::Vector(v)) => v.clone(),
            other => panic!("{other:?} {:?}", f.diagnostic_code),
        }
    }

    #[test]
    fn an_even_spectrum_has_none_and_partials_have_their_height() {
        let flat = vec![10.0; BINS];
        assert!(values(&of(&flat)).iter().all(|c| c.abs() < 1e-9));
        // Every twelfth bin stands 30 dB above the rest: enough to fill the
        // peak neighbourhood of every band.
        let comb: Vec<f64> = (0..BINS)
            .map(|k| if k % 12 == 0 { 1e4 } else { 10.0 })
            .collect();
        for c in values(&of(&comb)) {
            assert!((c - 30.0).abs() < 1e-9, "{c}");
        }
    }

    #[test]
    fn contrast_does_not_depend_on_level() {
        let frame: Vec<f64> = (0..BINS).map(|k| 1.0 + ((k * 37) % 101) as f64).collect();
        let louder: Vec<f64> = frame.iter().map(|p| p * 1000.0).collect();
        for (a, b) in values(&of(&frame)).iter().zip(values(&of(&louder))) {
            assert!((a - b).abs() < 1e-9);
        }
    }

    #[test]
    fn a_band_without_sound_is_a_reason_not_a_zero() {
        let mut low_only = vec![0.0; BINS];
        low_only[1..300].fill(5.0);
        let f = of(&low_only);
        assert_eq!(f.value, None);
        assert_eq!(f.diagnostic_code.as_deref(), Some("band_without_energy"));
        let silent = of(&vec![0.0; BINS]);
        assert_eq!(silent.diagnostic_code.as_deref(), Some("digital_silence"));
    }
}
