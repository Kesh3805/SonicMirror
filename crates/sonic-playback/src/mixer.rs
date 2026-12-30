//! The audio callback's side: turns queued blocks into output frames.
//!
//! [`Mixer::render`] never allocates, locks, waits or touches a file. Every
//! interruption (pause, seek, new track, starvation) goes through one short
//! fade, so playback never steps from a sample straight to silence.

use std::sync::Arc;

use rtrb::Consumer;

use crate::ring::{Block, Frame, Shared};

/// Fade applied around every interruption.
const FADE_SECONDS: f32 = 0.005;
/// Time for the volume to travel its full range.
const VOLUME_SECONDS: f32 = 0.02;
/// Blocks that must be queued before audio starts or resumes, so it does not
/// begin on a buffer that is about to run dry (21 ms at 48 kHz).
const PRIME_BLOCKS: usize = 4;

/// Renders one deck.
#[derive(Debug)]
pub struct Mixer {
    ring: Consumer<Block>,
    shared: Arc<Shared>,
    current: Option<Block>,
    cursor: usize,
    generation: u32,
    /// Fade level, 0 (silent) to 1.
    fade: f32,
    fade_step: f32,
    volume: f32,
    volume_step: f32,
    /// Last source frame, held while fading out when nothing else is left.
    held: Frame,
    /// Enough audio was queued to start this run.
    primed: bool,
    /// The final block has been consumed.
    finished: bool,
}

impl Mixer {
    pub fn new(ring: Consumer<Block>, shared: Arc<Shared>, sample_rate: u32) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let rate = sample_rate.max(1) as f32;
        Self {
            ring,
            volume: shared.volume(),
            generation: shared.generation(),
            shared,
            current: None,
            cursor: 0,
            fade: 0.0,
            fade_step: 1.0 / (FADE_SECONDS * rate).max(1.0),
            volume_step: 1.0 / (VOLUME_SECONDS * rate).max(1.0),
            held: [0.0; 2],
            primed: false,
            finished: false,
        }
    }

    /// Fill `out` with the next frames.
    pub fn render(&mut self, out: &mut [Frame]) {
        let target = self.shared.generation();
        let playing = self.shared.playing();
        let volume = self.shared.volume();
        for slot in out.iter_mut() {
            *slot = self.next(target, playing, volume);
        }
        self.shared.set_silent(self.fade <= 0.0);
        self.shared.advance_clock(out.len() as u64);
    }

    fn next(&mut self, target: u32, playing: bool, volume: f32) -> Frame {
        if self.fade <= 0.0 && self.generation != target {
            self.adopt(target);
        }
        let step = self.volume_step;
        self.volume += (volume - self.volume).clamp(-step, step);

        let leaving = self.generation != target || !playing;
        if self.fade <= 0.0 && (leaving || !self.ready()) {
            return [0.0; 2];
        }
        // While fading out the old audio keeps running underneath; if it has
        // run out, its last frame is held and faded instead.
        let flowing = self.primed && self.pull();
        self.fade = if leaving || !flowing {
            (self.fade - self.fade_step).max(0.0)
        } else {
            (self.fade + self.fade_step).min(1.0)
        };
        let gain = self.fade * self.volume;
        [self.held[0] * gain, self.held[1] * gain]
    }

    /// Switch to `target`, dropping everything queued for older generations.
    fn adopt(&mut self, target: u32) {
        self.current = None;
        self.cursor = 0;
        self.primed = false;
        self.finished = false;
        self.held = [0.0; 2];
        self.generation = target;
        self.discard_superseded();
    }

    /// Drop queued blocks of other generations. At most a ring's worth.
    fn discard_superseded(&mut self) {
        while self
            .ring
            .peek()
            .is_ok_and(|b| b.generation != self.generation)
        {
            let _ = self.ring.pop();
        }
    }

    /// Whether playback may start: discards superseded blocks, then waits for
    /// a short queue (or a passage too short to fill one).
    fn ready(&mut self) -> bool {
        if self.finished {
            return false;
        }
        self.discard_superseded();
        if !self.primed {
            let queued = self.ring.slots();
            self.primed = queued >= PRIME_BLOCKS
                || self.ring.read_chunk(queued).is_ok_and(|c| {
                    let (a, b) = c.as_slices();
                    a.iter().chain(b).any(|b| b.last)
                });
        }
        self.primed
    }

    /// Advance one source frame into `held`. False when there is none.
    fn pull(&mut self) -> bool {
        loop {
            if let Some(block) = &self.current {
                if self.cursor < usize::from(block.len) {
                    self.held = block.frames[self.cursor];
                    self.cursor += 1;
                    self.shared
                        .publish(self.generation, block.position + self.cursor as u64);
                    return true;
                }
                if block.last {
                    self.finished = true;
                    self.primed = false;
                    self.current = None;
                    self.shared.mark_ended(self.generation);
                    return false;
                }
            }
            // Clear first: a spent block must never be played again.
            self.cursor = 0;
            self.current = None;
            self.current = match self.ring.peek() {
                Ok(b) if b.generation == self.generation => self.ring.pop().ok(),
                // Superseded: the switch happens once this one has faded.
                Ok(_) => return false,
                Err(_) => None,
            };
            if self.current.is_none() {
                self.primed = false;
                // Running dry because a newer request took over is not a fault.
                if self.shared.generation() == self.generation {
                    self.shared.count_underrun();
                }
                return false;
            }
        }
    }
}
