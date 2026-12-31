//! The decode thread's side: file → stereo → device rate → ring.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rtrb::{Producer, RingBuffer};
use sonic_core::dsp::fold::to_stereo;
use sonic_core::dsp::resample::MonoResampler;
use sonic_core::media::{DecodedStream, MediaError};

use crate::mixer::Mixer;
use crate::ring::{BLOCK_FRAMES, Block, Frame, RING_BLOCKS, Shared};

/// Half-open passage `[start, end)` in source frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Passage {
    pub start: u64,
    pub end: u64,
}

/// Fade at the cut edges of a passage, so starting, stopping or looping in the
/// middle of a waveform does not click.
const EDGE_SECONDS: f64 = 0.003;

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn scale(frames: u64, from: u32, to: u32) -> u64 {
    (frames as f64 * f64::from(to) / f64::from(from)).round() as u64
}

fn open(path: &Path) -> Result<DecodedStream, MediaError> {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    DecodedStream::open(Box::new(std::fs::File::open(path)?), extension.as_deref())
}

/// One recording being decoded.
#[derive(Debug)]
struct Voice {
    path: PathBuf,
    stream: DecodedStream,
    rate: u32,
    /// Length found by decoding to the end; known only once reached.
    length: Option<u64>,
    /// The stretch to play, in this recording's own frames.
    passage: Option<Passage>,
    /// One resampler per side, restarted at every jump.
    resamplers: [MonoResampler; 2],
    /// Output frames ready to be cut into blocks, and how many are taken.
    ready: Vec<Frame>,
    taken: usize,
    /// The current run has been decoded to its end.
    drained: bool,
}

fn resamplers(from: u32, to: u32) -> [MonoResampler; 2] {
    std::array::from_fn(|_| MonoResampler::new(from, to))
}

impl Voice {
    fn open(path: &Path, output_rate: u32) -> Result<Self, MediaError> {
        let stream = open(path)?;
        let rate = stream.properties().sample_rate;
        Ok(Self {
            path: path.to_owned(),
            stream,
            rate,
            length: None,
            passage: None,
            resamplers: resamplers(rate, output_rate),
            ready: Vec::new(),
            taken: 0,
            drained: false,
        })
    }

    /// Frames ready to be cut into blocks.
    fn left(&self) -> usize {
        self.ready.len() - self.taken
    }

    /// Everything of this run has been cut into blocks.
    fn exhausted(&self) -> bool {
        self.drained && self.left() == 0
    }

    /// Continue from `at`, kept inside the passage and the file. Returns where
    /// that is.
    fn jump(&mut self, at: u64, output_rate: u32) -> Result<u64, MediaError> {
        let mut at = at;
        if let Some(p) = self.passage {
            at = at.clamp(p.start, p.end.saturating_sub(1).max(p.start));
        }
        if let Some(length) = self.length {
            at = at.min(length.saturating_sub(1));
        }
        if self.stream.is_finished() {
            self.stream = open(&self.path)?;
        }
        if self.stream.position() != at {
            self.stream.seek(at)?;
        }
        self.resamplers = resamplers(self.rate, output_rate);
        self.ready.clear();
        self.taken = 0;
        self.drained = false;
        Ok(at)
    }

    /// Move the next frames into `out`.
    fn take(&mut self, out: &mut [Frame]) {
        out.copy_from_slice(&self.ready[self.taken..self.taken + out.len()]);
        self.taken += out.len();
    }

    /// Decode one packet into `ready`, stopping at the passage end.
    fn decode(&mut self, scratch: &mut Scratch) -> Result<(), MediaError> {
        self.ready.drain(..self.taken);
        self.taken = 0;

        let from = self.stream.position();
        let end = self.passage.map(|p| p.end);
        let reached_end = end.is_some_and(|e| from >= e);
        let block = if reached_end {
            None
        } else {
            self.stream.next_block()?
        };
        let Scratch {
            left,
            right,
            resampled: [out_l, out_r],
        } = scratch;
        out_l.clear();
        out_r.clear();
        let [res_l, res_r] = &mut self.resamplers;
        if let Some(block) = block {
            to_stereo(block.samples, block.channels, left, right);
            if let Some(end) = end {
                let room = usize::try_from(end - from).unwrap_or(usize::MAX);
                left.truncate(room);
                right.truncate(room);
            }
            if let Some(p) = self.passage {
                let edge = edge_frames(p, self.rate);
                shape_edges(left, from, p, edge);
                shape_edges(right, from, p, edge);
            }
            res_l.push(left, &mut |b| out_l.extend_from_slice(b));
            res_r.push(right, &mut |b| out_r.extend_from_slice(b));
        } else {
            if !reached_end {
                self.length = Some(self.stream.position());
            }
            res_l.finish(&mut |b| out_l.extend_from_slice(b));
            res_r.finish(&mut |b| out_r.extend_from_slice(b));
            self.drained = true;
        }
        self.ready
            .extend(out_l.iter().zip(out_r.iter()).map(|(l, r)| [*l, *r]));
        Ok(())
    }
}

