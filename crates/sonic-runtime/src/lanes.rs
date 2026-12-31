//! What happens within a track, computed from its stored streams when asked for.

use serde::Serialize;
use sonic_core::dsp::rhythm::{self, Onsets, Rhythm};
use sonic_core::dsp::spectral::SpectralConfig;
use sonic_core::dsp::streams::{RATE, Streams};
use sonic_core::dsp::structure::{self, Moments};
use sonic_core::dsp::tonal::{self, Key};

use crate::library::{LibraryService, RuntimeError};
use crate::listening::Stretch;

type Result<T> = std::result::Result<T, RuntimeError>;

/// Most columns of a lane and most cells along a side of the similarity map.
pub const MAX_COLUMNS: usize = 4096;
pub const MAX_MAP: usize = 256;
/// Shortest section that is given a key: a chord or two suggest none.
const KEY_FRAMES: usize = 8 * RATE as usize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyView {
    /// 0 is C, 11 is B.
    pub tonic: u8,
    pub minor: bool,
}

/// A stretch between two boundaries, and the key it suggests, if one does.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub start_ms: u64,
    pub end_ms: u64,
    pub key: Option<KeyView>,
}

/// A stretch heard more than once.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatView {
    pub length_ms: u64,
    /// Every start, in order.
    pub starts_ms: Vec<u64>,
    pub similarity: f32,
}

/// Lanes over the whole track, each with one value per column: the highest
/// within it. `null` where there is nothing to measure.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanesView {
    pub duration_ms: u64,
    /// How much the sound changes over eight seconds, 0 to 1.
    pub novelty: Vec<Option<f32>>,
    /// Distance the tonal centre moves within 0.2 s.
    pub harmonic_change: Vec<Option<f32>>,
    /// Onset strength of the low, middle and high band; the strongest is 1.
    pub onsets: [Vec<f32>; 3],
    pub sections: Vec<Section>,
    pub repeats: Vec<RepeatView>,
    pub key: Option<KeyView>,
    pub structure_version: &'static str,
    pub tonal_version: &'static str,
}

/// What can be said about the rhythm of a passage.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RhythmDescription {
    Cycle {
        cycle_ms: f64,
        /// Marked by the listener rather than found.
        marked: bool,
        /// Accents around the cycle of the low, middle and high band.
        accents: Vec<Vec<f32>>,
    },
    Pattern,
    Gesture {
        /// Starts of the events.
        events_ms: Vec<u64>,
        /// Octaves by which each wait is longer than the one before.
        waits: Vec<f32>,
    },
    TooFewEvents,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RhythmView {
    pub rhythm: RhythmDescription,
    pub recurrence: f64,
    pub algorithm_version: &'static str,
}

/// Similarity of every two moments, row by row, from 0 to 255.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SimilarityMap {
    pub duration_ms: u64,
    pub size: usize,
    pub cells: Vec<u8>,
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn ms(seconds: f64) -> u64 {
    (seconds * 1000.0).round().max(0.0) as u64
}

fn duration_ms(streams: &Streams) -> u64 {
    streams.frames() as u64 * 1000 / u64::from(RATE)
}

fn key_view(key: Key) -> KeyView {
    KeyView {
        tonic: key.tonic,
        minor: key.minor,
    }
}

/// The highest value within each of at most `columns` equal parts.
fn columns_of(values: &[Option<f32>], columns: usize) -> Vec<Option<f32>> {
    let n = values.len().min(columns.clamp(1, MAX_COLUMNS));
    (0..n)
        .map(|c| {
            let part = &values[c * values.len() / n..(c + 1) * values.len() / n];
            part.iter().flatten().copied().reduce(f32::max)
        })
        .collect()
}

fn lanes_view(streams: &Streams, columns: usize) -> LanesView {
    let moments = Moments::new(streams);
    let chroma = streams.chroma();
    let duration = duration_ms(streams);

    let mut edges = vec![0];
    edges.extend(moments.boundaries().into_iter().map(ms));
    edges.push(duration);
    let frame = |ms: u64| usize::try_from(ms * u64::from(RATE) / 1000).unwrap_or(usize::MAX);
    let sections = edges
        .windows(2)
        .filter(|e| e[0] < e[1])
        .map(|e| Section {
            start_ms: e[0],
            end_ms: e[1],
            key: Some(&chroma[frame(e[0])..frame(e[1]).min(chroma.len())])
                .filter(|part| part.len() >= KEY_FRAMES)
                .and_then(tonal::key)
                .map(key_view),
        })
        .collect();

    let onsets = streams.onsets();
    let strongest = onsets.iter().flatten().copied().fold(1e-9, f32::max);
    LanesView {
        duration_ms: duration,
        novelty: columns_of(&moments.novelty(), columns),
        harmonic_change: columns_of(&tonal::harmonic_change(&chroma), columns),
        onsets: std::array::from_fn(|b| {
            let band: Vec<_> = onsets.iter().map(|o| Some(o[b] / strongest)).collect();
            columns_of(&band, columns).into_iter().flatten().collect()
        }),
        sections,
        repeats: moments
            .repeats()
            .into_iter()
            .map(|r| RepeatView {
                length_ms: ms(r.seconds),
                starts_ms: r.starts.into_iter().map(ms).collect(),
                similarity: r.similarity,
            })
            .collect(),
        key: tonal::key(&chroma).map(key_view),
        structure_version: structure::ALGORITHM_VERSION,
        tonal_version: tonal::ALGORITHM_VERSION,
    }
}

