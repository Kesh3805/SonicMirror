//! Compact streams of a recording over time, kept so that what happens within it
//! can be computed later without decoding it again.
//!
//! Ten times a second: level, spectral tilt, twelve pitch classes and twelve
//! timbre coefficients. Forty-three times a second: how strongly the low, middle
//! and high bands set in, since rhythm is lost at ten. A value takes one byte;
//! [`MISSING`] marks what could not be measured, which is not the same as zero.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

use super::mfcc::MfccExtractor;
use super::tonal::{self, CLASSES, ChromaBuilder, ConstantQ};
use crate::domain::AudioFeature;

/// Format version of the serialized artifact. Bump on layout changes.
pub const FORMAT_VERSION: u16 = 1;
/// Version of the measurements. Bump when results can change.
pub const ALGORITHM_VERSION: &str = "streams/1.0.0";
/// Frames per second of all streams but the onsets.
pub const RATE: u32 = 10;
/// Edges in Hz between the three onset bands, as in the band monitor.
pub const ONSET_EDGES_HZ: [f64; 2] = [150.0, 4000.0];
pub const ONSET_BANDS: usize = 3;
pub const TIMBRES: usize = 12;
pub const LANES: usize = 2 + CLASSES + TIMBRES;
/// The byte for a value that could not be measured.
pub const MISSING: i8 = i8::MIN;

const FRAME: usize = 8192;
/// Level below which a stretch counts as silent, in dB re full scale (RMS).
const SILENT_DB: f32 = -100.0;
const MAGIC: &[u8; 4] = b"SMST";
/// Most bytes an artifact may unpack to: about a day and a half of audio.
const MAX_UNPACKED: usize = 64 << 20;

/// One quantized stream.
#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    offset: f32,
    step: f32,
    values: Vec<i8>,
}

impl Lane {
    /// Bytes for values on a fixed scale of `step` around `offset`.
    #[allow(clippy::cast_possible_truncation)]
    fn fixed(values: &[Option<f32>], offset: f32, step: f32) -> Self {
        let byte = |v: &Option<f32>| {
            v.map_or(MISSING, |v| {
                ((v - offset) / step).round().clamp(-127.0, 127.0) as i8
            })
        };
        Self {
            offset,
            step,
            values: values.iter().map(byte).collect(),
        }
    }

    /// Bytes on a scale that just spans the values.
    fn spanning(values: &[Option<f32>]) -> Self {
        let range = values
            .iter()
            .flatten()
            .fold((f32::MAX, f32::MIN), |r, v| (r.0.min(*v), r.1.max(*v)));
        let (low, high) = if range.0 <= range.1 {
            range
        } else {
            (0.0, 0.0)
        };
        Self::fixed(
            values,
            f32::midpoint(low, high),
            ((high - low) / 254.0).max(1e-9),
        )
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, i: usize) -> Option<f32> {
        let v = *self.values.get(i)?;
        (v != MISSING).then(|| self.offset + f32::from(v) * self.step)
    }

    pub fn values(&self) -> impl Iterator<Item = Option<f32>> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }
}

/// The streams of one recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Streams {
    /// Level, tilt, pitch classes, timbre: all equally long.
    lanes: Vec<Lane>,
    onsets: Vec<Lane>,
    onset_rate: f32,
}

impl Streams {
    pub fn frames(&self) -> usize {
        self.lanes[0].len()
    }

    /// RMS level in dB re full scale, of the mono mix.
    pub fn level(&self) -> &Lane {
        &self.lanes[0]
    }

    /// Slope of the spectrum in dB per octave.
    pub fn tilt(&self) -> &Lane {
        &self.lanes[1]
    }

    fn vectors<const N: usize>(&self, first: usize) -> Vec<Option<[f32; N]>> {
        (0..self.frames())
            .map(|i| {
                let mut out = [0.0; N];
                for (o, lane) in out.iter_mut().zip(&self.lanes[first..]) {
                    *o = lane.get(i)?;
                }
                Some(out)
            })
            .collect()
    }

