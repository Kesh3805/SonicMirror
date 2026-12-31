//! Measures the real output path, silently (volume 0): how long a play or
//! switch request takes to reach the audio callback, and whether playback ever
//! runs dry, first on an idle machine and then with every core decoding.
//!
//! `cargo run --release -p sonic-playback --features device --example latency -- FILE...`
//!
//! Times end when the first frame is handed to the system, so the device's own
//! buffer (typically 10–30 ms) comes on top.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use sonic_core::analysis::analyze;
use sonic_core::media::DecodedStream;
use sonic_playback::{Command, DeviceOutput, PairOptions, PlaybackState, Player, Status, Track};

fn track(path: &std::path::Path, n: usize) -> Track {
    Track {
        id: n.to_string(),
        title: String::new(),
        artist: None,
        duration_ms: None,
        path: path.to_owned(),
    }
}

/// Wait until request `id` is heard; returns the state that said so.
fn heard(states: &Receiver<PlaybackState>, id: &str) -> PlaybackState {
    loop {
        let s = states
            .recv_timeout(Duration::from_secs(10))
            .expect("playback answers");
        assert!(s.error.is_none(), "{:?}", s.error);
        if s.status == Status::Playing && s.track.as_ref().is_some_and(|t| t.id == id) {
            return s;
        }
    }
}

fn measure(label: &str, files: &[PathBuf], player: &Player, states: &Receiver<PlaybackState>) {
    let mut times = Vec::new();
    let before = player.state().underruns;
    for n in 0..60 {
        let id = n.to_string();
        let sent = Instant::now();
        player.send(Command::Load {
            track: track(&files[n % files.len()], n),
            position_ms: 500.0,
            passage: None,
            looping: true,
        });
        heard(states, &id);
        times.push(sent.elapsed());
        std::thread::sleep(Duration::from_millis(60));
    }
    // Then leave it playing, to catch slow starvation.
    std::thread::sleep(Duration::from_secs(8));
    let underruns = states.try_iter().last().map_or(before, |s| s.underruns) - before;
    times.sort();
    println!(
        "{label}: switch median {:.1} ms, p95 {:.1} ms, worst {:.1} ms; underruns {underruns}",
        times[30].as_secs_f64() * 1e3,
        times[57].as_secs_f64() * 1e3,
        times[59].as_secs_f64() * 1e3,
    );
}

/// Switch between two files 15 times a second and count dry spells.
fn switch(label: &str, files: &[PathBuf], player: &Player, states: &Receiver<PlaybackState>) {
    player.send(
        PairOptions {
            position_ms: 500.0,
            looping: true,
            ..PairOptions::default()
        }
        .load(track(&files[0], 0), track(&files[files.len() - 1], 1)),
    );
    std::thread::sleep(Duration::from_millis(500));
    let before = states.try_iter().last().map_or(0, |s| s.underruns);
    for _ in 0..120 {
        player.send(Command::Switch);
        std::thread::sleep(Duration::from_millis(67));
    }
    let underruns = states.try_iter().last().map_or(before, |s| s.underruns) - before;
    println!("{label}: 120 switches within a pair; underruns {underruns}");
}

fn main() {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    assert!(!files.is_empty(), "give at least one audio file");
    let (tx, states) = channel();
    let player = Player::spawn(DeviceOutput::default, move |s| {
        let _ = tx.send(s);
    })
    .expect("thread starts");
    player.send(Command::SetVolume(0.0));
    measure("idle", &files, &player, &states);
    switch("idle", &files, &player, &states);

    let stop = Arc::new(AtomicBool::new(false));
    let workers: Vec<_> = (0..std::thread::available_parallelism().map_or(4, usize::from))
        .map(|_| {
            let (stop, files) = (Arc::clone(&stop), files.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    for f in &files {
                        let ext = f.extension().map(|e| e.to_string_lossy().into_owned());
                        let file = std::fs::File::open(f).expect("file opens");
                        let mut s =
                            DecodedStream::open(Box::new(file), ext.as_deref()).expect("decodes");
                        let _ = analyze(&mut s, &stop);
                    }
                }
            })
        })
        .collect();
    measure("all cores analyzing", &files, &player, &states);
    switch("all cores analyzing", &files, &player, &states);
    stop.store(true, Ordering::Relaxed);
    for w in workers {
        let _ = w.join();
    }
}
