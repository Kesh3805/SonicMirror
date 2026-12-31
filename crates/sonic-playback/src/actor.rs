//! The playback actor: one thread that owns the output, the decoder and the
//! transport state. Callers send commands and receive state; nobody shares
//! mutable playback state with it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use thread_priority::{ThreadPriority, set_current_thread_priority};

use crate::feeder::{Feeder, Passage};
use crate::monitor::Band;
use crate::ring::Shared;
use crate::state::{
    ErrorInfo, Pair, PairState, PassageMs, PlaybackError, PlaybackState, Side, Status, Track,
    TrackSummary,
};

/// Position updates per second while playing (SAD §49).
const UPDATE_EVERY: Duration = Duration::from_millis(250);
/// Blocks queued between looks at the command queue (~85 ms of audio).
const FILL_BATCH: usize = 16;
/// How long to sleep when the ring is full and audio is running.
const TOP_UP_EVERY: Duration = Duration::from_millis(10);
/// The same, while a new request is waiting to be heard.
const START_EVERY: Duration = Duration::from_millis(1);
/// Sleep when nothing is playing; commands wake the thread at once.
const IDLE_WAIT: Duration = Duration::from_millis(500);
/// Quiet time before the output is released, so a paused app does not keep
/// the computer awake.
const RELEASE_AFTER: Duration = Duration::from_secs(5);
/// Shortest passage that can be played or looped.
const MIN_PASSAGE_MS: f64 = 20.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Replace the current track and start playing.
    Load {
        track: Track,
        position_ms: f64,
        passage: Option<PassageMs>,
        looping: bool,
    },
    /// Replace what is loaded with two recordings played as one.
    LoadPair {
        pair: Pair,
        position_ms: f64,
        passage: Option<PassageMs>,
        looping: bool,
    },
    Play,
    Pause,
    Toggle,
    /// Hear the other recording of the pair.
    Switch,
    /// Say which recording is which in a blind pair.
    Reveal,
    /// Unload the track.
    Stop,
    Seek {
        position_ms: f64,
    },
    /// Restrict playback to a passage and jump to its start, or lift the
    /// restriction and carry on from the current position.
    SetPassage(Option<PassageMs>),
    SetLooping(bool),
    SetVolume(f32),
    /// Hear only one frequency band, of whatever plays, until it is reset.
    SetBand(Band),
}

/// An audio output the actor can open.
pub trait Output {
    /// Open the current default output and connect a deck to it, replacing any
    /// previous one. `lost` is raised if it later disappears.
    ///
    /// # Errors
    ///
    /// Fails when there is no usable output.
    fn open(
        &mut self,
        shared: &Arc<Shared>,
        lost: &Arc<AtomicBool>,
    ) -> Result<Feeder, PlaybackError>;

    /// Start or suspend the device without closing it.
    ///
    /// # Errors
    ///
    /// Fails when the device is gone.
    fn set_running(&mut self, running: bool) -> Result<(), PlaybackError>;

    fn close(&mut self);
}

/// The open output and the deck feeding it.
struct Deck {
    feeder: Feeder,
    shared: Arc<Shared>,
    lost: Arc<AtomicBool>,
    running: bool,
    /// The current track is open in the feeder.
    loaded: bool,
}

struct Current {
    what: Loaded,
    passage: Option<PassageMs>,
    looping: bool,
}

enum Loaded {
    One(Track),
    Pair(Pair),
}

impl Current {
    /// The timeline in milliseconds: the track, or the stretch of A during
    /// which both recordings exist. The end is unknown if a duration is.
    #[allow(clippy::cast_precision_loss)]
    fn span(&self) -> (f64, Option<f64>) {
        let ms = |t: &Track| t.duration_ms.map(|d| d as f64);
        match &self.what {
            Loaded::One(t) => (0.0, ms(t)),
            Loaded::Pair(p) => {
                let start = (-p.offset_ms).max(0.0);
                let b = ms(&p.b).map(|d| d - p.offset_ms);
                (start, ms(&p.a).zip(b).map(|(a, b)| a.min(b).max(start)))
            }
        }
    }

    fn path(&self) -> &std::path::Path {
        match &self.what {
            Loaded::One(t) | Loaded::Pair(Pair { a: t, .. }) => &t.path,
        }
    }