    pub fn chroma(&self) -> Vec<Option<[f32; CLASSES]>> {
        self.vectors(2)
    }

    /// Mel-frequency cepstral coefficients 1 to 12.
    pub fn timbre(&self) -> Vec<Option<[f32; TIMBRES]>> {
        self.vectors(2 + CLASSES)
    }

    /// Onset strength of the low, middle and high band, in mean dB of rise.
    pub fn onsets(&self) -> Vec<[f32; ONSET_BANDS]> {
        (0..self.onsets[0].len())
            .map(|i| std::array::from_fn(|b| self.onsets[b].get(i).unwrap_or(0.0)))
            .collect()
    }

    pub fn onset_rate(&self) -> f64 {
        f64::from(self.onset_rate)
    }

    /// `"SMST" u16 version`, then packed with zstd: `f32 onset rate`, and twice
    /// `u32 lanes u32 values`, a scale per lane and the bytes lane by lane.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut raw = self.onset_rate.to_le_bytes().to_vec();
        for lanes in [&self.lanes, &self.onsets] {
            #[allow(clippy::cast_possible_truncation)]
            for n in [lanes.len() as u32, lanes[0].len() as u32] {
                raw.extend_from_slice(&n.to_le_bytes());
            }
            for lane in lanes {
                raw.extend_from_slice(&lane.offset.to_le_bytes());
                raw.extend_from_slice(&lane.step.to_le_bytes());
            }
            for lane in lanes {
                raw.extend(lane.values.iter().map(|v| v.cast_unsigned()));
            }
        }
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        // Compressing in memory fails only when memory runs out.
        out.extend(zstd::bulk::compress(&raw, 9).unwrap_or_default());
        out
    }

    /// # Errors
    ///
    /// Rejects damaged data, a wrong magic number or an unknown version.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, &'static str> {
        const DAMAGED: &str = "damaged stream artifact";
        let packed = bytes.strip_prefix(MAGIC).ok_or("not a stream artifact")?;
        let (version, packed) = packed.split_first_chunk().ok_or(DAMAGED)?;
        if u16::from_le_bytes(*version) != FORMAT_VERSION {
            return Err("unsupported stream format version");
        }
        let raw = zstd::bulk::decompress(packed, MAX_UNPACKED).map_err(|_| DAMAGED)?;
        let mut rest = raw.as_slice();
        let word = |rest: &mut &[u8]| -> Result<[u8; 4], &'static str> {
            let (w, r) = rest.split_first_chunk().ok_or(DAMAGED)?;
            *rest = r;
            Ok(*w)
        };
        let onset_rate = f32::from_le_bytes(word(&mut rest)?);
        let mut read = |expected: usize| -> Result<Vec<Lane>, &'static str> {
            let lanes = u32::from_le_bytes(word(&mut rest)?) as usize;
            let length = u32::from_le_bytes(word(&mut rest)?) as usize;
            if lanes != expected || rest.len() < lanes * 8 + lanes.saturating_mul(length) {
                return Err(DAMAGED);
            }
            let mut out = Vec::with_capacity(lanes);
            for _ in 0..lanes {
                out.push(Lane {
                    offset: f32::from_le_bytes(word(&mut rest)?),
                    step: f32::from_le_bytes(word(&mut rest)?),
                    values: Vec::new(),
                });
            }
            for lane in &mut out {
                let (values, r) = rest.split_at(length);
                lane.values = values.iter().map(|v| v.cast_signed()).collect();
                rest = r;
            }
            Ok(out)
        };
        let (lanes, onsets) = (read(LANES)?, read(ONSET_BANDS)?);
        if rest.is_empty() && onset_rate > 0.0 && onset_rate.is_finite() {
            Ok(Self {
                lanes,
                onsets,
                onset_rate,
            })
        } else {
            Err(DAMAGED)
        }
    }
}

