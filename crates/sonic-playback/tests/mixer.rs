//! The feeder and mixer driven offline, frame by frame, with no device.

mod common;

use std::sync::Arc;

use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use common::{FIXTURES, RATE, Scratch, fixture, largest_step};
use sonic_playback::{Band, Feeder, Frame, Mixer, Passage, Shared, deck};

// Aborts the test if anything allocates inside `assert_no_alloc`.
#[global_allocator]
static ALLOCATOR: AllocDisabler = AllocDisabler;

/// Largest step a 5 ms fade of a full-scale signal may take at 48 kHz.
const FADE_STEP: f32 = 1.0 / 240.0;
/// 16-bit quantization, on both ends of a step.
const EPS: f32 = 1e-4;

struct Rig {
    feeder: Feeder,
    mixer: Mixer,
    shared: Arc<Shared>,
}

impl Rig {
    fn new() -> Self {
        let shared = Arc::new(Shared::default());
        let (feeder, mixer) = deck(RATE, &shared);
        shared.set_playing(true);
        Self {
            feeder,
            mixer,
            shared,
        }
    }

    /// Render without feeding, as if the decode thread were stalled.
    fn starve(&mut self, frames: usize) -> Vec<Frame> {
        let mut out = vec![[0.0; 2]; frames];
        // Uneven sizes, as real devices ask for.
        for part in out.chunks_mut(441) {
            assert_no_alloc(|| self.mixer.render(part));
        }
        out
    }

    fn render(&mut self, frames: usize) -> Vec<Frame> {
        let mut out = Vec::with_capacity(frames);
        while out.len() < frames {
            self.feeder.fill(64).unwrap();
            out.extend(self.starve((frames - out.len()).min(480)));
        }
        out
    }

    fn position(&self) -> Option<u64> {
        self.shared.position(self.feeder.generation())
    }

    fn ended(&self) -> bool {
        self.shared.has_ended(self.feeder.generation())
    }
}

#[test]
fn plays_every_sample_unchanged_after_the_opening_fade() {
    let dir = Scratch::new("exact");
    #[allow(clippy::cast_precision_loss)]
    let ramp: Vec<f32> = (0..48_000).map(|i| i as f32 / 96_000.0).collect();
    let mut rig = Rig::new();
    rig.feeder.load(&dir.wav("ramp.wav", &ramp, RATE)).unwrap();
    let out = rig.render(40_000);
    for (i, frame) in out.iter().enumerate().skip(240) {
        assert!((frame[0] - ramp[i]).abs() < EPS, "frame {i}: {}", frame[0]);
        assert!((frame[0] - frame[1]).abs() < f32::EPSILON);
    }
    assert_eq!(rig.position(), Some(40_000));
    assert_eq!(rig.shared.clock(), 40_000);
    assert_eq!(rig.shared.underruns(), 0);
}

#[test]
fn every_length_plays_to_its_exact_end() {
    let dir = Scratch::new("ends");
    // Around block boundaries, shorter than the priming queue, and one frame.
    for frames in [1, 255, 256, 257, 2048, 2049, 10_240, 12_345] {
        let mut rig = Rig::new();
        rig.feeder.load(&dir.level("a.wav", 0.25, frames)).unwrap();
        rig.render(frames + 2_000);
        assert!(rig.ended(), "{frames} frames never ended");
        assert_eq!(rig.position(), Some(frames as u64));
        assert_eq!(
            rig.shared.underruns(),
            0,
            "{frames}: the end is no underrun"
        );
        assert!(rig.shared.silent());
    }
}

#[test]
fn a_new_track_is_never_mixed_with_the_old_one() {
    let dir = Scratch::new("stale");
    let a = dir.level("a.wav", 0.5, 96_000);
    let b = dir.level("b.wav", -0.25, 96_000);
    let mut rig = Rig::new();
    rig.feeder.load(&a).unwrap();
    rig.render(10_000);
    rig.feeder.load(&b).unwrap();
    let out = rig.render(10_000);
    // The old track fades within 5 ms and never comes back.
    let last_a = out.iter().rposition(|f| f[0] > EPS).unwrap();
    assert!(last_a <= 241, "old audio still heard at frame {last_a}");
    assert!((out[1_000][0] + 0.25).abs() < EPS);
    assert!(largest_step(&out) < FADE_STEP + EPS);
}