/// Seconds from the start of an onset frame to the sound that it reports. The
/// window fades out at its far end, so the level rises most once a stroke is
/// about one hop inside it.
fn onset_lead() -> f64 {
    let config = SpectralConfig::default();
    (config.frame_size - config.hop_size) as f64 / f64::from(config.sample_rate)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn rhythm_view(streams: &Streams, passage: Option<Stretch>, one_cycle: bool) -> RhythmView {
    let onsets = streams.onsets();
    let rate = streams.onset_rate();
    let start_ms = passage.map_or(0.0, |p| p.start_ms.max(0.0));
    let frame = |ms: f64| ((ms / 1000.0 - onset_lead()) * rate).round();
    let first = frame(start_ms);
    // The moment the first frame reports, which is not quite `start_ms`.
    let origin = first / rate + onset_lead();
    let start = (first.max(0.0) as usize).min(onsets.len());
    let end = passage.map_or(onsets.len(), |p| {
        (frame(p.end_ms).max(0.0) as usize).clamp(start, onsets.len())
    });
    // No frame reports the first moments of a file, so that time stays empty.
    let mut part: Vec<Onsets> = vec![Onsets::default(); (-first).max(0.0) as usize];
    part.extend_from_slice(&onsets[start..end]);
    let marked = passage
        .filter(|_| one_cycle)
        .map(|_| part.len() as f64 / rate);
    let reading = rhythm::read(&part, rate, marked);
    RhythmView {
        rhythm: match reading.rhythm {
            Rhythm::Cycle(c) => RhythmDescription::Cycle {
                cycle_ms: c.seconds * 1000.0,
                marked: c.marked,
                accents: c.accents.iter().map(|band| band.to_vec()).collect(),
            },
            Rhythm::Pattern(_) => RhythmDescription::Pattern,
            Rhythm::Gesture { events, steps } => RhythmDescription::Gesture {
                events_ms: events.iter().map(|e| ms(origin + e)).collect(),
                waits: steps.iter().map(|s| s.wait).collect(),
            },
            Rhythm::TooFewEvents => RhythmDescription::TooFewEvents,
        },
        recurrence: reading.recurrence,
        algorithm_version: rhythm::ALGORITHM_VERSION,
    }
}

impl LibraryService {
    /// Changes, repeats, keys and onsets of a track, at most `columns` wide.
    ///
    /// # Errors
    ///
    /// Fails if the track is not analyzed or its streams cannot be read.
    pub fn lanes(&self, track_id: &str, columns: usize) -> Result<LanesView> {
        Ok(lanes_view(&self.streams(track_id)?, columns))
    }

    /// The rhythm of a track, or of a passage, which the listener may have
    /// marked as exactly one cycle.
    ///
    /// # Errors
    ///
    /// Fails if the track is not analyzed or its streams cannot be read.
    pub fn rhythm(
        &self,
        track_id: &str,
        passage: Option<Stretch>,
        one_cycle: bool,
    ) -> Result<RhythmView> {
        Ok(rhythm_view(&self.streams(track_id)?, passage, one_cycle))
    }

    /// How alike every two moments are, at most `size` cells along each side.
    ///
    /// # Errors
    ///
    /// Fails if the track is not analyzed or its streams cannot be read.
    pub fn similarity_map(&self, track_id: &str, size: usize) -> Result<SimilarityMap> {
        let streams = self.streams(track_id)?;
        let (size, cells) = Moments::new(&streams).matrix(size.clamp(1, MAX_MAP));
        Ok(SimilarityMap {
            duration_ms: duration_ms(&streams),
            size,
            cells,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use sonic_core::dsp::synth;
    use sonic_core::media::wav;

    use super::*;

    const SR: u32 = 22_050;

    fn analyzed<T>(
        name: &str,
        signal: &[f32],
        check: impl FnOnce(&LibraryService, &str) -> T,
    ) -> T {
        let dir =
            std::env::temp_dir().join(format!("sonicmirror-lanes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("a.wav");
        std::fs::write(&audio, wav::encode_pcm16(signal, 1, SR)).unwrap();
        let service = LibraryService::open(&dir.join("data")).unwrap();
        let id = service
            .import_and_analyze(&audio, &AtomicBool::new(false))
            .unwrap();
        let out = check(&service, &id);
        drop(service);
        let _ = std::fs::remove_dir_all(&dir);
        out
    }

    #[test]
    fn a_track_gives_lanes_sections_and_a_map() {
        let mut signal = synth::sine(SR, 15.0, 220.0, 0.4);
        signal.extend(synth::white_noise(SR, 15.0, 0.2, 3));
        analyzed("lanes", &signal, |service, id| {
            assert!(service.track(id).unwrap().harmony_available);
            let l = service.lanes(id, 50).unwrap();
            assert_eq!(l.duration_ms, 30_000);
            assert_eq!(
                (l.novelty.len(), l.harmonic_change.len(), l.onsets[0].len()),
                (50, 50, 50)
            );
            assert_eq!(l.sections.len(), 2);
            assert!(l.sections[0].end_ms.abs_diff(15_000) <= 500);
            assert_eq!((l.sections[1].end_ms, &l.key), (30_000, &None));
            assert_eq!(l.repeats, []);

            let map = service.similarity_map(id, 9999).unwrap();
            assert_eq!((map.size, map.cells.len()), (60, 3600));
        });
    }

    #[test]
    fn rhythm_is_read_from_the_passage_asked_for() {
        // Silence, then a click every half second.
        let mut signal = synth::silence(SR, 10.0);
        signal.extend(synth::click_track(SR, 20.0, 120.0, 0.8));
        analyzed("rhythm", &signal, |service, id| {
            let of = |start_ms, end_ms, one_cycle| {
                let passage = Some(Stretch { start_ms, end_ms });
                service.rhythm(id, passage, one_cycle).unwrap().rhythm
            };
            assert_eq!(of(0.0, 9000.0, false), RhythmDescription::TooFewEvents);
            let RhythmDescription::Cycle {
                cycle_ms, marked, ..
            } = of(12_000.0, 28_000.0, false)
            else {
                panic!("no cycle");
            };
            assert!((cycle_ms - 500.0).abs() < 3.0 && !marked, "{cycle_ms}");
            let RhythmDescription::Cycle {
                cycle_ms, marked, ..
            } = of(12_000.0, 14_000.0, true)
            else {
                panic!("no cycle");
            };
            assert!((cycle_ms - 2000.0).abs() < 30.0 && marked, "{cycle_ms}");
            // The beat stands at the start of a cycle marked on it, here and
            // from the start of the file alike.
            let RhythmDescription::Cycle { accents, .. } = of(12_000.0, 14_000.0, true) else {
                panic!("no cycle");
            };
            let strongest = (0..48).max_by(|a, b| accents[1][*a].total_cmp(&accents[1][*b]));
            let from_beat = strongest.unwrap() % 12;
            assert!(from_beat.min(12 - from_beat) <= 1, "{:?}", accents[1]);
            // Beyond the end there is nothing, which is not an error.
            assert_eq!(
                of(90_000.0, 95_000.0, true),
                RhythmDescription::TooFewEvents
            );
        });
    }

    #[test]
    fn events_are_placed_where_they_are_heard() {
        let at = [0.7, 1.1, 1.9, 2.2, 3.4, 3.9, 5.3, 5.8, 6.5, 8.1];
        let mut signal = synth::silence(SR, 9.0);
        for t in at {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let start = (t * f64::from(SR)) as usize;
            let noise = synth::white_noise(SR, 0.03, 0.5, 11);
            signal[start..start + noise.len()].copy_from_slice(&noise);
        }
        analyzed("events", &signal, |service, id| {
            let passage = Some(Stretch {
                start_ms: 500.0,
                end_ms: 9000.0,
            });
            for passage in [None, passage] {
                let view = service.rhythm(id, passage, false).unwrap();
                let RhythmDescription::Gesture { events_ms, .. } = view.rhythm else {
                    panic!("{:?}", view.rhythm);
                };
                assert_eq!(events_ms.len(), at.len(), "{events_ms:?}");
                for (found, t) in events_ms.iter().zip(at) {
                    #[allow(clippy::cast_precision_loss)]
                    let off = *found as f64 - t * 1000.0;
                    assert!(off.abs() <= 12.0, "{off} ms at {t} s");
                }
            }
        });
    }

    #[test]
    fn a_track_without_streams_says_so() {
        analyzed(
            "missing",
            &synth::sine(SR, 3.0, 300.0, 0.3),
            |service, id| {
                assert!(matches!(
                    service.lanes("nobody", 10),
                    Err(RuntimeError::NotAnalyzed | RuntimeError::Catalog(_))
                ));
                let path = service.analysis(id).unwrap().unwrap().streams_path.unwrap();
                assert!(path.starts_with("streams/"));
            },
        );
    }
}