    fn pair(&self) -> Option<&Pair> {
        match &self.what {
            Loaded::One(_) => None,
            Loaded::Pair(p) => Some(p),
        }
    }

    /// B is heard, whatever the pair calls it.
    fn hears_b(&self) -> bool {
        self.pair()
            .is_some_and(|p| p.second != p.blind.unwrap_or(false))
    }

    fn gains(&self) -> [f32; 2] {
        #[allow(clippy::cast_possible_truncation)]
        self.pair().map_or([1.0; 2], |p| {
            p.gains_db.map(|db| 10f64.powf(db / 20.0) as f32)
        })
    }

    /// The track being heard, unless that is a secret.
    fn track(&self) -> Option<&Track> {
        match &self.what {
            Loaded::One(t) => Some(t),
            Loaded::Pair(p) if p.blind.is_some() => None,
            Loaded::Pair(p) => Some(if p.second { &p.b } else { &p.a }),
        }
    }

    fn pair_state(&self) -> Option<PairState> {
        self.pair().map(|p| PairState {
            side: match (p.blind.is_some(), p.second) {
                (false, false) => Side::A,
                (false, true) => Side::B,
                (true, false) => Side::First,
                (true, true) => Side::Second,
            },
            matched: p.matched,
            blind: p.blind.is_some(),
            first: p
                .revealed
                .map(|flipped| if flipped { Side::B } else { Side::A }),
            track_ids: p.blind.is_none().then(|| [p.a.id.clone(), p.b.id.clone()]),
        })
    }
}

pub struct Actor<O> {
    output: O,
    deck: Option<Deck>,
    current: Option<Current>,
    /// Position when the deck has not reported one: the last request.
    position_ms: f64,
    playing: bool,
    ended: bool,
    error: Option<ErrorInfo>,
    volume: f32,
    band: Band,
    revision: u64,
    quiet_since: Option<Instant>,
}

impl<O: std::fmt::Debug> std::fmt::Debug for Actor<O> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Actor")
            .field("output", &self.output)
            .field("playing", &self.playing)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// Loudness follows roughly the square of the slider, so its travel feels even.
