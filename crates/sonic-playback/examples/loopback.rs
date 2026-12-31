//! Measures how long a switch between two recordings takes to come out of
//! Windows, by capturing the default output's own mix (WASAPI loopback).
//!
//! `cargo run --release -p sonic-playback --features device --example loopback`
//!
//! Plays two tones at −70 dBFS, too quiet to hear. Other sound playing at the
//! same time is captured too, compared with those tones and thrown away.
//! The capture point lies before the device's own buffer and any amplifier or
//! Bluetooth link, so their delay comes on top.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sonic_core::dsp::synth;
use sonic_core::media::wav;
use sonic_playback::{Command, DeviceOutput, PairOptions, Player, Track};

const TONES_HZ: [f64; 2] = [1_000.0, 3_000.0];
const AMPLITUDE: f32 = 0.000_316;
const SWITCHES: usize = 80;

/// One captured packet: when it arrived and its first channel.
type Packet = (Instant, Vec<f32>);

fn power(samples: &[f32], hz: f64, rate: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, x) in samples.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let turn = std::f64::consts::TAU * hz * i as f64 / rate;
        re += f64::from(*x) * turn.cos();
        im += f64::from(*x) * turn.sin();
    }
    re.hypot(im)
}

/// Time from `sent` until tone `wanted` is the stronger one, in ms.
fn heard(packets: &Receiver<Packet>, sent: Instant, wanted: usize, rate: f64) -> Option<f64> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let window = (rate * 0.002) as usize;
    loop {
        let left = Duration::from_millis(500).checked_sub(sent.elapsed())?;
        let (arrived, samples) = packets.recv_timeout(left).ok()?;
        if arrived < sent {
            continue;
        }
        for (i, part) in samples.chunks_exact(window).enumerate() {
            let [on, off] = [wanted, 1 - wanted].map(|t| power(part, TONES_HZ[t], rate));
            if on > 2.0 * off && on > 0.0 {
                // The packet arrived with its last sample.
                #[allow(clippy::cast_precision_loss)]
                let after = (samples.len() - (i + 1) * window) as f64 / rate * 1e3;
                let ms = arrived.duration_since(sent).as_secs_f64() * 1e3 - after;
                return Some(ms.max(0.0));
            }
        }
    }
}

fn measure(label: &str, player: &Player, packets: &Receiver<Packet>, rate: f64) {
    let before = player.state().underruns;
    let mut times = Vec::new();
    for n in 1..=SWITCHES {
        while packets.try_recv().is_ok() {}
        let sent = Instant::now();
        player.send(Command::Switch);
        times.extend(heard(packets, sent, n % 2, rate));
        // Not in step with the device's period.
        std::thread::sleep(Duration::from_millis(41 + (n as u64 * 7) % 23));
    }
    times.sort_by(f64::total_cmp);
    if times.is_empty() {
        println!("{label}: no switch was captured");
        return;
    }
    println!(
        "{label}: {} of {SWITCHES} switches captured; median {:.1} ms, p95 {:.1} ms, worst {:.1} ms; underruns {}",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1],
        player.state().underruns - before,
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let dir = std::env::temp_dir().join(format!("sonicmirror-loopback-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut tracks = Vec::new();
    for (name, hz) in ["a", "b"].into_iter().zip(TONES_HZ) {
        let path = dir.join(name).with_extension("wav");
        let tone = synth::sine(48_000, 20.0, hz, AMPLITUDE);
        std::fs::write(&path, wav::encode_pcm16(&tone, 1, 48_000))?;
        tracks.push(Track {
            id: name.into(),
            title: name.into(),
            artist: None,
            duration_ms: Some(20_000),
            path,
        });
    }

    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no audio output")?;
    let config = device.default_output_config()?;
    let channels = usize::from(config.channels());
    let rate = f64::from(config.sample_rate());
    let (tx, packets) = channel::<Packet>();
    // An input stream on an output device captures what it plays.
    let capture = device.build_input_stream(
        config.into(),
        move |data: &[f32], _| {
            let first = data.iter().step_by(channels).copied().collect();
            let _ = tx.send((Instant::now(), first));
        },
        |e| eprintln!("capture: {e}"),
        None,
    )?;
    capture.play()?;

    let player = Player::spawn(DeviceOutput::default, |_| {})?;
    let [a, b] = [tracks[0].clone(), tracks[1].clone()];
    let options = PairOptions {
        looping: true,
        ..PairOptions::default()
    };
    player.send(options.load(a, b));
    std::thread::sleep(Duration::from_secs(1));
    measure("idle", &player, &packets, rate);

    let stop = Arc::new(AtomicBool::new(false));
    let workers: Vec<_> = (0..std::thread::available_parallelism()?.get())
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut x = 0.5f64;
                while !stop.load(Ordering::Relaxed) {
                    for _ in 0..10_000 {
                        x = std::hint::black_box(x.sin() + 0.5);
                    }
                }
            })
        })
        .collect();
    measure("every core busy", &player, &packets, rate);
    stop.store(true, Ordering::Relaxed);
    for w in workers {
        let _ = w.join();
    }
    drop(player);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
