//! Listening to one frequency band of the output.
//!
//! A fourth-order Linkwitz-Riley crossover (24 dB per octave) at 150 Hz and
//! 4 kHz. It sits behind the mix, so it changes only what is heard: analysis,
//! loudness matching and subtraction never see it. With the full range chosen
//! the signal bypasses the filters bit for bit.

use serde::{Deserialize, Serialize};

use crate::ring::Frame;

/// Crossover frequencies in Hz.
pub const CROSSOVERS_HZ: [f64; 2] = [150.0, 4_000.0];

/// What part of the spectrum is heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Band {
    #[default]
    Full,
    /// Below 150 Hz.
    Low,
    /// 150 Hz to 4 kHz.
    Mid,
    /// Above 4 kHz.
    High,
}

impl Band {
    pub(crate) fn from_index(index: u8) -> Self {
        match index {
            1 => Self::Low,
            2 => Self::Mid,
            3 => Self::High,
            _ => Self::Full,
        }
    }

    /// Share of the unfiltered signal and of each band.
    fn weights(self) -> [f32; 4] {
        std::array::from_fn(|i| f32::from(u8::from(i == self as usize)))
    }
}

/// Second-order section, transposed direct form II.
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    state: [f64; 2],
}

/// The three responses of a second-order Butterworth pair.
#[derive(Clone, Copy)]
enum Shape {
    Low,
    High,
    /// What a fourth-order low and high pass add up to.
    All,
}

impl Biquad {
    fn new(shape: Shape, hz: f64, rate: f64) -> Self {
        let w = std::f64::consts::TAU * hz.min(0.45 * rate) / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / std::f64::consts::SQRT_2;
        let scale = 1.0 / (1.0 + alpha);
        let b = match shape {
            Shape::Low => [0.5, 1.0, 0.5].map(|x| x * (1.0 - cos)),
            Shape::High => [0.5, -1.0, 0.5].map(|x| x * (1.0 + cos)),
            Shape::All => [1.0 - alpha, -2.0 * cos, 1.0 + alpha],
        };
        Self {
            b: b.map(|x| x * scale),
            a: [-2.0 * cos * scale, (1.0 - alpha) * scale],
            state: [0.0; 2],
        }
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.state[0];
        // Decaying to nothing would otherwise pass through denormal numbers,
        // which are slow enough to make the callback late.
        let settle = |s: f64| if s.abs() < 1e-30 { 0.0 } else { s };
        self.state = [
            settle(self.b[1] * x - self.a[0] * y + self.state[1]),
            settle(self.b[2] * x - self.a[1] * y),
        ];
        y
    }
}

/// One channel split into three bands that add up to a flat response.
#[derive(Debug, Clone)]
struct Crossover {
    low: [Biquad; 2],
    /// Gives the low band the phase the other two get at the upper crossover.
    low_phase: Biquad,
    rest: [Biquad; 2],
    mid: [Biquad; 2],
    high: [Biquad; 2],
}

impl Crossover {
    fn new(rate: f64) -> Self {
        let [lower, upper] = CROSSOVERS_HZ;
        let two = |shape, hz| [Biquad::new(shape, hz, rate); 2];
        Self {
            low: two(Shape::Low, lower),
            low_phase: Biquad::new(Shape::All, upper, rate),
            rest: two(Shape::High, lower),
            mid: two(Shape::Low, upper),
            high: two(Shape::High, upper),
        }
    }

    fn next(&mut self, x: f64) -> [f64; 3] {
        fn through(stages: &mut [Biquad; 2], x: f64) -> f64 {
            stages.iter_mut().fold(x, |x, stage| stage.next(x))
        }
        let low = through(&mut self.low, x);
        let rest = through(&mut self.rest, x);
        [
            self.low_phase.next(low),
            through(&mut self.mid, rest),
            through(&mut self.high, rest),
        ]
    }
}

/// Filters the stereo output, crossfading when another band is chosen.
#[derive(Debug)]
pub(crate) struct Monitor {
    channels: [Crossover; 2],
    clean: Crossover,
    weights: [f32; 4],
    step: f32,
}

impl Monitor {
    pub(crate) fn new(rate: f32, fade_step: f32) -> Self {
        let clean = Crossover::new(f64::from(rate));
        Self {
            channels: [clean.clone(), clean.clone()],
            clean,
            weights: Band::Full.weights(),
            step: fade_step,
        }
    }

    /// Forget past audio. Only while nothing is heard.
    pub(crate) fn reset(&mut self, band: Band) {
        for channel in &mut self.channels {
            channel.clone_from(&self.clean);
        }
        self.weights = band.weights();
    }

    /// The filters run even when bypassed, so a band can fade in with the
    /// sound already in it.
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn next(&mut self, frame: Frame, band: Band) -> Frame {
        let step = self.step;
        for (weight, target) in self.weights.iter_mut().zip(band.weights()) {
            *weight += (target - *weight).clamp(-step, step);
        }
        let [dry, wet @ ..] = self.weights;
        let mut out = [0.0; 2];
        for ((slot, x), channel) in out.iter_mut().zip(frame).zip(&mut self.channels) {
            let bands = channel.next(f64::from(x));
            *slot = if dry >= 1.0 {
                x
            } else {
                let heard: f64 = bands.iter().zip(wet).map(|(b, w)| b * f64::from(w)).sum();
                heard as f32 + x * dry
            };
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    /// Gain in dB of each band, and of their sum, for a steady tone.
    fn gains(hz: f64) -> [f64; 4] {
        let mut filter = Crossover::new(RATE);
        let mut power = [0.0f64; 5];
        for n in 0..96_000 {
            let x = (std::f64::consts::TAU * hz * f64::from(n) / RATE).sin();
            let [l, m, h] = filter.next(x);
            if n >= 48_000 {
                for (p, y) in power.iter_mut().zip([l, m, h, l + m + h, x]) {
                    *p += y * y;
                }
            }
        }
        std::array::from_fn(|i| 10.0 * (power[i] / power[4]).log10())
    }

    #[test]
    fn the_bands_add_up_to_a_flat_response() {
        for hz in [
            20.0, 75.0, 150.0, 300.0, 1_000.0, 4_000.0, 8_000.0, 20_000.0,
        ] {
            let [.., sum] = gains(hz);
            assert!(sum.abs() < 0.001, "{sum} dB at {hz} Hz");
        }
    }

    #[test]
    fn each_band_meets_the_next_at_minus_six_db_and_falls_steeply() {
        let [low, mid, _, _] = gains(150.0);
        assert!((low + 6.02).abs() < 0.05 && (mid + 6.02).abs() < 0.05);
        let [_, mid, high, _] = gains(4_000.0);
        assert!((mid + 6.02).abs() < 0.05 && (high + 6.02).abs() < 0.05);
        // Two octaves away: about 48 dB down.
        assert!(gains(600.0)[0] < -46.0);
        assert!(gains(1_000.0)[2] < -46.0);
        assert!(gains(1_000.0)[1].abs() < 0.1);
    }
}
