//! What crosses between the decode thread and the audio callback.
//!
//! Audio travels in fixed-size [`Block`]s through a lock-free single-producer
//! single-consumer ring. Everything else is an atomic in [`Shared`]. Each load
//! or seek starts a new *generation*; blocks of an older one are discarded, so
//! audio from a superseded request can never be heard.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use crate::monitor::Band;

/// One stereo output frame.
pub type Frame = [f32; 2];

/// Frames per block (5.3 ms at 48 kHz).
pub const BLOCK_FRAMES: usize = 256;

/// Blocks the ring holds: about 0.7 s at 48 kHz, enough to ride out disk and
/// scheduling stalls while analysis is running.
pub const RING_BLOCKS: usize = 128;

/// Decoded, resampled audio for one stretch of a track.
#[derive(Debug, Clone, Copy)]
pub struct Block {
    pub generation: u32,
    /// Track position of the first frame, in output frames.
    pub position: u64,
    pub len: u16,
    /// Nothing follows this block in its generation.
    pub last: bool,
    pub frames: [Frame; BLOCK_FRAMES],
    /// The same stretch of the recording it is compared with, or silence.
    pub other: [Frame; BLOCK_FRAMES],
}

impl Block {
    pub fn empty(generation: u32, position: u64) -> Self {
        Self {
            generation,
            position,
            len: 0,
            last: false,
            frames: [[0.0; 2]; BLOCK_FRAMES],
            other: [[0.0; 2]; BLOCK_FRAMES],
        }
    }
}

/// Bits of a packed progress word that hold the position; the rest hold the
/// low bits of the generation. 2^40 frames is over 260 days at 48 kHz.
const POSITION_BITS: u32 = 40;
const POSITION_MASK: u64 = (1 << POSITION_BITS) - 1;
const GENERATION_MASK: u32 = (1 << (64 - POSITION_BITS)) - 1;

/// State shared by the control thread and the callback. No locks.
#[derive(Debug)]
pub struct Shared {
    playing: AtomicBool,
    volume: AtomicU32,
    /// Index of the frequency band that is heard.
    band: AtomicU8,
    /// Listen to the second recording of a pair.
    second: AtomicBool,
    /// Fixed linear gain of each recording.
    gains: [AtomicU32; 2],
    generation: AtomicU32,
    /// Generation and position in one word, so they are always read together.
    progress: AtomicU64,
    /// Generation whose audio has been played to the end.
    ended: AtomicU32,
    underruns: AtomicU64,
    /// Output frames rendered since the stream opened.
    clock: AtomicU64,
    /// The mixer has faded out completely.
    silent: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            playing: AtomicBool::new(false),
            volume: AtomicU32::new(1.0f32.to_bits()),
            band: AtomicU8::new(0),
            second: AtomicBool::new(false),
            gains: std::array::from_fn(|_| AtomicU32::new(1.0f32.to_bits())),
            generation: AtomicU32::new(0),
            progress: AtomicU64::new(0),
            ended: AtomicU32::new(0),
            underruns: AtomicU64::new(0),
            clock: AtomicU64::new(0),
            silent: AtomicBool::new(true),
        }
    }
}

impl Shared {
    pub fn set_playing(&self, playing: bool) {
        self.playing.store(playing, Ordering::Release);
    }

    pub fn playing(&self) -> bool {
        self.playing.load(Ordering::Acquire)
    }

    pub fn set_volume(&self, volume: f32) {
        self.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    pub fn set_band(&self, band: Band) {
        self.band.store(band as u8, Ordering::Relaxed);
    }

    pub fn band(&self) -> Band {
        Band::from_index(self.band.load(Ordering::Relaxed))
    }

    /// Choose which recording of a pair is heard.
    pub fn set_second(&self, second: bool) {
        self.second.store(second, Ordering::Release);
    }

    pub fn second(&self) -> bool {
        self.second.load(Ordering::Acquire)
    }

    pub fn set_gains(&self, gains: [f32; 2]) {
        for (slot, gain) in self.gains.iter().zip(gains) {
            slot.store(gain.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn gains(&self) -> [f32; 2] {
        std::array::from_fn(|i| f32::from_bits(self.gains[i].load(Ordering::Relaxed)))
    }

    /// Make `generation` current; older audio stops being played.
    pub fn set_generation(&self, generation: u32) {
        self.generation.store(generation, Ordering::Release);
    }

    pub fn generation(&self) -> u32 {
        self.generation.load(Ordering::Acquire)
    }

    pub(crate) fn publish(&self, generation: u32, position: u64) {
        let tag = u64::from(generation & GENERATION_MASK) << POSITION_BITS;
        self.progress
            .store(tag | (position & POSITION_MASK), Ordering::Release);
    }

    /// Position reached in `generation`, or `None` if none of it has been
    /// played yet.
    pub fn position(&self, generation: u32) -> Option<u64> {
        let word = self.progress.load(Ordering::Acquire);
        (word >> POSITION_BITS == u64::from(generation & GENERATION_MASK))
            .then_some(word & POSITION_MASK)
    }

    pub(crate) fn mark_ended(&self, generation: u32) {
        self.ended.store(generation, Ordering::Release);
    }

    pub fn has_ended(&self, generation: u32) -> bool {
        self.ended.load(Ordering::Acquire) == generation
    }

    pub(crate) fn count_underrun(&self) {
        self.underruns.fetch_add(1, Ordering::Relaxed);
    }

    /// Times playback ran out of decoded audio since the stream opened.
    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    pub(crate) fn advance_clock(&self, frames: u64) {
        self.clock.fetch_add(frames, Ordering::Relaxed);
    }

    /// Output frames rendered since the stream opened, playing or not.
    pub fn clock(&self) -> u64 {
        self.clock.load(Ordering::Relaxed)
    }

    pub(crate) fn set_silent(&self, silent: bool) {
        self.silent.store(silent, Ordering::Release);
    }

    pub fn silent(&self) -> bool {
        self.silent.load(Ordering::Acquire)
    }
}
