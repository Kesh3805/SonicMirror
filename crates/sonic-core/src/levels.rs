//! How loud two recordings are to a listener, and the fixed gains that make
//! them equal for an A/B comparison.
//!
//! Loudness is measured on the stereo signal playback produces, not only on
//! the channels in the file: a mono file is heard from both sides and is 3 LU
//! louder than its native measurement, and surround is folded down. Both
//! numbers are reported, so it stays clear which is which.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::analysis::AnalysisError;
use crate::dsp::fold::to_stereo;
use crate::dsp::level::{LevelStats, to_dbfs};
use crate::dsp::loudness::LoudnessMeter;
use crate::dsp::truepeak::TruePeakMeter;
use crate::media::DecodedStream;

/// Highest true peak a matched recording may reach. The margin covers
/// resampling to the output device.
pub const CEILING_DBTP: f64 = -1.0;

/// A stretch of a timeline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stretch {
    pub start_ms: f64,
    pub end_ms: f64,
}

/// The levels of one stretch of a recording.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Levels {
    pub channels: usize,
    pub sample_rate_hz: u32,
    /// Integrated loudness of the stereo signal that is played.
    pub played_lufs: Option<f64>,
    /// Integrated loudness of the file's own channels.
    pub native_lufs: Option<f64>,
    /// Why `played_lufs` is missing.
    pub reason: Option<&'static str>,
    /// Largest sample of the played signal.
    pub sample_peak_dbfs: Option<f64>,
    /// Largest value between samples too, 4× oversampled.
    pub true_peak_dbtp: Option<f64>,
}

/// Measure `[start_ms, end_ms)`, or to the end of the recording.
///
/// # Errors
///
/// Returns [`AnalysisError::Cancelled`] if `cancelled` becomes true, or a media
/// error if decoding fails.
pub fn measure(
    stream: &mut DecodedStream,
    start_ms: f64,
    end_ms: Option<f64>,
    cancelled: &AtomicBool,
) -> Result<Levels, AnalysisError> {
    let rate = stream.properties().sample_rate;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let frame = |ms: f64| (ms.max(0.0) * f64::from(rate) / 1000.0).round() as u64;
    let start = frame(start_ms);
    let end = end_ms.map_or(u64::MAX, frame);
    if start > 0 {
        stream.seek(start)?;
    }
    let mut at = start;
    let mut channels = usize::from(stream.properties().channels);
    let mut played = LoudnessMeter::new(rate, 2);
    let mut native: Option<LoudnessMeter> = None;
    let mut true_peak = TruePeakMeter::new(2);
    let mut sample_peak = 0.0f64;
    let (mut left, mut right, mut stereo) = (Vec::new(), Vec::new(), Vec::new());
    while at < end {
        if cancelled.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        let Some(block) = stream.next_block()? else {
            break;
        };
        let room = usize::try_from(end - at).unwrap_or(usize::MAX);
        let frames = block.frames().min(room);
        let samples = &block.samples[..frames * block.channels];
        at += frames as u64;
        channels = block.channels;
        to_stereo(samples, channels, &mut left, &mut right);
        stereo.clear();
        stereo.extend(left.iter().zip(&right).flat_map(|(l, r)| [*l, *r]));
        played.push(&stereo);
        true_peak.push(&stereo);
        sample_peak = sample_peak.max(LevelStats::measure(&stereo).peak);
        if channels != 2 {
            native
                .get_or_insert_with(|| LoudnessMeter::new(rate, channels))
                .push(samples);
        }
    }
    let heard = played.integrated();
    Ok(Levels {
        channels,
        sample_rate_hz: rate,
        played_lufs: heard.ok(),
        native_lufs: native.map_or(heard, |m| m.integrated()).ok(),
        reason: heard.err(),
        sample_peak_dbfs: to_dbfs(sample_peak),
        true_peak_dbtp: to_dbfs(true_peak.peak()),
    })
}

/// Fixed gains that make two recordings equally loud.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    /// Loudness both are played at.
    pub target_lufs: f64,
    /// Gain of each, never positive.
    pub gains_db: [f64; 2],
    /// How far the target was lowered to keep peaks below the ceiling.
    pub lowered_db: f64,
}