/// What is being played: a recording, or a pair that advances frame by frame
/// together. Both of a pair travel in the same blocks, so nothing that happens
/// to playback can move one against the other.
#[derive(Debug)]
struct Source {
    main: Voice,
    other: Option<Paired>,
    looping: bool,
    /// Output position of the next frame to enter a block.
    out_position: u64,
    /// The current run has put audio in the ring.
    produced: bool,
    /// The block marked as last has been queued.
    closed: bool,
}

/// The second recording of a pair.
#[derive(Debug)]
struct Paired {
    voice: Voice,
    /// Its position when the first recording is at 0, in its own frames.
    offset: i64,
}

impl Paired {
    /// Where this recording is when the first one is at `at` (of `rate`).
    fn place(&self, at: u64, rate: u32) -> u64 {
        scale(at, rate, self.voice.rate).saturating_add_signed(self.offset)
    }
}

impl Source {
    /// The run is over as soon as either recording is.
    fn exhausted(&self) -> bool {
        self.main.exhausted() || self.other.as_ref().is_some_and(|o| o.voice.exhausted())
    }

    /// Frames that can be cut now, at most a block.
    fn cuttable(&self) -> usize {
        let other = self.other.as_ref().map_or(usize::MAX, |o| o.voice.left());
        self.main.left().min(other).min(BLOCK_FRAMES)
    }

    /// A recording that must be decoded further before the next block.
    fn short(&mut self) -> Option<&mut Voice> {
        let have = [Some(&self.main), self.other.as_ref().map(|o| &o.voice)];
        let wanted = have
            .iter()
            .flatten()
            .filter(|v| v.drained)
            .map(|v| v.left())
            .fold(BLOCK_FRAMES, usize::min);
        let lacks = |v: &Voice| !v.drained && v.left() < wanted;
        if lacks(&self.main) {
            return Some(&mut self.main);
        }
        self.other
            .as_mut()
            .map(|o| &mut o.voice)
            .filter(|v| lacks(v))
    }
}

/// Buffers reused between packets.
#[derive(Debug, Default)]
struct Scratch {
    left: Vec<f32>,
    right: Vec<f32>,
    resampled: [Vec<f32>; 2],
}

/// Decodes the current source into the ring.
#[derive(Debug)]
pub struct Feeder {
    ring: Producer<Block>,
    shared: Arc<Shared>,
    output_rate: u32,
    generation: u32,
    source: Option<Source>,
    scratch: Scratch,
}

/// A connected feeder and mixer for a device running at `output_rate`.
pub fn deck(output_rate: u32, shared: &Arc<Shared>) -> (Feeder, Mixer) {
    let (producer, consumer) = RingBuffer::new(RING_BLOCKS);
    let feeder = Feeder {
        ring: producer,
        shared: Arc::clone(shared),
        output_rate,
        generation: shared.generation(),
        source: None,
        scratch: Scratch::default(),
    };
    (
        feeder,
        Mixer::new(consumer, Arc::clone(shared), output_rate),
    )
}

impl Feeder {
    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn source_rate(&self) -> Option<u32> {
        self.source.as_ref().map(|s| s.main.rate)
    }