#[test]
fn rapid_changes_never_click_or_leak() {
    let dir = Scratch::new("storm");
    let paths = [
        dir.level("a.wav", 0.8, 96_000),
        dir.level("b.wav", -0.8, 96_000),
        dir.level("c.wav", 0.3, 96_000),
    ];
    let mut rig = Rig::new();
    let mut out = Vec::new();
    // Fixed pseudo-random sequence of loads, seeks, pauses and stalls.
    let mut x: u32 = 0x2545_F491;
    let mut roll = |n: u32| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x % n
    };
    rig.feeder.load(&paths[0]).unwrap();
    for _ in 0..600 {
        match roll(6) {
            0 | 1 => {
                rig.feeder.load(&paths[roll(3) as usize]).unwrap();
            }
            2 => rig.feeder.seek(u64::from(roll(90_000))).unwrap(),
            3 => rig.shared.set_playing(roll(3) > 0),
            4 => out.extend(rig.starve(roll(3_000) as usize)),
            _ => {}
        }
        out.extend(rig.render(roll(900) as usize));
    }
    assert!(largest_step(&out) < 0.8 * FADE_STEP + EPS);

    // Whatever came before, the last request is what plays.
    rig.shared.set_playing(true);
    rig.feeder.load(&paths[2]).unwrap();
    let settled = rig.render(4_000);
    assert!((settled[3_999][0] - 0.3).abs() < EPS);
}

#[test]
fn pausing_holds_the_position_and_resumes_where_it_left() {
    let dir = Scratch::new("pause");
    let mut rig = Rig::new();
    rig.feeder.load(&dir.level("a.wav", 0.5, 96_000)).unwrap();
    rig.render(10_000);
    rig.shared.set_playing(false);
    let fading = rig.render(1_000);
    assert!(fading[999][0].abs() < f32::EPSILON && rig.shared.silent());
    let held = rig.position().unwrap();
    assert!((10_000..=10_241).contains(&held), "{held}");
    rig.render(5_000);
    assert_eq!(rig.position(), Some(held));
    rig.shared.set_playing(true);
    rig.render(1_000);
    assert_eq!(rig.position(), Some(held + 1_000));
}

#[test]
fn a_passage_loops_on_the_exact_frame() {
    let dir = Scratch::new("loop");
    #[allow(clippy::cast_precision_loss)]
    let ramp: Vec<f32> = (0..48_000).map(|i| i as f32 / 96_000.0).collect();
    let mut rig = Rig::new();
    rig.feeder.load(&dir.wav("ramp.wav", &ramp, RATE)).unwrap();
    rig.feeder.set_looping(true);
    let passage = Passage {
        start: 10_000,
        end: 13_333,
    };
    rig.feeder.set_passage(Some(passage), 10_000).unwrap();
    let out = rig.render(20_000);
    assert!(!rig.ended());
    assert_eq!(rig.shared.underruns(), 0);
    // Away from the 3 ms edges, frame n is exactly the source at its place.
    for (n, frame) in out.iter().enumerate() {
        let at = n % 3_333;
        if n > 400 && (144..3_333 - 144).contains(&at) {
            assert!(
                (frame[0] - ramp[10_000 + at]).abs() < EPS,
                "frame {n}: {}",
                frame[0]
            );
        }
    }
    // The seam fades instead of stepping from 0.139 back to 0.104.
    assert!(largest_step(&out[400..]) < 0.002);
}

#[test]
fn a_passage_without_a_loop_stops_at_its_end() {
    let dir = Scratch::new("range");
    let mut rig = Rig::new();
    rig.feeder.load(&dir.level("a.wav", 0.5, 96_000)).unwrap();
    let passage = Passage {
        start: 1_000,
        end: 5_000,
    };
    // A start outside the passage is pulled inside it.
    rig.feeder.set_passage(Some(passage), 90_000).unwrap();
    rig.render(3_000);
    assert!(rig.ended());
    rig.feeder.set_passage(Some(passage), 0).unwrap();
    rig.render(6_000);
    assert!(rig.ended());
    assert_eq!(rig.position(), Some(5_000));
}

#[test]
fn whole_tracks_loop_through_a_reopened_file() {
    let mut rig = Rig::new();
    // MP4 cannot seek back once finished, so this covers reopening.
    rig.feeder.load(&fixture("sine440_alac.m4a")).unwrap();
    rig.feeder.set_looping(true);
    rig.render(250_000); // 2 s track, 5.2 s of output
    assert!(!rig.ended());
    assert_eq!(rig.position(), Some(250_000 - 2 * 96_000));
}

#[test]
fn running_dry_fades_counts_once_and_recovers() {
    let dir = Scratch::new("dry");
    let mut rig = Rig::new();
    rig.feeder.load(&dir.level("a.wav", 0.5, 200_000)).unwrap();
    let mut out = rig.render(5_000);
    out.extend(rig.starve(60_000)); // more than a full ring
    assert_eq!(rig.shared.underruns(), 1);
    assert!(out.last().unwrap()[0].abs() < f32::EPSILON);
    let before = rig.position().unwrap();
    out.extend(rig.render(5_000));
    assert_eq!(rig.position(), Some(before + 5_000), "no audio is skipped");
    assert!(largest_step(&out) < 0.5 * FADE_STEP + EPS);
}