/// Fed mono samples at the analysis rate.
pub struct StreamsBuilder {
    fft: Arc<dyn Fft<f32>>,
    hop: usize,
    bin_hz: f64,
    pending: Vec<f32>,
    received: usize,
    spectrum: Vec<Complex32>,
    power: Vec<f64>,
    pitches: Vec<f32>,
    constant_q: ConstantQ,
    mfcc: MfccExtractor,
    chroma: ChromaBuilder,
    level: Vec<Option<f32>>,
    tilt: Vec<Option<f32>>,
    timbre: Vec<Option<[f32; TIMBRES]>>,
}

impl std::fmt::Debug for StreamsBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamsBuilder")
            .field("frames", &self.level.len())
            .finish_non_exhaustive()
    }
}

impl StreamsBuilder {
    pub fn new(sample_rate: u32) -> Self {
        let hop = (sample_rate / RATE) as usize;
        Self {
            fft: FftPlanner::new().plan_fft_forward(FRAME),
            hop,
            bin_hz: f64::from(sample_rate) / FRAME as f64,
            pending: vec![0.0; Self::lead(hop)],
            received: 0,
            spectrum: vec![Complex32::default(); FRAME],
            power: vec![0.0; FRAME / 2 + 1],
            pitches: Vec::new(),
            constant_q: ConstantQ::new(sample_rate, FRAME),
            mfcc: MfccExtractor::new(sample_rate, FRAME / 2 + 1),
            chroma: ChromaBuilder::default(),
            level: Vec::new(),
            tilt: Vec::new(),
            timbre: Vec::new(),
        }
    }

    /// Silence before the first sample, so that a frame is centred on its tenth
    /// of a second.
    const fn lead(hop: usize) -> usize {
        FRAME / 2 - hop / 2
    }

    pub fn push(&mut self, samples: &[f32]) {
        self.received += samples.len();
        self.feed(samples, self.hop);
    }

    fn feed(&mut self, samples: &[f32], last: usize) {
        self.pending.extend_from_slice(samples);
        let mut start = 0;
        while self.pending.len() - start >= FRAME {
            self.frame(start, last);
            start += self.hop;
        }
        self.pending.drain(..start);
    }

    #[allow(clippy::cast_possible_truncation)]
    fn frame(&mut self, start: usize, own: usize) {
        let input = &self.pending[start..start + FRAME];
        let lead = Self::lead(self.hop);
        let own = &input[lead..lead + own];
        let mean = own.iter().map(|x| f64::from(x * x)).sum::<f64>() / own.len() as f64;
        let level = (10.0 * mean.max(1e-20).log10()) as f32;
        self.level.push(Some(level.max(SILENT_DB)));
        if level <= SILENT_DB {
            self.tilt.push(None);
            self.timbre.push(None);
            self.chroma.push(&[]);
            return;
        }
        for (c, x) in self.spectrum.iter_mut().zip(input) {
            *c = Complex32::new(*x, 0.0);
        }
        self.fft.process(&mut self.spectrum);
        self.constant_q
            .amplitudes(&self.spectrum, &mut self.pitches);
        self.chroma.push(&self.pitches);
        // A Hann window, applied to the spectrum instead of the samples. Its
        // scale is that of the 2048-sample frames used everywhere else.
        for (k, p) in self.power.iter_mut().enumerate() {
            let at = |k: usize| self.spectrum[k % FRAME];
            let sides = at(k + 1) + at(k + FRAME - 1);
            *p = f64::from((at(k) * 0.5 - sides * 0.25).norm_sqr()) / 16.0;
        }
        self.tilt.push(tilt(&self.power, self.bin_hz));
        let c = self.mfcc.coefficients(&self.power);
        self.timbre
            .push(Some(std::array::from_fn(|i| c[i + 1] as f32)));
    }