    /// Convert an output position to seconds in the track.
    pub fn seconds(&self, output_frames: u64) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let frames = output_frames as f64;
        frames / f64::from(self.output_rate)
    }

    /// Open `path` at its beginning, replacing what was playing. Returns its
    /// sample rate.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be opened or decoded; the previous source is
    /// dropped either way.
    pub fn load(&mut self, path: &Path) -> Result<u32, MediaError> {
        self.unload();
        let main = Voice::open(path, self.output_rate)?;
        let rate = main.rate;
        self.source = Some(Source {
            main,
            other: None,
            looping: false,
            out_position: 0,
            produced: false,
            closed: false,
        });
        Ok(rate)
    }

    /// Lock the recording at `path` to the loaded one, `offset_ms` ahead of it.
    /// Playback then ends where the first of them does. Follow with a seek or
    /// [`Self::set_passage`], which positions both.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be opened or decoded.
    pub fn pair(&mut self, path: &Path, offset_ms: f64) -> Result<(), MediaError> {
        if let Some(s) = &mut self.source {
            let voice = Voice::open(path, self.output_rate)?;
            #[allow(clippy::cast_possible_truncation)]
            let offset = (offset_ms * f64::from(voice.rate) / 1000.0).round() as i64;
            s.other = Some(Paired { voice, offset });
        }
        Ok(())
    }

    /// Forget the source and stop its audio.
    pub fn unload(&mut self) {
        self.source = None;
        self.next_generation();
    }

    /// Continue from `at` source frames, clamped to the passage if there is one.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be repositioned.
    pub fn seek(&mut self, at: u64) -> Result<(), MediaError> {
        self.next_generation();
        self.jump(at)
    }

    /// Change the passage and restart at `at`.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be repositioned.
    pub fn set_passage(&mut self, passage: Option<Passage>, at: u64) -> Result<(), MediaError> {
        if let Some(s) = &mut self.source {
            s.main.passage = passage;
            let rate = s.main.rate;
            if let Some(o) = &mut s.other {
                o.voice.passage = passage.map(|p| Passage {
                    start: o.place(p.start, rate),
                    end: o.place(p.end, rate),
                });
            }
        }
        self.seek(at)
    }

    /// Turn looping on or off. Audio already queued still plays, so the change
    /// takes effect at the next edge that has not been decoded.
    pub fn set_looping(&mut self, looping: bool) {
        if let Some(s) = &mut self.source {
            s.looping = looping;
        }
    }

    fn next_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.shared.set_generation(self.generation);
    }

    /// Reposition without starting a generation (used at loop edges too).
    fn jump(&mut self, at: u64) -> Result<(), MediaError> {
        let output_rate = self.output_rate;
        let Some(s) = &mut self.source else {
            return Ok(());
        };
        let at = s.main.jump(at, output_rate)?;
        if let Some(o) = &mut s.other {
            let place = o.place(at, s.main.rate);
            o.voice.jump(place, output_rate)?;
        }
        s.out_position = scale(at, s.main.rate, output_rate);
        s.produced = false;
        s.closed = false;
        Ok(())
    }

    /// Decode and queue audio until the ring is full or `max_blocks` were
    /// queued. Returns how many blocks went in; 0 means there is nothing to do.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be decoded further.
    pub fn fill(&mut self, max_blocks: usize) -> Result<usize, MediaError> {
        let mut queued = 0;
        while queued < max_blocks && !self.ring.is_full() {
            let Some(s) = &mut self.source else { break };
            if s.closed {
                break;
            } else if s.exhausted() && s.looping && s.produced {
                let start = s.main.passage.map_or(0, |p| p.start);
                self.jump(start)?;
            } else if let Some(voice) = s.short() {
                voice.decode(&mut self.scratch)?;
            } else {
                self.cut_block();
                queued += 1;
            }
        }
        Ok(queued)
    }

    /// Move up to one block of ready frames into the ring.
    fn cut_block(&mut self) {
        let Some(s) = &mut self.source else { return };
        let mut block = Block::empty(self.generation, s.out_position);
        let len = s.cuttable();
        s.main.take(&mut block.frames[..len]);
        if let Some(o) = &mut s.other {
            o.voice.take(&mut block.other[..len]);
        }
        #[allow(clippy::cast_possible_truncation)] // len ≤ BLOCK_FRAMES
        {
            block.len = len as u16;
        }
        s.out_position += len as u64;
        s.produced |= len > 0;
        // May be an empty block: the end is only discovered after the frames
        // before it were queued. A loop that yields nothing also ends here.
        block.last = s.exhausted() && !(s.looping && s.produced);
        s.closed = block.last;
        // The caller checked for room, and nothing else writes to the ring.
        let _ = self.ring.push(block);
    }
}

fn edge_frames(p: Passage, rate: u32) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let wanted = (EDGE_SECONDS * f64::from(rate)) as u64;
    wanted.min((p.end - p.start) / 2).max(1)
}

/// Fade the first and last `edge` frames of the passage. The very start of the
/// track is left alone: nothing was cut there.
fn shape_edges(samples: &mut [f32], from: u64, p: Passage, edge: u64) {
    for (i, x) in samples.iter_mut().enumerate() {
        let at = from + i as u64;
        let into = if p.start == 0 { edge } else { at - p.start };
        let left = p.end - 1 - at;
        let near = into.min(left);
        if near < edge {
            #[allow(clippy::cast_precision_loss)]
            {
                *x *= near as f32 / edge as f32;
            }
        }
    }
}
