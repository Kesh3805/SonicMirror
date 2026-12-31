//! Lining up two recordings of the library and showing what differs.

use serde::Serialize;
use sonic_catalog::TrackRecord;
use sonic_core::alignment::{Alignment, MAX_LAG_SECONDS, Take, align};
use sonic_core::analysis::AnalysisError;
use sonic_core::difference::{Difference, difference};
use sonic_core::dsp::fold::to_stereo;
use sonic_core::dsp::resample::{MonoResampler, downmix_mean};

use crate::library::{LibraryService, Result, RuntimeError};
use crate::listening::Stretch;
use crate::scan::open_stream;

/// Longest stretch examined at once. Bounds memory to about 130 MB.
pub const MAX_EXAMINED_MS: f64 = 300_000.0;
/// Highest rate compared at.
const MAX_RATE: u32 = 48_000;

/// Whether and how B lines up with A, and what then differs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalComparison {
    pub alignment: Alignment,
    /// Absent when the alignment was withheld.
    pub difference: Option<Difference>,
}

/// `[start_ms, end_ms)` of a track as the mean of the two sides that are
/// played, at `rate`.
fn read(track: &TrackRecord, rate: u32, start_ms: f64, end_ms: f64) -> Result<Vec<f32>> {
    let mut stream = open_stream(&track.path)?;
    let native = stream.properties().sample_rate;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let frame = |ms: f64| (ms * f64::from(native) / 1000.0).round() as u64;
    let (mut at, end) = (frame(start_ms), frame(end_ms));
    if at > 0 {
        stream.seek(at).map_err(AnalysisError::from)?;
    }
    let mut resampler = MonoResampler::new(native, rate);
    let mut out = Vec::new();
    let (mut left, mut right, mut stereo, mut mono) = (vec![], vec![], vec![], vec![]);
    while at < end {
        let Some(block) = stream.next_block().map_err(AnalysisError::from)? else {
            break;
        };
        let room = usize::try_from(end - at).unwrap_or(usize::MAX);
        let frames = block.frames().min(room);
        at += frames as u64;
        let samples = &block.samples[..frames * block.channels];
        to_stereo(samples, block.channels, &mut left, &mut right);
        stereo.clear();
        stereo.extend(left.iter().zip(&right).flat_map(|(l, r)| [*l, *r]));
        downmix_mean(&stereo, 2, &mut mono);
        resampler.push(&mono, &mut |b| out.extend_from_slice(b));
    }
    resampler.finish(&mut |b| out.extend_from_slice(b));
    Ok(out)
}

impl LibraryService {
    /// Line the right recording up with the left one over a stretch of the
    /// left one, at most [`MAX_EXAMINED_MS`] long, and compare them there.
    /// `allow_drift` permits correcting a constant speed difference.
    ///
    /// # Errors
    ///
    /// Fails if a track does not exist or its file cannot be decoded.
    pub fn compare_signals(
        &self,
        left: &str,
        right: &str,
        stretch: Option<Stretch>,
        allow_drift: bool,
    ) -> Result<SignalComparison> {
        if left == right {
            return Err(RuntimeError::SameTrack);
        }
        let (left, right) = (self.track(left)?, self.track(right)?);
        let start = stretch.map_or(0.0, |s| s.start_ms.max(0.0));
        let longest = start + MAX_EXAMINED_MS;
        let end = stretch.map_or(longest, |s| s.end_ms.clamp(start, longest));
        let rate = open_stream(&left.path)?
            .properties()
            .sample_rate
            .min(open_stream(&right.path)?.properties().sample_rate)
            .min(MAX_RATE);
        let margin = MAX_LAG_SECONDS * 1000.0;
        let other_start = (start - margin).max(0.0);
        let (a, b) = std::thread::scope(|s| {
            let other = s.spawn(|| read(&right, rate, other_start, end + margin));
            let a = read(&left, rate, start, end);
            let b = other
                .join()
                .unwrap_or_else(|_| Err(RuntimeError::Io(std::io::ErrorKind::InvalidData.into())));
            (a, b)
        });
        let (a, b) = (a?, b?);
        let take = Take {
            a: &a,
            b: &b,
            sample_rate: rate,
            a_start_ms: start,
            b_start_ms: other_start,
        };
        let aligned = align(&take, allow_drift);
        Ok(SignalComparison {
            difference: difference(&a, &aligned),
            alignment: aligned.alignment,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sonic_core::media::wav;
    use std::sync::atomic::AtomicBool;

    /// Short sweeps at irregular times, defined in continuous time so that any
    /// rate and delay samples the same sound.
    fn sound(rate: u32, seconds: f64, delay: f64, gain: f64) -> Vec<f32> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let len = (seconds * f64::from(rate)) as u32;
        (0..len)
            .map(|n| {
                let t = f64::from(n) / f64::from(rate) - delay;
                if t < 0.0 {
                    return 0.0;
                }
                let slot = (t / 0.37).floor();
                let s = t - slot * 0.37;
                let hz = 300.0 + 4_000.0 * (slot * 0.618_034).fract();
                let shape = (std::f64::consts::PI * s / 0.37).sin().powi(2);
                let turn = std::f64::consts::TAU * (hz * s + 1_500.0 * s * s);
                #[allow(clippy::cast_possible_truncation)]
                {
                    (gain * shape * turn.sin()) as f32
                }
            })
            .collect()
    }

    #[test]
    fn a_later_quieter_copy_at_another_rate_lines_up() {
        let dir = std::env::temp_dir().join(format!("sonicmirror-align-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let files = [
            ("a.wav", 22_050, sound(22_050, 14.0, 0.0, 0.6)),
            ("b.wav", 44_100, sound(44_100, 16.0, 1.2345, 0.3)),
        ];
        for (name, rate, signal) in files {
            std::fs::write(dir.join(name), wav::encode_pcm16(&signal, 1, rate)).unwrap();
        }
        let library = LibraryService::open(&dir.join("data")).unwrap();
        let never = AtomicBool::new(false);
        let id = |name: &str| library.import_and_analyze(&dir.join(name), &never).unwrap();
        let (a, b) = (id("a.wav"), id("b.wav"));

        let whole = library.compare_signals(&a, &b, None, false).unwrap();
        let m = &whole.alignment;
        assert_eq!(m.withheld, None, "{m:?}");
        assert!((m.offset_ms - 1_234.5).abs() < 0.01, "{}", m.offset_ms);
        assert!((m.gain_db + 6.02).abs() < 0.05, "{}", m.gain_db);
        assert!((m.validated_ms - 14_000.0).abs() < 1.0);
        let left = whole.difference.unwrap().residual_db;
        assert!(left < -45.0, "{left}");

        // The same offset from a passage inside the track, both ways round.
        let passage = Stretch {
            start_ms: 4_000.0,
            end_ms: 12_000.0,
        };
        let part = library
            .compare_signals(&b, &a, Some(passage), false)
            .unwrap();
        assert!((part.alignment.offset_ms + 1_234.5).abs() < 0.01);
        assert!((part.alignment.examined.start_ms - 4_000.0).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
