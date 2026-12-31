//! A quick first look at a recording: texture measured from a few short
//! windows, so a new library can be searched by sound long before every file
//! has been decoded in full.
//!
//! A scout result is a sample, not a measurement of the track. It carries the
//! windows it heard, is never stored as an analysis, and contains nothing that
//! only makes sense over the whole recording (loudness, dynamics, tempo).

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::analysis::AnalysisError;
use crate::domain::{AudioFeature, FeatureValue};
use crate::dsp::resample::{MonoResampler, downmix_mean};
use crate::dsp::spectral::{SpectralAnalyzer, SpectralConfig};
use crate::media::DecodedStream;
use crate::similarity::vector::TEXTURE_KEYS;

/// Version of the window layout and pooling.
pub const SCOUT_VERSION: &str = "scout/1.0.0";

pub const WINDOWS: u64 = 4;
pub const WINDOW_SECONDS: u64 = 5;
/// Shorter recordings are not scouted: a full pass is nearly as quick.
pub const MIN_SECONDS: u64 = 3 * WINDOWS * WINDOW_SECONDS;

/// A stretch of the recording that was heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scout {
    pub windows: Vec<Window>,
    pub features: Vec<AudioFeature>,
}

/// Sample a recording at the centres of [`WINDOWS`] equal parts. Returns
/// `None` when the length is unknown or too short, or the file cannot seek.
///
/// # Errors
///
/// Returns [`AnalysisError::Cancelled`] if `cancelled` becomes true, or a media
/// error if decoding fails.
pub fn scout(
    stream: &mut DecodedStream,
    cancelled: &AtomicBool,
) -> Result<Option<Scout>, AnalysisError> {
    let rate = u64::from(stream.properties().sample_rate);
    let Some(total) = stream
        .properties()
        .declared_frames
        .filter(|f| *f >= MIN_SECONDS * rate)
    else {
        return Ok(None);
    };
    let length = WINDOW_SECONDS * rate;
    let mut windows = Vec::new();
    let mut heard = Vec::new();
    for i in 0..WINDOWS {
        let start = total / (2 * WINDOWS) * (2 * i + 1) - length / 2;
        if stream.seek(start).is_err() {
            return Ok(None);
        }
        let (features, frames) = listen(stream, length, cancelled)?;
        // A file shorter than it declares ends inside a window.
        if frames < length {
            return Ok(None);
        }
        windows.push(Window {
            start_ms: start * 1000 / rate,
            end_ms: (start + length) * 1000 / rate,
        });
        heard.push(features);
    }
    Ok(Some(Scout {
        windows,
        features: TEXTURE_KEYS.iter().map(|key| pool(key, &heard)).collect(),
    }))
}

/// Measure the next `length` frames. Each window has its own analyzer, so the
/// jump between two windows is never heard as a change in the music.
fn listen(
    stream: &mut DecodedStream,
    length: u64,
    cancelled: &AtomicBool,
) -> Result<(Vec<AudioFeature>, u64), AnalysisError> {
    let config = SpectralConfig::default();
    let mut resampler = MonoResampler::new(stream.properties().sample_rate, config.sample_rate);
    let mut spectral = SpectralAnalyzer::new(config);
    let mut mono = Vec::new();
    let mut frames = 0;
    while frames < length {
        if cancelled.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        let Some(block) = stream.next_block()? else {
            break;
        };
        let wanted = usize::try_from(length - frames).unwrap_or(usize::MAX);
        let take = block.frames().min(wanted);
        downmix_mean(
            &block.samples[..take * block.channels],
            block.channels,
            &mut mono,
        );
        resampler.push(&mono, &mut |b| {
            spectral.push(b);
        });
        frames += take as u64;
    }
    resampler.finish(&mut |b| {
        spectral.push(b);
    });
    let mut features = spectral.finish();
    features.extend(spectral.mfcc_features());
    Ok((features, frames))
}

/// The mean of one feature over the windows where it could be measured.
fn pool(key: &str, windows: &[Vec<AudioFeature>]) -> AudioFeature {
    let all: Vec<&AudioFeature> = windows
        .iter()
        .filter_map(|w| w.iter().find(|f| f.key == key))
        .collect();
    let version = all.first().map_or_else(
        || SCOUT_VERSION.to_owned(),
        |f| format!("{}+{SCOUT_VERSION}", f.algorithm_version),
    );
    let unit = all.first().and_then(|f| f.unit.as_deref());
    let valid: Vec<&FeatureValue> = all
        .iter()
        .filter(|f| f.is_valid())
        .filter_map(|f| f.value.as_ref())
        .collect();
    let n = valid.len() as f64;
    match valid.first() {
        Some(FeatureValue::Scalar(_)) => {
            let sum: f64 = valid
                .iter()
                .map(|v| match v {
                    FeatureValue::Scalar(x) => *x,
                    FeatureValue::Vector(_) => f64::NAN,
                })
                .sum();
            AudioFeature::scalar(key, sum / n, unit, version)
        }
        Some(FeatureValue::Vector(first)) => {
            let mut mean = vec![0.0; first.len()];
            for v in &valid {
                if let FeatureValue::Vector(v) = v {
                    for (m, x) in mean.iter_mut().zip(v) {
                        *m += x / n;
                    }
                }
            }
            AudioFeature::vector(key, mean, unit, version)
        }
        None => AudioFeature::unavailable(key, unit, version, "silent_windows"),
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

    fn open(signal: &[f32]) -> DecodedStream {
        let bytes = wav::encode_pcm16(signal, 1, RATE);
        DecodedStream::open(Box::new(Cursor::new(bytes)), Some("wav")).unwrap()
    }

    fn run(signal: &[f32]) -> Option<Scout> {
        scout(&mut open(signal), &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn a_steady_sound_measures_the_same_as_the_full_pass() {
        let signal = synth::white_noise(RATE, 80.0, 0.3, 7);
        let quick = run(&signal).unwrap();
        let full = analyze(&mut open(&signal), &AtomicBool::new(false)).unwrap();
        for f in &quick.features {
            let whole = full.features.iter().find(|w| w.key == f.key).unwrap();
            let (Some(FeatureValue::Scalar(a)), Some(FeatureValue::Scalar(b))) =
                (&f.value, &whole.value)
            else {
                continue;
            };
            assert!((a - b).abs() <= 0.02 * b.abs(), "{}: {a} vs {b}", f.key);
            assert!(f.algorithm_version.ends_with(SCOUT_VERSION));
        }
        assert_eq!(quick.features.len(), TEXTURE_KEYS.len());
    }

    #[test]
    fn windows_are_disclosed_and_centred_in_equal_parts() {
        let quick = run(&synth::white_noise(RATE, 80.0, 0.3, 7)).unwrap();
        let starts: Vec<u64> = quick.windows.iter().map(|w| w.start_ms).collect();
        assert_eq!(starts, vec![7_500, 27_500, 47_500, 67_500]);
        assert!(
            quick
                .windows
                .iter()
                .all(|w| w.end_ms - w.start_ms == WINDOW_SECONDS * 1000)
        );
    }

    #[test]
    fn short_recordings_are_left_to_the_full_pass() {
        assert_eq!(run(&synth::white_noise(RATE, 59.0, 0.3, 7)), None);
    }

    #[test]
    fn silence_is_unavailable_not_zero() {
        let quick = run(&synth::silence(RATE, 61.0)).unwrap();
        assert!(
            quick
                .features
                .iter()
                .filter(|f| !f.is_valid())
                .all(|f| f.value.is_none())
        );
        assert!(quick.features.iter().any(|f| !f.is_valid()));
    }
}