    /// The streams, the tuning and the mean chroma. `onsets` are those of the
    /// spectral analyzer, `onset_rate` times a second.
    #[allow(clippy::cast_possible_truncation)]
    pub fn finish(
        mut self,
        onsets: &[[f32; ONSET_BANDS]],
        onset_rate: f64,
    ) -> (Streams, Vec<AudioFeature>) {
        // Whole tenths went through as they filled; the rest is one short one.
        let total = self.received.div_ceil(self.hop);
        while self.level.len() < total {
            let own = (self.received - self.level.len() * self.hop).min(self.hop);
            let missing = FRAME - self.pending.len().min(FRAME);
            self.pending.resize(self.pending.len() + missing, 0.0);
            self.frame(0, own);
            self.pending.drain(..self.hop);
        }
        let tuning = self.chroma.tuning_cents();
        let chroma = self.chroma.finish();
        let features = features(tuning, &chroma);
        let mut lanes = vec![
            Lane::fixed(&self.level, -50.0, 0.5),
            Lane::fixed(&self.tilt, 0.0, 0.5),
        ];
        for class in 0..CLASSES {
            let values: Vec<_> = chroma.iter().map(|c| c.map(|c| c[class])).collect();
            lanes.push(Lane::fixed(&values, 0.5, 0.5 / 127.0));
        }
        for i in 0..TIMBRES {
            let values: Vec<_> = self.timbre.iter().map(|t| t.map(|t| t[i])).collect();
            lanes.push(Lane::spanning(&values));
        }
        let onsets = (0..ONSET_BANDS)
            .map(|b| Lane::spanning(&onsets.iter().map(|o| Some(o[b])).collect::<Vec<_>>()))
            .collect();
        let streams = Streams {
            lanes,
            onsets,
            onset_rate: onset_rate as f32,
        };
        (streams, features)
    }
}

fn features(tuning: Option<f64>, chroma: &[Option<[f32; CLASSES]>]) -> Vec<AudioFeature> {
    let v = tonal::ALGORITHM_VERSION;
    let heard = chroma.iter().flatten().count();
    if heard == 0 {
        let reason = if chroma.is_empty() {
            "signal_shorter_than_frame"
        } else {
            "digital_silence"
        };
        return vec![
            AudioFeature::unavailable("tuning_offset", Some("cents"), v, reason),
            AudioFeature::unavailable("chroma_mean", Some("ratio"), v, reason),
        ];
    }
    let mut mean = vec![0.0; CLASSES];
    for c in chroma.iter().flatten() {
        for (m, x) in mean.iter_mut().zip(c) {
            *m += f64::from(*x) / heard as f64;
        }
    }
    vec![
        match tuning {
            Some(cents) => AudioFeature::scalar("tuning_offset", cents, Some("cents"), v),
            None => {
                AudioFeature::unavailable("tuning_offset", Some("cents"), v, "no_common_tuning")
            }
        },
        AudioFeature::vector("chroma_mean", mean, Some("ratio"), v),
    ]
}

