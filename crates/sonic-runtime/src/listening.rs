//! Loudness-matched listening: what the playback of a pair needs to know about
//! the two recordings.

use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};
use sonic_catalog::TrackRecord;
use sonic_core::levels::{Levels, Match, matching, measure};

use crate::library::{LibraryService, Result, RuntimeError};
use crate::scan::open_stream;

/// A stretch of the pair's timeline, which is the first track's.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stretch {
    pub start_ms: f64,
    pub end_ms: f64,
}

/// Levels of both recordings over the stretch that is compared.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelMatch {
    pub left: Levels,
    pub right: Levels,
    /// Absent when a loudness could not be measured.
    pub matched: Option<Match>,
}

/// The stretch during which both recordings exist.
#[allow(clippy::cast_precision_loss)]
fn overlap(left: &TrackRecord, right: &TrackRecord, offset_ms: f64) -> (f64, Option<f64>) {
    let start = (-offset_ms).max(0.0);
    let ms = |t: &TrackRecord| t.duration_ms.map(|d| d as f64);
    let end = ms(left)
        .zip(ms(right).map(|d| d - offset_ms))
        .map(|(l, r)| l.min(r).max(start));
    (start, end)
}

impl LibraryService {
    /// Measure how loud two recordings are over the same stretch, and the
    /// gains that make them equal. `offset_ms` is the right one's position
    /// when the left one is at 0.
    ///
    /// # Errors
    ///
    /// Fails if a track does not exist or its file cannot be decoded.
    pub fn match_levels(
        &self,
        left: &str,
        right: &str,
        stretch: Option<Stretch>,
        offset_ms: f64,
    ) -> Result<LevelMatch> {
        if left == right {
            return Err(RuntimeError::SameTrack);
        }
        let (left, right) = (self.track(left)?, self.track(right)?);
        let (mut start, mut end) = overlap(&left, &right, offset_ms);
        if let Some(s) = stretch {
            start = s.start_ms.max(start);
            end = Some(end.map_or(s.end_ms, |e| s.end_ms.min(e)));
        }
        let read = |track: &TrackRecord, offset: f64| -> Result<Levels> {
            let mut stream = open_stream(&track.path)?;
            let never = AtomicBool::new(false);
            let end = end.map(|e| e + offset);
            Ok(measure(&mut stream, start + offset, end, &never)?)
        };
        let (left, right) = std::thread::scope(|s| {
            let other = s.spawn(|| read(&right, offset_ms));
            let left = read(&left, 0.0);
            // A panic in the decoder is reported like any unreadable file.
            let right = other
                .join()
                .unwrap_or_else(|_| Err(RuntimeError::Io(std::io::ErrorKind::InvalidData.into())));
            (left, right)
        });
        let (left, right) = (left?, right?);
        Ok(LevelMatch {
            matched: matching(&left, &right),
            left,
            right,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sonic_core::dsp::synth;
    use sonic_core::media::wav;

    #[test]
    fn levels_follow_the_stretch_and_the_offset() {
        let dir = std::env::temp_dir().join(format!("sonicmirror-listen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // B is A turned down by 6 dB, 1 s later, with a loud second before it.
        let tone = |amplitude| synth::sine(22_050, 3.0, 500.0, amplitude);
        let mut late = synth::sine(22_050, 1.0, 500.0, 0.9);
        late.extend(tone(0.2));
        for (name, signal) in [("a.wav", tone(0.4)), ("b.wav", late)] {
            std::fs::write(dir.join(name), wav::encode_pcm16(&signal, 1, 22_050)).unwrap();
        }
        let library = LibraryService::open(&dir.join("data")).unwrap();
        let never = AtomicBool::new(false);
        let id = |name: &str| library.import_and_analyze(&dir.join(name), &never).unwrap();
        let (a, b) = (id("a.wav"), id("b.wav"));

        let aligned = library.match_levels(&a, &b, None, 1_000.0).unwrap();
        let gains = aligned.matched.unwrap().gains_db;
        assert!(
            (gains[0] + 6.02).abs() < 0.05 && gains[1].abs() < 1e-9,
            "{gains:?}"
        );

        // Unaligned, the loud second of B is part of what is heard.
        let first = Stretch {
            start_ms: 0.0,
            end_ms: 900.0,
        };
        let m = library.match_levels(&a, &b, Some(first), 0.0).unwrap();
        assert!(m.matched.unwrap().gains_db[1] < -6.0);
        assert!(matches!(
            library.match_levels(&a, &a, None, 0.0),
            Err(RuntimeError::SameTrack)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
