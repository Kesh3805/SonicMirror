//! The JSON exchanged with the interface (`apps/desktop/src/ipc/types.ts`).

use serde_json::{from_value, json};
use sonic_playback::{Band, Command, Control, Pair, PairOptions, PassageMs, Player, Track};

#[test]
fn controls_parse_as_the_interface_sends_them() {
    let passage = PassageMs {
        start_ms: 1.5,
        end_ms: 9.0,
    };
    for (sent, command) in [
        (json!({"type": "play"}), Command::Play),
        (json!({"type": "pause"}), Command::Pause),
        (json!({"type": "toggle"}), Command::Toggle),
        (json!({"type": "stop"}), Command::Stop),
        (
            json!({"type": "seek", "positionMs": 12}),
            Command::Seek { position_ms: 12.0 },
        ),
        (
            json!({"type": "setPassage", "passage": {"startMs": 1.5, "endMs": 9}}),
            Command::SetPassage(Some(passage)),
        ),
        (
            json!({"type": "setPassage", "passage": null}),
            Command::SetPassage(None),
        ),
        (
            json!({"type": "setLooping", "looping": true}),
            Command::SetLooping(true),
        ),
        (
            json!({"type": "setVolume", "volume": 0.5}),
            Command::SetVolume(0.5),
        ),
        (
            json!({"type": "setBand", "band": "low"}),
            Command::SetBand(Band::Low),
        ),
        (json!({"type": "switch"}), Command::Switch),
        (json!({"type": "reveal"}), Command::Reveal),
    ] {
        let control: Control = from_value(sent.clone()).unwrap_or_else(|e| panic!("{sent}: {e}"));
        assert_eq!(Command::from(control), command);
    }
}

/// Never opens: the test only looks at what is reported.
#[derive(Debug)]
struct NoOutput;

impl sonic_playback::Output for NoOutput {
    fn open(
        &mut self,
        _: &std::sync::Arc<sonic_playback::Shared>,
        _: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<sonic_playback::Feeder, sonic_playback::PlaybackError> {
        Err(sonic_playback::PlaybackError::NoDevice)
    }
    fn set_running(&mut self, _: bool) -> Result<(), sonic_playback::PlaybackError> {
        Ok(())
    }
    fn close(&mut self) {}
}

#[test]
fn a_running_player_publishes_state_the_interface_can_read() {
    let (tx, states) = std::sync::mpsc::channel();
    let player = Player::spawn(
        || NoOutput,
        move |s| {
            let _ = tx.send(s);
        },
    )
    .unwrap();
    player.send(Command::Load {
        track: Track {
            id: "t1".into(),
            title: "Study".into(),
            artist: None,
            duration_ms: Some(2_000),
            path: "C:/private/study.wav".into(),
        },
        position_ms: 250.0,
        passage: None,
        looping: true,
    });
    let state = states
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    let mut sent = serde_json::to_value(&state).unwrap();
    assert!(sent["revision"].take().as_u64().unwrap() > 0);
    assert_eq!(
        sent,
        json!({
            "revision": null,
            "status": "error",
            "track": {"id": "t1", "title": "Study", "artist": null},
            "pair": null,
            "positionMs": 250.0,
            "durationMs": 2000,
            "passage": null,
            "looping": true,
            "volume": 1.0,
            "band": "full",
            "underruns": 0,
            "error": {
                "code": "playback.no_device",
                "message": "no audio output device was found",
                "recoverable": true
            }
        })
    );
    assert_eq!(player.state(), state);
}

fn pair_of(options: serde_json::Value) -> Pair {
    let track = |id: &str| Track {
        id: id.into(),
        title: id.into(),
        artist: None,
        duration_ms: None,
        path: id.into(),
    };
    let options: PairOptions = from_value(options).unwrap();
    match options.load(track("a"), track("b")) {
        Command::LoadPair { pair, .. } => pair,
        other => panic!("{other:?}"),
    }
}

#[test]
fn pair_options_never_boost_and_matching_is_what_gains_mean() {
    let p = pair_of(json!({"gainsDb": [0.5, -3.5], "second": true, "looping": true}));
    assert_eq!(p.gains_db, [0.0, -3.5]);
    assert!(p.matched && p.second && p.blind.is_none());
    let p = pair_of(json!({"passage": {"startMs": 1, "endMs": 90}}));
    assert!(!p.matched && !p.second);
}

#[test]
fn a_blind_order_is_drawn_fairly_and_always_starts_with_the_first() {
    let drawn: Vec<Pair> = (0..400)
        .map(|_| pair_of(json!({"blind": true, "second": true})))
        .collect();
    assert!(drawn.iter().all(|p| !p.second && p.revealed.is_none()));
    let swapped = drawn.iter().filter(|p| p.blind == Some(true)).count();
    assert!((120..280).contains(&swapped), "{swapped}");
}