fn gain(volume: f32) -> f32 {
    volume * volume
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn frames(ms: f64, rate: u32) -> u64 {
    (ms.max(0.0) * f64::from(rate) / 1000.0).round() as u64
}

/// Drop requests a later one in the same batch makes pointless, so sweeping
/// across many tracks or positions only opens the last (latest wins).
fn coalesce(batch: Vec<Command>) -> Vec<Command> {
    let last_load = batch.iter().rposition(|c| {
        matches!(
            c,
            Command::Load { .. } | Command::LoadPair { .. } | Command::Stop
        )
    });
    let last_jump = batch
        .iter()
        .rposition(|c| matches!(c, Command::Seek { .. } | Command::SetPassage(_)));
    batch
        .into_iter()
        .enumerate()
        .filter(|(i, c)| match c {
            Command::SetVolume(_) | Command::SetBand(_) => true,
            Command::Seek { .. } => {
                last_load.is_none_or(|l| *i > l) && last_jump.is_none_or(|j| *i >= j)
            }
            _ => last_load.is_none_or(|l| *i >= l),
        })
        .map(|(_, c)| c)
        .collect()
}

impl<O: Output> Actor<O> {
    pub fn new(output: O) -> Self {
        Self {
            output,
            deck: None,
            current: None,
            position_ms: 0.0,
            playing: false,
            ended: false,
            error: None,
            volume: 1.0,
            band: Band::Full,
            revision: 0,
            quiet_since: None,
        }
    }

    /// Apply queued commands, oldest first.
    pub fn apply(&mut self, batch: Vec<Command>) {
        for command in coalesce(batch) {
            self.revision += 1;
            if let Err(e) = self.run(command) {
                self.fail(&e);
            }
        }
    }

    fn run(&mut self, command: Command) -> Result<(), PlaybackError> {
        match command {
            Command::Load {
                track,
                position_ms,
                passage,
                looping,
            } => self.load(Loaded::One(track), position_ms, passage, looping),
            Command::LoadPair {
                pair,
                position_ms,
                passage,
                looping,
            } => self.load(Loaded::Pair(pair), position_ms, passage, looping),
            Command::Switch => {
                if let Some(Loaded::Pair(p)) = self.current.as_mut().map(|c| &mut c.what) {
                    p.second = !p.second;
                }
                self.mix();
                Ok(())
            }
            Command::Reveal => {
                if let Some(Loaded::Pair(p)) = self.current.as_mut().map(|c| &mut c.what)
                    && let Some(flipped) = p.blind.take()
                {
                    p.second = p.second != flipped;
                    p.revealed = Some(flipped);
                }
                Ok(())
            }
            Command::Play => self.play(),
            Command::Pause => {
                self.pause();
                Ok(())
            }
            Command::Toggle => {
                if self.playing {
                    self.pause();
                    Ok(())
                } else {
                    self.play()
                }
            }
            Command::Stop => {
                self.pause();
                if let Some(d) = &mut self.deck {
                    d.feeder.unload();
                    d.loaded = false;
                }
                self.current = None;
                self.position_ms = 0.0;
                self.ended = false;
                self.error = None;
                Ok(())
            }
            Command::Seek { position_ms } => self.jump(position_ms),
            Command::SetPassage(passage) => {
                let at = self.position();
                let Some(c) = &mut self.current else {
                    return Ok(());
                };
                c.passage = passage.and_then(|p| tidy(p, c.span()));
                let at = c.passage.map_or(at, |p| p.start_ms);
                self.jump(at)
            }
            Command::SetLooping(looping) => {
                let at = self.position();
                if let Some(c) = &mut self.current {
                    c.looping = looping;
                    // Requeue, since up to a ring of audio past (or looped
                    // from) the edge was decoded under the old setting.
                    return self.jump(at);
                }
                Ok(())
            }
            Command::SetVolume(volume) => {
                if volume.is_finite() {
                    self.volume = volume.clamp(0.0, 1.0);
                }
                if let Some(d) = &self.deck {
                    d.shared.set_volume(gain(self.volume));
                }
                Ok(())
            }
            Command::SetBand(band) => {
                self.band = band;
                if let Some(d) = &self.deck {
                    d.shared.set_band(band);
                }
                Ok(())
            }
        }
    }

    fn load(
        &mut self,
        what: Loaded,
        position_ms: f64,
        passage: Option<PassageMs>,
        looping: bool,
    ) -> Result<(), PlaybackError> {
        let mut current = Current {
            what,
            passage: None,
            looping,
        };
        let span = current.span();
        current.passage = passage.and_then(|p| tidy(p, span));
        self.position_ms = current.passage.map_or(position_ms.max(span.0), |p| {
            position_ms.clamp(p.start_ms, p.end_ms)
        });
        self.current = Some(current);
        if let Some(d) = &mut self.deck {
            d.loaded = false;
        }
        self.play()
    }

    /// Tell the callback which recording to play, and how loud each is.
    fn mix(&self) {
        if let (Some(c), Some(d)) = (&self.current, &self.deck) {
            d.shared.set_gains(c.gains());
            d.shared.set_second(c.hears_b());
        }
    }

    fn play(&mut self) -> Result<(), PlaybackError> {
        let Some(current) = &self.current else {
            return Ok(());
        };
        if self.ended {
            self.position_ms = current.passage.map_or(current.span().0, |p| p.start_ms);
            if let Some(d) = &mut self.deck {
                d.loaded = false;
            }
        }
        self.ended = false;
        self.error = None;
        if self.deck.is_none() {
            let shared = Arc::new(Shared::default());
            shared.set_volume(gain(self.volume));
            shared.set_band(self.band);
            let lost = Arc::new(AtomicBool::new(false));
            let feeder = self.output.open(&shared, &lost)?;
            self.deck = Some(Deck {
                feeder,
                shared,
                lost,
                running: false,
                loaded: false,
            });
        }
        self.open_current()?;
        if let Some(d) = &mut self.deck {
            // Have audio waiting before the device asks for it.
            d.feeder.fill(FILL_BATCH)?;
            d.shared.set_playing(true);
            if !d.running {
                self.output.set_running(true)?;
                d.running = true;
            }
        }
        self.playing = true;
        self.quiet_since = None;
        Ok(())
    }

    fn pause(&mut self) {
        self.position_ms = self.position();
        self.playing = false;
        if let Some(d) = &self.deck {
            d.shared.set_playing(false);
        }
        self.quiet_since = Some(Instant::now());
    }

    /// Open the current track in the deck if it is not already.
    fn open_current(&mut self) -> Result<(), PlaybackError> {
        let (Some(c), Some(d)) = (&self.current, &mut self.deck) else {
            return Ok(());
        };
        if d.loaded {
            return Ok(());
        }
        let rate = d.feeder.load(c.path())?;
        if let Some(p) = c.pair() {
            d.feeder.pair(&p.b.path, p.offset_ms)?;
        }
        d.shared.set_gains(c.gains());
        d.shared.set_second(c.hears_b());
        d.feeder.set_looping(c.looping);
        d.feeder.set_passage(
            passage_frames(c.passage, rate),
            frames(self.position_ms, rate),
        )?;
        d.loaded = true;
        Ok(())
    }

    fn jump(&mut self, position_ms: f64) -> Result<(), PlaybackError> {
        let Some(c) = &self.current else {
            return Ok(());
        };
        let mut at = if position_ms.is_finite() {
            position_ms.max(0.0)
        } else {
            0.0
        };
        let (start, end) = c.span();
        at = at.min(end.map_or(f64::INFINITY, |e| e - 1.0)).max(start);
        if let Some(p) = c.passage {
            at = at.clamp(p.start_ms, p.end_ms);
        }
        self.position_ms = at;
        self.ended = false;
        if let Some(d) = self.deck.as_mut().filter(|d| d.loaded) {
            let rate = d.feeder.source_rate().unwrap_or(1);
            d.feeder.set_looping(c.looping);
            d.feeder
                .set_passage(passage_frames(c.passage, rate), frames(at, rate))?;
        }
        Ok(())
    }

    /// Stop with an error the user can act on; Play tries again from here.
    fn fail(&mut self, error: &PlaybackError) {
        self.position_ms = self.position();
        self.playing = false;
        self.revision += 1;
        self.error = Some(error.info());
        if let Some(d) = &mut self.deck {
            d.shared.set_playing(false);
            d.feeder.unload();
            d.loaded = false;
        }
        if !matches!(error, PlaybackError::Media(_)) {
            self.deck = None;
            self.output.close();
        }
    }

    fn position(&self) -> f64 {
        self.deck
            .as_ref()
            .filter(|d| d.loaded)
            .and_then(|d| {
                let frames = d.shared.position(d.feeder.generation())?;
                Some(d.feeder.seconds(frames) * 1000.0)
            })
            .unwrap_or(self.position_ms)
    }

    /// Keep audio queued and notice what the callback reports. Returns how
    /// long the actor may sleep.
    pub fn tick(&mut self) -> Duration {
        let Some(d) = &mut self.deck else {
            return IDLE_WAIT;
        };
        if d.lost.load(Ordering::Acquire) {
            self.fail(&PlaybackError::DeviceLost);
            return IDLE_WAIT;
        }
        let queued = match d.feeder.fill(FILL_BATCH) {
            Ok(n) => n,
            Err(e) => {
                self.fail(&e.into());
                return IDLE_WAIT;
            }
        };
        let generation = d.feeder.generation();
        let ended = d.shared.has_ended(generation);
        let heard = d.shared.position(generation).is_some();
        if self.playing && ended {
            self.pause();
            self.ended = true;
            self.revision += 1;
        }
        if queued == FILL_BATCH {
            return Duration::ZERO;
        }
        if self.playing {
            // Until the new audio is heard, the ring may still be full of the
            // old: come back as soon as the mixer has thrown that away.
            return if heard { TOP_UP_EVERY } else { START_EVERY };
        }
        if self
            .quiet_since
            .is_some_and(|t| t.elapsed() >= RELEASE_AFTER)
        {
            self.quiet_since = None;
            if let Some(d) = self.deck.as_mut().filter(|d| d.running) {
                d.running = false;
                if self.output.set_running(false).is_err() {
                    self.deck = None;
                    self.output.close();
                }
            }
        }
        IDLE_WAIT
    }

    pub fn state(&self) -> PlaybackState {
        let status = if self.error.is_some() {
            Status::Error
        } else if self.current.is_none() {
            Status::Idle
        } else if self.playing {
            let heard = self
                .deck
                .as_ref()
                .is_some_and(|d| d.shared.position(d.feeder.generation()).is_some());
            if heard {
                Status::Playing
            } else {
                Status::Loading
            }
        } else if self.ended {
            Status::Ended
        } else {
            Status::Paused
        };
        let current = self.current.as_ref();
        PlaybackState {
            revision: self.revision,
            status,
            track: current.and_then(Current::track).map(|t| TrackSummary {
                id: t.id.clone(),
                title: t.title.clone(),
                artist: t.artist.clone(),
            }),
            pair: current.and_then(Current::pair_state),
            position_ms: self.position(),
            duration_ms: current.and_then(|c| c.span().1).map(whole_ms),
            passage: current.and_then(|c| c.passage),
            looping: current.is_some_and(|c| c.looping),
            volume: self.volume,
            band: self.band,
            underruns: self.deck.as_ref().map_or(0, |d| d.shared.underruns()),
            error: self.error.clone(),
        }
    }

    /// Run until every [`Player`] is gone.
    fn serve(mut self, commands: &Receiver<Command>, publish: impl Fn(PlaybackState)) {
        let mut sent = self.state();
        let mut sent_at = Instant::now();
        loop {
            let wait = self.tick();
            let state = self.state();
            let changed = state.revision != sent.revision || state.status != sent.status;
            if changed || (self.playing && sent_at.elapsed() >= UPDATE_EVERY) {
                publish(state.clone());
                sent = state;
                sent_at = Instant::now();
            }
            match commands.recv_timeout(wait) {
                Ok(first) => {
                    let mut batch = vec![first];
                    batch.extend(commands.try_iter());
                    self.apply(batch);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole_ms(ms: f64) -> u64 {
    ms.round() as u64
}

/// A usable passage inside the timeline, or `None` when it is too short.
fn tidy(p: PassageMs, (start, end): (f64, Option<f64>)) -> Option<PassageMs> {
    if !p.start_ms.is_finite() || !p.end_ms.is_finite() {
        return None;
    }
    let end = end.unwrap_or(f64::INFINITY);
    let start_ms = p.start_ms.min(p.end_ms).clamp(start, end);
    let end_ms = p.start_ms.max(p.end_ms).clamp(start, end);
    (end_ms - start_ms >= MIN_PASSAGE_MS).then_some(PassageMs { start_ms, end_ms })
}

fn passage_frames(p: Option<PassageMs>, rate: u32) -> Option<Passage> {
    p.map(|p| Passage {
        start: frames(p.start_ms, rate),
        end: frames(p.end_ms, rate),
    })
}

/// Handle to a running playback actor. The actor stops when it is dropped.
#[derive(Debug)]
pub struct Player {
    commands: Sender<Command>,
    state: Arc<Mutex<PlaybackState>>,
}

impl Player {
    /// Start an actor. `output` is built on the actor's thread, because audio
    /// streams may not move between threads. `publish` receives every state
    /// change, and the position four times a second while playing.
    ///
    /// # Errors
    ///
    /// Fails if the thread cannot be started.
    pub fn spawn<O: Output>(
        output: impl FnOnce() -> O + Send + 'static,
        publish: impl Fn(PlaybackState) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (commands, receiver) = channel();
        let state = Arc::new(Mutex::new(PlaybackState {
            revision: 0,
            status: Status::Idle,
            track: None,
            pair: None,
            position_ms: 0.0,
            duration_ms: None,
            passage: None,
            looping: false,
            volume: 1.0,
            band: Band::Full,
            underruns: 0,
            error: None,
        }));
        let latest = Arc::clone(&state);
        std::thread::Builder::new()
            .name("sonic-playback".into())
            .spawn(move || {
                // Ahead of analysis, which would otherwise take every core. A
                // system that refuses (Linux may) still plays, less safely.
                let _ = set_current_thread_priority(ThreadPriority::Max);
                Actor::new(output()).serve(&receiver, |s| {
                    latest
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone_from(&s);
                    publish(s);
                });
            })?;
        Ok(Self { commands, state })
    }

    /// Queue a command. It is ignored if the actor has died.
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// The last published state.
    pub fn state(&self) -> PlaybackState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