/// Bring the louder recording down to the quieter one, and both further down
/// if a true peak would pass the ceiling. `None` if either has no loudness.
pub fn matching(a: &Levels, b: &Levels) -> Option<Match> {
    let loudness = [a.played_lufs?, b.played_lufs?];
    let quieter = loudness[0].min(loudness[1]);
    let lowered_db = [a, b]
        .into_iter()
        .zip(loudness)
        .filter_map(|(l, own)| Some(l.true_peak_dbtp? + quieter - own - CEILING_DBTP))
        .fold(0.0, f64::max);
    let target_lufs = quieter - lowered_db;
    Some(Match {
        target_lufs,
        gains_db: loudness.map(|own| target_lufs - own),
        lowered_db,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::dsp::synth;
    use crate::media::wav;

    const RATE: u32 = 48_000;

    fn levels(signal: &[f32], channels: u16, range: (f64, Option<f64>)) -> Levels {
        let bytes = wav::encode_pcm16(signal, channels, RATE);
        let mut s = DecodedStream::open(Box::new(Cursor::new(bytes)), Some("wav")).unwrap();
        measure(&mut s, range.0, range.1, &AtomicBool::new(false)).unwrap()
    }

    fn whole(signal: &[f32], channels: u16) -> Levels {
        levels(signal, channels, (0.0, None))
    }

    fn close(a: Option<f64>, b: f64, tolerance: f64) {
        assert!((a.unwrap() - b).abs() < tolerance, "{a:?} vs {b}");
    }

    #[test]
    fn mono_is_measured_as_it_is_heard_and_as_it_is_stored() {
        let mono = synth::sine(RATE, 4.0, 1000.0, 0.1);
        let stereo: Vec<f32> = mono.iter().flat_map(|x| [*x, *x]).collect();
        let (m, s) = (whole(&mono, 1), whole(&stereo, 2));
        close(m.played_lufs, s.played_lufs.unwrap(), 0.01);
        close(m.native_lufs, m.played_lufs.unwrap() - 3.01, 0.01);
        assert_eq!(s.native_lufs, s.played_lufs);
        assert_eq!((m.channels, s.channels), (1, 2));
        // So the same sound needs no gain, however many channels it has.
        let gains = matching(&m, &s).unwrap().gains_db;
        assert!(gains.iter().all(|g| g.abs() < 0.01), "{gains:?}");
    }

    #[test]
    fn matched_recordings_measure_the_same_after_their_gains() {
        let noise = synth::white_noise(RATE, 6.0, 0.2, 3);
        let tone = synth::sine(RATE, 6.0, 300.0, 0.6);
        let (a, b) = (whole(&noise, 1), whole(&tone, 1));
        let m = matching(&a, &b).unwrap();
        assert!(m.gains_db.iter().all(|g| *g <= 0.0), "{m:?}");
        for (signal, gain) in [(&noise, m.gains_db[0]), (&tone, m.gains_db[1])] {
            #[allow(clippy::cast_possible_truncation)]
            let gain = 10f64.powf(gain / 20.0) as f32;
            let scaled: Vec<f32> = signal.iter().map(|x| x * gain).collect();
            let after = whole(&scaled, 1);
            close(after.played_lufs, m.target_lufs, 0.1);
            assert!(after.true_peak_dbtp.unwrap() <= CEILING_DBTP + 0.05);
        }
    }

    #[test]
    fn the_target_drops_when_the_quieter_recording_peaks_too_high() {
        // Sparse full-scale clicks: quiet on average, loud at their peaks.
        let mut clicks = synth::sine(RATE, 4.0, 500.0, 0.02);
        for i in (0..clicks.len()).step_by(24_000) {
            clicks[i] = 0.999;
        }
        let (a, b) = (
            whole(&clicks, 1),
            whole(&synth::sine(RATE, 4.0, 500.0, 0.5), 1),
        );
        let m = matching(&a, &b).unwrap();
        assert!((0.9..1.6).contains(&m.lowered_db), "{m:?}");
        assert!((a.true_peak_dbtp.unwrap() + m.gains_db[0] - CEILING_DBTP).abs() < 1e-9);
    }

    #[test]
    fn only_the_passage_counts() {
        let mut s = synth::sine(RATE, 3.0, 1000.0, 0.05);
        s.extend(synth::sine(RATE, 3.0, 1000.0, 0.5));
        let quiet = levels(&s, 1, (500.0, Some(2_500.0)));
        let loud = levels(&s, 1, (3_500.0, Some(5_500.0)));
        close(loud.played_lufs, quiet.played_lufs.unwrap() + 20.0, 0.05);
        close(quiet.sample_peak_dbfs, -26.02, 0.05);
    }

    #[test]
    fn silence_and_short_passages_give_a_reason_not_a_gain() {
        let tone = whole(&synth::sine(RATE, 2.0, 1000.0, 0.5), 1);
        let silent = whole(&synth::silence(RATE, 2.0), 1);
        assert_eq!(silent.played_lufs, None);
        assert_eq!(silent.reason, Some("below_absolute_gate"));
        assert_eq!(matching(&tone, &silent), None);
        let short = levels(&synth::sine(RATE, 2.0, 1000.0, 0.5), 1, (0.0, Some(300.0)));
        assert_eq!(short.reason, Some("signal_shorter_than_block"));
        assert_eq!(matching(&short, &tone), None);
    }
}
