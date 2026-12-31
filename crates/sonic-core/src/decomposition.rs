//! A recording split into what is held, what is struck, and the rest: each as
//! a waveform envelope and a spectrogram.
//!
//! The parts come from [`crate::dsp::hpss`] and are derived estimates, not the
//! recording's stems. They are computed when asked for and not stored. Added
//! together they are the mono signal that was analyzed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

use crate::analysis::AnalysisError;
use crate::dsp::hpss::{Separated, Separator};
use crate::dsp::resample::{MonoResampler, downmix_mean};
use crate::dsp::spectral::SpectralConfig;
use crate::dsp::spectrogram::{Spectrogram, SpectrogramBuilder};
use crate::dsp::waveform::{EnvelopeBuilder, WaveformEnvelope};
use crate::dsp::window::hann;
use crate::media::DecodedStream;

/// One part of a recording.
#[derive(Debug)]
pub struct Part {
    pub waveform: WaveformEnvelope,
    pub spectrogram: Spectrogram,
}

#[derive(Debug)]
pub struct Decomposition {
    pub harmonic: Part,
    pub percussive: Part,
    pub residual: Part,
}

/// Separate a whole recording.
///
/// # Errors
///
/// Returns [`AnalysisError::Cancelled`] if `cancelled` becomes true, a media
/// error if decoding fails, or [`AnalysisError::Empty`] when no samples decode.
pub fn decompose(
    stream: &mut DecodedStream,
    cancelled: &AtomicBool,
) -> Result<Decomposition, AnalysisError> {
    let config = SpectralConfig::default();
    let rate = stream.properties().sample_rate;
    let mut resampler = MonoResampler::new(rate, config.sample_rate);
    let mut splitter = Splitter::new(config);
    let mut mono = Vec::new();
    while let Some(block) = stream.next_block()? {
        if cancelled.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        downmix_mean(block.samples, block.channels, &mut mono);
        resampler.push(&mono, &mut |b| splitter.push(b));
    }
    resampler.finish(&mut |b| splitter.push(b));
    splitter.finish().ok_or(AnalysisError::Empty)
}

struct Splitter {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    hop: usize,
    pending: Vec<f32>,
    scratch: Vec<Complex32>,
    separator: Separator,
    parts: Parts,
    samples: usize,
}

/// Puts separated frames back together.
struct Parts {
    inverse: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    hop: usize,
    spectrum: Vec<Complex32>,
    power: Vec<f64>,
    /// Harmonic and percussive, then the residual: overlapping frames summed.
    sums: [Vec<Complex32>; 2],
    images: [SpectrogramBuilder; 3],
    envelopes: [EnvelopeBuilder; 3],
    /// Samples of padding before the recording still to leave out.
    skip: usize,
    /// Samples of the recording still to come, once its length is known.
    /// Frames come out late enough for that to be before the last ones.
    left: usize,
    /// Frames put together so far, and how many of them the recording's own
    /// spectrogram has.
    frames: usize,
    drawn: std::ops::Range<usize>,
    samples: Vec<f32>,
    #[cfg(test)]
    heard: [Vec<f32>; 3],
}

impl Splitter {
    fn new(config: SpectralConfig) -> Self {
        let (frame, hop) = (config.frame_size, config.hop_size);
        let mut planner = FftPlanner::new();
        let window = hann(frame);
        Self {
            fft: planner.plan_fft_forward(frame),
            hop,
            // Padded, so that the first samples are covered by full overlap.
            pending: vec![0.0; frame - hop],
            scratch: vec![Complex32::default(); frame],
            separator: Separator::new(frame / 2 + 1),
            parts: Parts {
                inverse: planner.plan_fft_inverse(frame),
                window: window.clone(),
                hop,
                spectrum: vec![Complex32::default(); frame],
                power: vec![0.0; frame / 2 + 1],
                sums: std::array::from_fn(|_| vec![Complex32::default(); frame]),
                images: std::array::from_fn(|_| {
                    SpectrogramBuilder::new(config.sample_rate, frame, hop)
                }),
                envelopes: std::array::from_fn(|_| EnvelopeBuilder::new(config.sample_rate)),
                skip: frame - hop,
                left: usize::MAX,
                frames: 0,
                drawn: (frame - hop) / hop..usize::MAX,
                samples: Vec::with_capacity(hop),
                #[cfg(test)]
                heard: Default::default(),
            },
            window,
            samples: 0,
        }
    }

    fn push(&mut self, samples: &[f32]) {
        self.samples += samples.len();
        self.feed(samples);
    }

    fn feed(&mut self, samples: &[f32]) {
        self.pending.extend_from_slice(samples);
        let frame = self.window.len();
        let mut start = 0;
        while self.pending.len() - start >= frame {
            let input = &self.pending[start..start + frame];
            for ((c, x), w) in self.scratch.iter_mut().zip(input).zip(&self.window) {
                *c = Complex32::new(x * w, 0.0);
            }
            self.fft.process(&mut self.scratch);
            let parts = &mut self.parts;
            self.separator.push(&self.scratch, &mut |f| parts.add(f));
            start += self.hop;
        }
        self.pending.drain(..start);
    }

    fn finish(mut self) -> Option<Decomposition> {
        if self.samples == 0 {
            return None;
        }
        let (frame, hop) = (self.window.len(), self.hop);
        let whole = (self.samples + hop).saturating_sub(frame) / hop;
        self.parts.drawn.end = self.parts.drawn.start + whole;
        self.parts.left = self.samples - self.parts.emitted();
        // Enough silence to bring the last sample through every frame.
        self.feed(&vec![0.0; self.window.len()]);
        let parts = &mut self.parts;
        self.separator.finish(&mut |f| parts.add(f));
        self.parts.finish()
    }
}