#[test]
fn volume_changes_glide() {
    let dir = Scratch::new("volume");
    let mut rig = Rig::new();
    rig.feeder.load(&dir.level("a.wav", 0.5, 96_000)).unwrap();
    rig.render(1_000);
    rig.shared.set_volume(0.0);
    let out = rig.render(2_000);
    assert!(largest_step(&out) < 0.5 / 960.0 + EPS);
    assert!(out[1_999][0].abs() < f32::EPSILON);
}

/// The fixtures are a 440 Hz sine at 0.5: at 48 kHz it never moves more than
/// 0.029 per frame, so a click at a seek would stand out.
#[test]
fn one_band_is_heard_and_full_range_is_untouched() {
    let dir = Scratch::new("band");
    // 50 Hz, 1 kHz and 10 kHz at once, a quarter of full scale each.
    let part =
        |hz: f64, i: u32| 0.25 * (std::f64::consts::TAU * hz * f64::from(i) / 48_000.0).sin();
    #[allow(clippy::cast_possible_truncation)]
    let sum: Vec<f32> = (0..240_000)
        .map(|i| (part(50.0, i) + part(1_000.0, i) + part(10_000.0, i)) as f32)
        .collect();
    let path = dir.wav("tones.wav", &sum, RATE);
    let mut rig = Rig::new();
    rig.feeder.load(&path).unwrap();
    rig.render(4_800);
    // Strength of a tone in a stretch of output, relative to the file.
    let strength = |out: &[Frame], hz: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, frame) in out.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let turn = std::f64::consts::TAU * hz * i as f64 / 48_000.0;
            re += f64::from(frame[0]) * turn.cos();
            im += f64::from(frame[0]) * turn.sin();
        }
        #[allow(clippy::cast_precision_loss)]
        let scale = 2.0 / out.len() as f64 / 0.25;
        re.hypot(im) * scale
    };
    for (band, heard) in [
        (Band::Low, 50.0),
        (Band::Mid, 1_000.0),
        (Band::High, 10_000.0),
    ] {
        rig.shared.set_band(band);
        rig.render(9_600);
        let out = rig.render(9_600);
        for hz in [50.0, 1_000.0, 10_000.0] {
            let level = strength(&out, hz);
            if hz.total_cmp(&heard).is_eq() {
                assert!((level - 1.0).abs() < 0.05, "{band:?}: {hz} Hz at {level}");
            } else {
                assert!(level < 0.04, "{band:?}: {hz} Hz leaks at {level}");
            }
        }
    }
    rig.shared.set_band(Band::Full);
    rig.render(480);
    let at = usize::try_from(rig.position().unwrap()).unwrap();
    for (i, frame) in rig.render(4_800).iter().enumerate() {
        assert!((frame[0] - sum[at + i]).abs() < EPS);
    }
}

#[test]
fn changing_the_band_never_clicks() {
    let dir = Scratch::new("band-click");
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let tone: Vec<f32> = (0..96_000)
        .map(|i| (0.5 * (std::f64::consts::TAU * 100.0 * f64::from(i) / 48_000.0).sin()) as f32)
        .collect();
    let mut rig = Rig::new();
    rig.feeder.load(&dir.wav("low.wav", &tone, RATE)).unwrap();
    let mut out = rig.render(2_000);
    for band in [Band::High, Band::Low, Band::Full, Band::Mid, Band::Full].repeat(4) {
        rig.shared.set_band(band);
        // Less than a crossfade apart, too.
        out.extend(rig.render(170));
        out.extend(rig.render(1_000));
    }
    // The tone itself moves 0.0066 per frame; a crossfade adds one fade step.
    let step = largest_step(&out);
    assert!(step < 0.0066 + 2.0 * FADE_STEP, "{step}");
}

#[test]
fn sweeping_across_every_codec_is_clean() {
    let mut rig = Rig::new();
    let mut out = Vec::new();
    for round in 0..4u64 {
        for (i, name) in FIXTURES.iter().enumerate() {
            rig.feeder.load(&fixture(name)).unwrap();
            rig.feeder.seek(round * 17_001 + i as u64 * 911).unwrap();
            out.extend(rig.render(1_500));
        }
    }
    let step = largest_step(&out);
    assert!(step < 0.032, "step {step}");
    assert_eq!(rig.shared.underruns(), 0);
}

