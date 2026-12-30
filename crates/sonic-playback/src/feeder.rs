//! The decode thread's side: file → stereo → device rate → ring.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rtrb::{Producer, RingBuffer};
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

/// Fold interleaved audio of any layout down to stereo.
///
/// Mono goes to both sides. Three channels and 5.0/5.1 (`L R C [LFE] Ls Rs`)
/// use −3 dB centre and surrounds, scaled so the sum cannot clip; the LFE is
/// left out, as BS.775 recommends. Other layouts play their mean on both
/// sides, because guessing channel roles could drop content.
fn to_stereo(samples: &[f32], channels: usize, left: &mut Vec<f32>, right: &mut Vec<f32>) {
    const M3: f32 = std::f32::consts::FRAC_1_SQRT_2;
    left.clear();
    right.clear();
    for f in samples.chunks_exact(channels.max(1)) {
        let (l, r) = match *f {
            [m] => (m, m),
            [l, r] => (l, r),
            [l, r, c] => ((l + M3 * c) / (1.0 + M3), (r + M3 * c) / (1.0 + M3)),
            [l, r, c, ls, rs] | [l, r, c, _, ls, rs] => (
                (l + M3 * (c + ls)) / (1.0 + 2.0 * M3),
                (r + M3 * (c + rs)) / (1.0 + 2.0 * M3),
            ),
            _ => {
                #[allow(clippy::cast_precision_loss)]
                let mean = f.iter().sum::<f32>() / f.len() as f32;
                (mean, mean)
            }
        };
        left.push(l);
        right.push(r);
    }
}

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

/// What is being played.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // independent facts about one run
struct Source {
    path: PathBuf,
    stream: DecodedStream,
    rate: u32,
    /// Length found by decoding to the end; known only once reached.
    length: Option<u64>,
    passage: Option<Passage>,
    looping: bool,
    /// One resampler per side, restarted at every jump.
    resamplers: [MonoResampler; 2],
    /// Output frames ready to be cut into blocks, and how many are taken.
    ready: Vec<Frame>,
    taken: usize,
    /// Output position of the next frame to enter a block.
    out_position: u64,
    /// The current run has been decoded to its end.
    drained: bool,
    /// The current run has put audio in the ring.
    produced: bool,
    /// The block marked as last has been queued.
    closed: bool,
}

/// Decodes the current source into the ring.
#[derive(Debug)]
pub struct Feeder {
    ring: Producer<Block>,
    shared: Arc<Shared>,
    output_rate: u32,
    generation: u32,
    source: Option<Source>,
    left: Vec<f32>,
    right: Vec<f32>,
    resampled: [Vec<f32>; 2],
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
        left: Vec::new(),
        right: Vec::new(),
        resampled: [Vec::new(), Vec::new()],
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
        self.source.as_ref().map(|s| s.rate)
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
        let stream = open(path)?;
        let rate = stream.properties().sample_rate;
        self.source = Some(Source {
            path: path.to_owned(),
            stream,
            rate,
            length: None,
            passage: None,
            looping: false,
            resamplers: self.resamplers(rate),
            ready: Vec::new(),
            taken: 0,
            out_position: 0,
            drained: false,
            produced: false,
            closed: false,
        });
        Ok(rate)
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
            s.passage = passage;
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

    fn resamplers(&self, rate: u32) -> [MonoResampler; 2] {
        std::array::from_fn(|_| MonoResampler::new(rate, self.output_rate))
    }

    fn next_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.shared.set_generation(self.generation);
    }

    /// Reposition without starting a generation (used at loop edges too).
    fn jump(&mut self, at: u64) -> Result<(), MediaError> {
        let output_rate = self.output_rate;
        let Some(s) = &self.source else {
            return Ok(());
        };
        let resamplers = self.resamplers(s.rate);
        let Some(s) = &mut self.source else {
            return Ok(());
        };
        let mut at = at;
        if let Some(p) = s.passage {
            at = at.clamp(p.start, p.end.saturating_sub(1).max(p.start));
        }
        if let Some(length) = s.length {
            at = at.min(length.saturating_sub(1));
        }
        if s.stream.is_finished() {
            s.stream = open(&s.path)?;
        }
        if s.stream.position() != at {
            s.stream.seek(at)?;
        }
        s.resamplers = resamplers;
        s.ready.clear();
        s.taken = 0;
        s.out_position = scale(at, s.rate, output_rate);
        s.drained = false;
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
            let Some(s) = &self.source else { break };
            let left = s.ready.len() - s.taken;
            if s.closed {
                break;
            } else if left == 0 && s.drained && s.looping && s.produced {
                let start = s.passage.map_or(0, |p| p.start);
                self.jump(start)?;
            } else if left >= BLOCK_FRAMES || s.drained {
                self.cut_block();
                queued += 1;
            } else {
                self.decode()?;
            }
        }
        Ok(queued)
    }

    /// Move up to one block of ready frames into the ring.
    fn cut_block(&mut self) {
        let Some(s) = &mut self.source else { return };
        let mut block = Block::empty(self.generation, s.out_position);
        let len = (s.ready.len() - s.taken).min(BLOCK_FRAMES);
        block.frames[..len].copy_from_slice(&s.ready[s.taken..s.taken + len]);
        #[allow(clippy::cast_possible_truncation)] // len ≤ BLOCK_FRAMES
        {
            block.len = len as u16;
        }
        s.taken += len;
        s.out_position += len as u64;
        s.produced |= len > 0;
        // May be an empty block: the end is only discovered after the frames
        // before it were queued. A loop that yields nothing also ends here.
        block.last = s.drained && s.taken == s.ready.len() && !(s.looping && s.produced);
        s.closed = block.last;
        // The caller checked for room, and nothing else writes to the ring.
        let _ = self.ring.push(block);
    }

    /// Decode one packet into `ready`, stopping at the passage end.
    fn decode(&mut self) -> Result<(), MediaError> {
        let Some(s) = &mut self.source else {
            return Ok(());
        };
        s.ready.drain(..s.taken);
        s.taken = 0;

        let from = s.stream.position();
        let end = s.passage.map(|p| p.end);
        let reached_end = end.is_some_and(|e| from >= e);
        let block = if reached_end {
            None
        } else {
            s.stream.next_block()?
        };
        let [out_l, out_r] = &mut self.resampled;
        out_l.clear();
        out_r.clear();
        let [res_l, res_r] = &mut s.resamplers;
        if let Some(block) = block {
            to_stereo(
                block.samples,
                block.channels,
                &mut self.left,
                &mut self.right,
            );
            if let Some(end) = end {
                let room = usize::try_from(end - from).unwrap_or(usize::MAX);
                self.left.truncate(room);
                self.right.truncate(room);
            }
            if let Some(p) = s.passage {
                let edge = edge_frames(p, s.rate);
                shape_edges(&mut self.left, from, p, edge);
                shape_edges(&mut self.right, from, p, edge);
            }
            res_l.push(&self.left, &mut |b| out_l.extend_from_slice(b));
            res_r.push(&self.right, &mut |b| out_r.extend_from_slice(b));
        } else {
            if !reached_end {
                s.length = Some(s.stream.position());
            }
            res_l.finish(&mut |b| out_l.extend_from_slice(b));
            res_r.finish(&mut |b| out_r.extend_from_slice(b));
            s.drained = true;
        }
        s.ready
            .extend(out_l.iter().zip(out_r.iter()).map(|(l, r)| [*l, *r]));
        Ok(())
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
