//! The actor's transport rules, with a hand-cranked output instead of a device.

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::{FIXTURES, RATE, Scratch, fixture};
use sonic_playback::{
    Actor, Command, Feeder, Mixer, Output, Pair, PassageMs, PlaybackError, PlaybackState, Shared,
    Side, Status, Track, deck,
};

#[derive(Debug, Default)]
struct Bench {
    mixer: Option<Mixer>,
    lost: Option<Arc<AtomicBool>>,
    opened: usize,
    missing: bool,
}

#[derive(Debug, Clone, Default)]
struct Manual(Arc<Mutex<Bench>>);

impl Output for Manual {
    fn open(
        &mut self,
        shared: &Arc<Shared>,
        lost: &Arc<AtomicBool>,
    ) -> Result<Feeder, PlaybackError> {
        let mut bench = self.0.lock().unwrap();
        if bench.missing {
            return Err(PlaybackError::NoDevice);
        }
        let (feeder, mixer) = deck(RATE, shared);
        bench.mixer = Some(mixer);
        bench.lost = Some(Arc::clone(lost));
        bench.opened += 1;
        Ok(feeder)
    }

    fn set_running(&mut self, _: bool) -> Result<(), PlaybackError> {
        Ok(())
    }

    fn close(&mut self) {
        self.0.lock().unwrap().mixer = None;
    }
}

struct Rig {
    actor: Actor<Manual>,
    bench: Manual,
}

impl Rig {
    fn new() -> Self {
        let bench = Manual::default();
        Self {
            actor: Actor::new(bench.clone()),
            bench,
        }
    }

    fn send(&mut self, command: Command) -> PlaybackState {
        self.actor.apply(vec![command]);
        self.actor.state()
    }

    /// Let `ms` of output time pass.
    fn run(&mut self, ms: usize) -> PlaybackState {
        for _ in 0..ms.div_ceil(10) {
            while self.actor.tick().is_zero() {}
            if let Some(m) = &mut self.bench.0.lock().unwrap().mixer {
                m.render(&mut [[0.0; 2]; 480]);
            }
        }
        self.actor.tick();
        self.actor.state()
    }
}

fn load(path: PathBuf, duration_ms: u64) -> Command {
    Command::Load {
        track: Track {
            id: path.file_name().unwrap().to_string_lossy().into_owned(),
            title: "Study".into(),
            artist: None,
            duration_ms: Some(duration_ms),
            path,
        },
        position_ms: 0.0,
        passage: None,
        looping: false,
    }
}

fn near(state: &PlaybackState, ms: f64) {
    assert!(
        (state.position_ms - ms).abs() < 11.0,
        "expected {ms} ms, at {}",
        state.position_ms
    );
}

#[test]
fn a_track_loads_plays_pauses_seeks_and_ends() {
    let dir = Scratch::new("transport");
    let mut rig = Rig::new();
    assert_eq!(rig.actor.state().status, Status::Idle);
    assert_eq!(rig.send(Command::Play).status, Status::Idle);

    let s = rig.send(load(dir.level("a.wav", 0.2, 96_000), 2_000));
    assert_eq!(s.status, Status::Loading);
    let s = rig.run(500);
    assert_eq!(s.status, Status::Playing);
    near(&s, 500.0);

    let s = rig.send(Command::Toggle);
    assert_eq!(s.status, Status::Paused);
    near(&rig.run(300), 505.0);

    // A seek while paused shows at once and stays paused.
    let s = rig.send(Command::Seek {
        position_ms: 1_500.0,
    });
    assert_eq!((s.status, s.position_ms), (Status::Paused, 1_500.0));
    near(&rig.run(100), 1_500.0);

    rig.send(Command::Toggle);
    let s = rig.run(700);
    assert_eq!(s.status, Status::Ended);
    near(&s, 2_000.0);

    // Play after the end starts over.
    rig.send(Command::Play);
    let s = rig.run(100);
    assert_eq!(s.status, Status::Playing);
    near(&s, 100.0);

    let s = rig.send(Command::Stop);
    assert_eq!((s.status, s.track), (Status::Idle, None));
}