/// Two ramps with distinct slopes: any slip between them would show.
#[test]
fn a_pair_switches_in_place_without_a_click() {
    let dir = Scratch::new("pair");
    #[allow(clippy::cast_precision_loss)]
    let ramp = |slope: f32| -> Vec<f32> { (0..96_000).map(|i| i as f32 * slope).collect() };
    let (up, down) = (ramp(5e-6), ramp(-5e-6));
    let mut rig = Rig::new();
    rig.feeder.load(&dir.wav("up.wav", &up, RATE)).unwrap();
    rig.feeder
        .pair(&dir.wav("down.wav", &down, RATE), 0.0)
        .unwrap();
    rig.feeder.seek(0).unwrap();
    rig.shared.set_gains([1.0, 0.5]);
    let mut out = Vec::new();
    for turn in 0..40 {
        rig.shared.set_second(turn % 2 == 1);
        out.extend(rig.render(2_000));
        let at = out.len() - 1;
        let expected = if turn % 2 == 1 {
            down[at] * 0.5
        } else {
            up[at]
        };
        assert!((out[at][0] - expected).abs() < EPS, "turn {turn}");
    }
    assert!(largest_step(&out) < 0.8 * FADE_STEP + EPS);
    assert_eq!(rig.position(), Some(80_000));
    assert_eq!(rig.shared.underruns(), 0);
}

#[test]
fn a_pair_keeps_its_offset_through_seeks_loops_and_sample_rates() {
    let dir = Scratch::new("offset");
    // B is A recorded at another rate, starting 250 ms earlier.
    let tone = |rate: u32, lead: f64| -> Vec<f32> {
        (0..rate * 3)
            .map(|i| {
                let t = f64::from(i) / f64::from(rate) - lead;
                #[allow(clippy::cast_possible_truncation)]
                let x = (std::f64::consts::TAU * 200.0 * t).sin() as f32;
                x * 0.5
            })
            .collect()
    };
    let mut rig = Rig::new();
    rig.feeder
        .load(&dir.wav("a.wav", &tone(RATE, 0.0), RATE))
        .unwrap();
    rig.feeder
        .pair(&dir.wav("b.wav", &tone(44_100, 0.25), 44_100), 250.0)
        .unwrap();
    rig.feeder.set_looping(true);
    let passage = Passage {
        start: 24_000,
        end: 72_000,
    };
    rig.feeder.set_passage(Some(passage), 30_000).unwrap();
    // Aligned copies cancel when one is inverted, wherever playback is.
    rig.shared.set_gains([1.0, 1.0]);
    let mut other = Rig::new();
    let (a, b) = (
        dir.wav("a2.wav", &tone(RATE, 0.0), RATE),
        dir.wav("b2.wav", &tone(44_100, 0.25), 44_100),
    );
    other.feeder.load(&a).unwrap();
    other.feeder.pair(&b, 250.0).unwrap();
    other.feeder.set_looping(true);
    other.feeder.set_passage(Some(passage), 30_000).unwrap();
    other.shared.set_second(true);
    let (heard_a, heard_b) = (rig.render(130_000), other.render(130_000));
    let worst = heard_a
        .iter()
        .zip(&heard_b)
        .skip(300)
        .map(|(x, y)| (x[0] - y[0]).abs())
        .fold(0.0, f32::max);
    assert!(worst < 0.01, "apart by {worst}");
}

#[test]
fn a_pair_ends_where_the_shorter_recording_does() {
    let dir = Scratch::new("shorter");
    for (a, b) in [(30_000, 9_000), (9_000, 30_000)] {
        let mut rig = Rig::new();
        rig.feeder.load(&dir.level("a.wav", 0.2, a)).unwrap();
        rig.feeder.pair(&dir.level("b.wav", 0.3, b), 0.0).unwrap();
        rig.feeder.seek(0).unwrap();
        rig.render(12_000);
        assert!(rig.ended());
        assert_eq!(rig.position(), Some(9_000));
        assert_eq!(rig.shared.underruns(), 0);
    }
}

#[test]
fn every_codec_pairs_with_every_other() {
    for (i, name) in FIXTURES.iter().enumerate() {
        let mut rig = Rig::new();
        rig.feeder.load(&fixture(name)).unwrap();
        rig.feeder
            .pair(&fixture(FIXTURES[(i + 1) % FIXTURES.len()]), 0.0)
            .unwrap();
        rig.feeder.seek(10_000).unwrap();
        let mut out = Vec::new();
        for turn in 0..10 {
            rig.shared.set_second(turn % 2 == 1);
            out.extend(rig.render(3_000));
        }
        let step = largest_step(&out);
        assert!(step < 0.034, "{name}: step {step}");
        assert_eq!(rig.shared.underruns(), 0);
    }
}