/// Slope of a line through the mean level of each octave from 62.5 Hz up.
/// Octaves more than 60 dB below the strongest count as 60 dB below.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn tilt(power: &[f64], bin_hz: f64) -> Option<f32> {
    let bin = |octave: i32| ((62.5 * 2f64.powi(octave) / bin_hz).round() as usize).min(power.len());
    let levels: Vec<f64> = (0..7)
        .map(|o| {
            let band = &power[bin(o)..bin(o + 1)];
            10.0 * (band.iter().sum::<f64>() / band.len().max(1) as f64)
                .max(1e-30)
                .log10()
        })
        .collect();
    let top = levels.iter().copied().fold(f64::MIN, f64::max);
    if top <= -200.0 {
        return None;
    }
    // Octaves −3 to 3; their squares add up to 28.
    let slope = levels
        .iter()
        .enumerate()
        .map(|(o, l)| (o as f64 - 3.0) * l.max(top - 60.0));
    Some((slope.sum::<f64>() / 28.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::FeatureStatus;
    use crate::dsp::synth;

    const SR: u32 = 22_050;

    fn streams(signal: &[f32], chunk: usize) -> (Streams, Vec<AudioFeature>) {
        let mut b = StreamsBuilder::new(SR);
        for part in signal.chunks(chunk) {
            b.push(part);
        }
        let onsets: Vec<[f32; 3]> = (0..86u8).map(|i| [f32::from(i), 0.0, 1.0]).collect();
        b.finish(&onsets, 43.066)
    }

    #[test]
    fn frames_are_tenths_of_a_second_centred_on_their_own_samples() {
        for (samples, frames) in [
            (0, 0),
            (1, 1),
            (2205, 1),
            (2206, 2),
            (22_050, 10),
            (30_000, 14),
        ] {
            let (s, _) = streams(&synth::white_noise(SR, 2.0, 0.2, 1)[..samples], 777);
            assert_eq!(s.frames(), frames, "{samples}");
        }
        // Sound only in the second half: its level is that of its own tenth.
        let mut signal = synth::silence(SR, 1.0);
        signal.extend(synth::sine(SR, 1.0, 1000.0, 0.5));
        let (s, _) = streams(&signal, 4096);
        assert_eq!(s.level().get(9), Some(-100.0));
        assert!((s.level().get(10).unwrap() + 9.03).abs() <= 0.26);
        assert_eq!((s.chroma()[9], s.tilt().get(9)), (None, None));
    }

    #[test]
    fn the_same_sound_gives_the_same_bytes_however_it_arrives() {
        let signal = synth::chirp(SR, 5.0, 100.0, 4000.0, 0.4);
        let bytes = streams(&signal, 1000).0.to_bytes();
        assert_eq!(bytes, streams(&signal, 9999).0.to_bytes());
    }

    #[test]
    fn tilt_falls_for_dark_sounds() {
        let dark = streams(&synth::sine(SR, 1.0, 100.0, 0.5), 4096).0;
        let bright = streams(&synth::sine(SR, 1.0, 6000.0, 0.5), 4096).0;
        assert!(dark.tilt().get(5).unwrap() < -3.0 && bright.tilt().get(5).unwrap() > 3.0);
        // White noise has equal power per bin.
        let flat = streams(&synth::white_noise(SR, 1.0, 0.5, 1), 4096).0;
        assert!(flat.tilt().get(5).unwrap().abs() <= 1.0);
    }

    #[test]
    fn a_stored_stream_reads_back_and_damage_is_noticed() {
        let mut signal = synth::white_noise(SR, 1.5, 0.3, 3);
        signal.extend(synth::silence(SR, 1.5));
        let (s, _) = streams(&signal, 4096);
        let bytes = s.to_bytes();
        let back = Streams::from_bytes(&bytes).unwrap();
        assert_eq!(back, s);
        assert!((back.onsets()[50][0] - 50.0).abs() < 0.2);
        assert!((back.onset_rate() - 43.066).abs() < 1e-3);

        assert!(Streams::from_bytes(b"SMSG").is_err());
        assert!(Streams::from_bytes(b"SMST").is_err());
        assert!(Streams::from_bytes(&bytes[..bytes.len() - 9]).is_err());
        let mut newer = bytes.clone();
        newer[4] = 9;
        assert_eq!(
            Streams::from_bytes(&newer),
            Err("unsupported stream format version")
        );
        // Well packed, but with lengths that do not hold.
        let mut raw = 43.0f32.to_le_bytes().to_vec();
        raw.extend([26, 0, 0, 0, 255, 255, 255, 255]);
        let mut lying = b"SMST\x01\x00".to_vec();
        lying.extend(zstd::bulk::compress(&raw, 1).unwrap());
        assert!(Streams::from_bytes(&lying).is_err());
    }

    #[test]
    fn silence_has_no_tuning_or_chroma() {
        let (_, features) = streams(&synth::silence(SR, 2.0), 4096);
        assert!(
            features
                .iter()
                .all(|f| f.status == FeatureStatus::Unavailable)
        );
    }
}