#[test]
fn seeks_are_kept_inside_the_track() {
    let dir = Scratch::new("bounds");
    let mut rig = Rig::new();
    rig.send(load(dir.level("a.wav", 0.2, 48_000), 1_000));
    for (asked, given) in [(-50.0, 0.0), (9e9, 999.0), (f64::NAN, 0.0)] {
        let s = rig.send(Command::Seek { position_ms: asked });
        assert!(s.error.is_none());
        near(&s, given);
    }
}

#[test]
fn passages_loop_and_can_be_lifted_without_losing_the_place() {
    let dir = Scratch::new("passages");
    let mut rig = Rig::new();
    rig.send(load(dir.level("a.wav", 0.2, 96_000), 2_000));
    rig.send(Command::SetLooping(true));
    // Drawn right to left, and past the end of the track.
    let s = rig.send(Command::SetPassage(Some(PassageMs {
        start_ms: 3_000.0,
        end_ms: 1_800.0,
    })));
    assert_eq!(
        s.passage,
        Some(PassageMs {
            start_ms: 1_800.0,
            end_ms: 2_000.0
        })
    );
    let s = rig.run(450);
    assert_eq!(s.status, Status::Playing);
    near(&s, 1_850.0);

    let s = rig.send(Command::SetPassage(None));
    assert_eq!(s.passage, None);
    near(&s, 1_850.0);

    // Too short to hear: treated as no passage.
    let s = rig.send(Command::SetPassage(Some(PassageMs {
        start_ms: 100.0,
        end_ms: 105.0,
    })));
    assert_eq!(s.passage, None);
}

#[test]
fn only_the_last_of_a_burst_is_opened() {
    let dir = Scratch::new("burst");
    let good = dir.level("last.wav", 0.2, 96_000);
    let mut rig = Rig::new();
    // The first two do not exist: opening either would report an error.
    rig.actor.apply(vec![
        load("missing-1.wav".into(), 1_000),
        Command::SetVolume(0.5),
        Command::Seek { position_ms: 10.0 },
        load("missing-2.wav".into(), 1_000),
        load(good, 2_000),
        Command::Seek { position_ms: 300.0 },
        Command::Seek { position_ms: 900.0 },
    ]);
    let s = rig.run(100);
    assert_eq!(s.error, None);
    assert_eq!(s.track.unwrap().id, "last.wav");
    assert!((s.volume - 0.5).abs() < f32::EPSILON);
    assert!((s.position_ms - 1_000.0).abs() < 11.0);
}

#[test]
fn a_missing_file_is_reported_and_the_next_track_plays() {
    let dir = Scratch::new("missing");
    let mut rig = Rig::new();
    let s = rig.send(load("nowhere.wav".into(), 1_000));
    assert_eq!(s.status, Status::Error);
    let e = s.error.unwrap();
    assert_eq!(e.code, "media.io");
    assert!(!e.message.contains("nowhere"), "no paths in messages");
    rig.send(load(dir.level("a.wav", 0.2, 48_000), 1_000));
    assert_eq!(rig.run(100).status, Status::Playing);
}

#[test]
fn a_lost_output_stops_and_play_continues_on_a_new_one() {
    let dir = Scratch::new("lost");
    let mut rig = Rig::new();
    rig.send(load(dir.level("a.wav", 0.2, 96_000), 2_000));
    rig.run(600);
    rig.bench
        .0
        .lock()
        .unwrap()
        .lost
        .as_ref()
        .unwrap()
        .store(true, Ordering::Release);
    let s = rig.run(10);
    assert_eq!(s.error.as_ref().unwrap().code, "playback.device_lost");
    near(&s, 600.0);

    rig.bench.0.lock().unwrap().missing = true;
    assert_eq!(
        rig.send(Command::Play).error.unwrap().code,
        "playback.no_device"
    );

    rig.bench.0.lock().unwrap().missing = false;
    rig.send(Command::Play);
    let s = rig.run(200);
    assert_eq!(s.status, Status::Playing);
    near(&s, 800.0);
    assert_eq!(rig.bench.0.lock().unwrap().opened, 2);
}

