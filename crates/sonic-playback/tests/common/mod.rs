//! Shared helpers for the offline playback tests.
#![allow(dead_code)] // each test binary uses a different subset

use std::path::PathBuf;

use sonic_core::media::wav;

pub const RATE: u32 = 48_000;

/// A scratch folder that is removed when the test ends.
#[derive(Debug)]
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "sonicmirror-playback-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn wav(&self, name: &str, samples: &[f32], rate: u32) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, wav::encode_pcm16(samples, 1, rate)).unwrap();
        path
    }

    /// A constant signal, which makes any step or leak plainly visible.
    pub fn level(&self, name: &str, level: f32, frames: usize) -> PathBuf {
        self.wav(name, &vec![level; frames], RATE)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/media")
        .join(name)
}

pub const FIXTURES: [&str; 7] = [
    "sine440.wav",
    "sine440.aiff",
    "sine440.flac",
    "sine440_alac.m4a",
    "sine440.mp3",
    "sine440.ogg",
    "sine440_aac.m4a",
];

/// Largest jump between neighbouring samples on either side.
pub fn largest_step(audio: &[[f32; 2]]) -> f32 {
    audio
        .windows(2)
        .flat_map(|w| [(w[1][0] - w[0][0]).abs(), (w[1][1] - w[0][1]).abs()])
        .fold(0.0, f32::max)
}