impl Parts {
    fn add(&mut self, frame: &Separated<'_>) {
        let n = self.window.len();
        // Two real signals share a transform, as its real and imaginary part.
        let turn = Complex32::new(0.0, 1.0);
        for round in 0..2 {
            self.spectrum.fill(Complex32::default());
            for (part, unit) in [(0, Complex32::new(1.0, 0.0)), (1, turn)] {
                let part = part + 2 * round;
                if part > 2 {
                    continue;
                }
                let masks = frame.harmonic.iter().zip(frame.percussive);
                for (k, (c, (h, p))) in frame.spectrum.iter().zip(masks).enumerate() {
                    let x = c * [*h, *p, 1.0 - h - p][part];
                    self.power[k] = f64::from(x.norm_sqr());
                    self.spectrum[k] += x * unit;
                    if k > 0 && k < n / 2 {
                        self.spectrum[n - k] += x.conj() * unit;
                    }
                }
                if self.drawn.contains(&self.frames) {
                    self.images[part].push(&self.power);
                }
            }
            self.inverse.process(&mut self.spectrum);
            let sum = &mut self.sums[round];
            for ((s, x), w) in sum.iter_mut().zip(&self.spectrum).zip(&self.window) {
                *s += x * *w;
            }
        }
        // Squared Hann windows overlapping this much add up to a constant.
        let energy: f32 = self.window.iter().map(|w| w * w).sum();
        let scale = self.hop as f32 / (energy * n as f32);
        let skipped = self.skip.min(self.hop);
        let taken = (self.hop - skipped).min(self.left);
        for part in 0..3 {
            let done = &self.sums[part / 2][skipped..skipped + taken];
            self.samples.clear();
            self.samples.extend(
                done.iter()
                    .map(|c| scale * if part == 1 { c.im } else { c.re }),
            );
            self.envelopes[part].push(&self.samples, 1);
            #[cfg(test)]
            self.heard[part].extend(&self.samples);
        }
        self.skip -= skipped;
        self.left -= taken;
        self.frames += 1;
        for sum in &mut self.sums {
            sum.copy_within(self.hop.., 0);
            sum[n - self.hop..].fill(Complex32::default());
        }
    }

    /// Samples of the recording put together before its length was known.
    fn emitted(&self) -> usize {
        usize::MAX - self.left
    }

    fn finish(self) -> Option<Decomposition> {
        let mut parts = self
            .images
            .into_iter()
            .zip(self.envelopes)
            .map(|(image, envelope)| Part {
                waveform: envelope.finish(),
                spectrogram: image.finish(),
            });
        Some(Decomposition {
            harmonic: parts.next()?,
            percussive: parts.next()?,
            residual: parts.next()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::analysis::analyze;
    use crate::dsp::synth;
    use crate::media::wav;

    const RATE: u32 = 22_050;

    fn mixture(seconds: f64) -> Vec<f32> {
        let mut s = synth::sine(RATE, seconds, 440.0, 0.3);
        for (x, n) in s
            .iter_mut()
            .zip(synth::white_noise(RATE, seconds, 0.005, 3))
        {
            *x += n;
        }
        for x in s.iter_mut().skip(3_000).step_by(11_025) {
            *x += 0.6;
        }
        s
    }

    #[test]
    fn the_parts_add_up_to_the_recording_from_first_to_last_sample() {
        for length in [1, 300, 2_047, 2_048, 9_000, 40_001] {
            let input = &mixture(2.0)[..length];
            let mut s = Splitter::new(SpectralConfig::default());
            for part in input.chunks(701) {
                s.push(part);
            }
            // As `finish`, but keeping the samples.
            let (frame, hop) = (s.window.len(), s.hop);
            s.parts.left = s.samples - s.parts.emitted();
            s.feed(&vec![0.0; frame + hop]);
            let parts = &mut s.parts;
            s.separator.finish(&mut |f| parts.add(f));
            let heard = &s.parts.heard;
            assert!(heard.iter().all(|h| h.len() == length), "{length}");
            for (i, x) in input.iter().enumerate() {
                let sum = heard[0][i] + heard[1][i] + heard[2][i];
                assert!(
                    (sum - x).abs() < 1e-4,
                    "{length}: sample {i}: {sum} for {x}"
                );
            }
        }
    }

    #[test]
    fn the_views_line_up_with_those_of_the_whole_recording() {
        let bytes = wav::encode_pcm16(&mixture(5.0), 1, RATE);
        let open = || DecodedStream::open(Box::new(Cursor::new(bytes.clone())), Some("wav"));
        let never = AtomicBool::new(false);
        let whole = analyze(&mut open().unwrap(), &never).unwrap();
        let split = decompose(&mut open().unwrap(), &never).unwrap();
        for part in [&split.harmonic, &split.percussive, &split.residual] {
            assert_eq!(part.waveform.total_frames, whole.waveform.total_frames);
            assert_eq!(part.spectrogram.frames, whole.spectrogram.frames);
            assert_eq!(part.spectrogram.cells.len(), whole.spectrogram.cells.len());
        }
        // The click half a second in belongs to the percussive part.
        let peak = |p: &Part| {
            let buckets = &p.waveform.levels[0][61..66];
            buckets.iter().fold(0.0f32, |m, b| m.max(b.max))
        };
        assert!(peak(&split.percussive) > 0.4);
        assert!(peak(&split.harmonic) < 0.4);

        let stopped = decompose(&mut open().unwrap(), &AtomicBool::new(true));
        assert_eq!(stopped.unwrap_err().code(), "analysis.cancelled");
    }
}
