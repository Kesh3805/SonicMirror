//! The audio callback's side: turns queued blocks into output frames.
//!
//! [`Mixer::render`] never allocates, locks, waits or touches a file. Every
//! interruption (pause, seek, new track, starvation) goes through one short
//! fade, so playback never steps from a sample straight to silence.

use std::sync::Arc;

use rtrb::Consumer;

use crate::monitor::{Band, Monitor};
use crate::ring::{Block, Frame, Shared};

/// Fade applied around every interruption.
const FADE_SECONDS: f32 = 0.005;
/// Time for the volume to travel its full range.
const VOLUME_SECONDS: f32 = 0.02;
/// Blocks that must be queued before audio starts or resumes (85 ms at 48 kHz).
/// The decode thread queues this many in one go, so waiting for them costs
/// little, while starting on less can run dry if that thread loses its core
/// right after a start.
const PRIME_BLOCKS: usize = 16;

/// What the control side asks for, read once per callback.
#[derive(Clone, Copy)]
struct Wanted {
    generation: u32,
    playing: bool,
    volume: f32,
    second: f32,
    gains: [f32; 2],
    band: Band,
}

/// Renders one deck: a recording, or two locked together of which one is heard.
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
    /// Crossfade between the recordings of a pair: 0 is the first, 1 the second.
    second: f32,
    gains: [f32; 2],
    /// Last source frame of each recording, held while fading out when nothing
    /// else is left.
    held: [Frame; 2],
    monitor: Monitor,
    /// Enough audio was queued to start this run.
    primed: bool,
    /// The final block has been consumed.
    finished: bool,
}

impl Mixer {
    pub fn new(ring: Consumer<Block>, shared: Arc<Shared>, sample_rate: u32) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let rate = sample_rate.max(1) as f32;
        let fade_step = 1.0 / (FADE_SECONDS * rate).max(1.0);
        Self {
            ring,
            volume: shared.volume(),
            generation: shared.generation(),
            shared,
            current: None,
            cursor: 0,
            fade: 0.0,
            fade_step,
            volume_step: 1.0 / (VOLUME_SECONDS * rate).max(1.0),
            second: 0.0,
            gains: [1.0; 2],
            held: [[0.0; 2]; 2],
            monitor: Monitor::new(rate, fade_step),
            primed: false,
            finished: false,
        }
    }

    /// Fill `out` with the next frames.
    pub fn render(&mut self, out: &mut [Frame]) {
        let wanted = Wanted {
            generation: self.shared.generation(),
            playing: self.shared.playing(),
            volume: self.shared.volume(),
            second: f32::from(u8::from(self.shared.second())),
            gains: self.shared.gains(),
            band: self.shared.band(),
        };
        for slot in out.iter_mut() {
            *slot = self.next(&wanted);
        }
        self.shared.set_silent(self.fade <= 0.0);
        self.shared.advance_clock(out.len() as u64);
    }

    fn next(&mut self, wanted: &Wanted) -> Frame {
        if self.fade <= 0.0 && self.generation != wanted.generation {
            self.adopt(wanted);
        }
        let step = self.volume_step;
        self.volume += (wanted.volume - self.volume).clamp(-step, step);
        for (gain, target) in self.gains.iter_mut().zip(wanted.gains) {
            *gain += (target - *gain).clamp(-step, step);
        }
        self.second += (wanted.second - self.second).clamp(-self.fade_step, self.fade_step);

        let leaving = self.generation != wanted.generation || !wanted.playing;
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
        let [a, b] = self.held;
        let of_a = self.gains[0] * (1.0 - self.second);
        let of_b = self.gains[1] * self.second;
        let mix = std::array::from_fn(|side| a[side] * of_a + b[side] * of_b);
        let gain = self.fade * self.volume;
        self.monitor.next(mix, wanted.band).map(|x| x * gain)
    }

    /// Switch to the wanted generation, dropping everything queued for older
    /// ones. Nothing is audible now, so the mix can jump.
    fn adopt(&mut self, wanted: &Wanted) {
        self.second = wanted.second;
        self.gains = wanted.gains;
        self.monitor.reset(wanted.band);
        self.current = None;
        self.cursor = 0;
        self.primed = false;
        self.finished = false;
        self.held = [[0.0; 2]; 2];
        self.generation = wanted.generation;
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

    /// Advance one frame of each recording into `held`. False when there is none.
    fn pull(&mut self) -> bool {
        loop {
            if let Some(block) = &self.current {
                if self.cursor < usize::from(block.len) {
                    self.held = [block.frames[self.cursor], block.other[self.cursor]];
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