#[test]
fn every_codec_plays_from_a_seek_to_its_end() {
    for name in FIXTURES {
        let mut rig = Rig::new();
        rig.send(load(fixture(name), 2_000));
        rig.send(Command::Seek {
            position_ms: 1_000.0,
        });
        let s = rig.run(1_200);
        assert_eq!(s.status, Status::Ended, "{name}: {s:?}");
        assert!((s.position_ms - 2_000.0).abs() <= 60.0, "{name}: {s:?}");
        assert_eq!(s.underruns, 0, "{name}");
    }
}

fn pair(dir: &Scratch, blind: Option<bool>) -> Command {
    let track = |id: &str, level: f32, ms: u64| Track {
        id: id.into(),
        title: format!("Study {id}"),
        artist: None,
        duration_ms: Some(ms),
        path: dir.level(
            &format!("{id}.wav"),
            level,
            usize::try_from(ms * 48).unwrap(),
        ),
    };
    Command::LoadPair {
        pair: Pair {
            a: track("a", 0.2, 2_000),
            b: track("b", -0.4, 3_000),
            offset_ms: 0.0,
            gains_db: [0.0, -6.0206],
            matched: true,
            blind,
            revealed: None,
            second: false,
        },
        position_ms: 0.0,
        passage: None,
        looping: false,
    }
}

/// What is audible right now.
fn level(rig: &Rig) -> f32 {
    let mut out = [[0.0; 2]; 480];
    rig.bench
        .0
        .lock()
        .unwrap()
        .mixer
        .as_mut()
        .unwrap()
        .render(&mut out);
    out[479][0]
}

#[test]
fn switching_a_pair_keeps_the_position_and_names_the_side() {
    let dir = Scratch::new("ab");
    let mut rig = Rig::new();
    rig.send(pair(&dir, None));
    let s = rig.run(500);
    let p = s.pair.clone().unwrap();
    assert_eq!(p.track_ids, Some(["a".into(), "b".into()]));
    assert_eq!((p.side, p.matched, p.blind), (Side::A, true, false));
    assert_eq!(s.duration_ms, Some(2_000), "the stretch both have");
    assert!((level(&rig) - 0.2).abs() < 1e-3);

    let s = rig.send(Command::Switch);
    near(&s, 510.0);
    assert_eq!(s.pair.clone().unwrap().side, Side::B);
    assert_eq!(s.track.unwrap().id, "b");
    rig.run(50);
    assert!((level(&rig) + 0.2).abs() < 1e-3, "B at its matched gain");

    // A plain load afterwards is heard at its own level.
    rig.send(load(dir.level("c.wav", 0.3, 96_000), 2_000));
    let s = rig.run(200);
    assert_eq!(s.pair, None);
    assert!((level(&rig) - 0.3).abs() < 1e-3);
}

#[test]
fn a_blind_pair_tells_nothing_until_revealed() {
    let dir = Scratch::new("blind");
    let mut seen = Vec::new();
    for flipped in [false, true] {
        let mut rig = Rig::new();
        rig.send(pair(&dir, Some(flipped)));
        let mut states = vec![rig.run(300)];
        rig.send(Command::Switch);
        states.push(rig.run(300));
        states.push(rig.send(Command::Pause));
        seen.push(states);

        rig.send(Command::Play);
        rig.run(100);
        // The second one is B unless the names were swapped.
        let b = level(&rig) < 0.0;
        assert_eq!(b, !flipped);
        let s = rig.send(Command::Reveal);
        assert_eq!(
            s.pair.clone().unwrap().side,
            if b { Side::B } else { Side::A }
        );
        let first = if flipped { Side::B } else { Side::A };
        assert_eq!(s.pair.clone().unwrap().first, Some(first));
        assert_eq!(s.track.unwrap().id, if b { "b" } else { "a" });
        rig.run(50);
        assert_eq!(level(&rig) < 0.0, b, "revealing changes nothing heard");
    }
    // Whichever recording was which, the interface was told the same.
    assert_eq!(seen[0], seen[1]);
    let silent = |s: &PlaybackState| {
        let p = s.pair.as_ref().unwrap();
        s.track.is_none() && p.track_ids.is_none() && p.first.is_none()
    };
    assert!(seen[0].iter().all(silent));
    assert_eq!(seen[0][0].pair.as_ref().unwrap().side, Side::First);
    assert_eq!(seen[0][1].pair.as_ref().unwrap().side, Side::Second);
}
