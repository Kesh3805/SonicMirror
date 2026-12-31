use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use serde::Deserialize;

use crate::actor::Command;
use crate::monitor::Band;
use crate::state::{Pair, PassageMs, Track};

/// Transport actions as the interface sends them.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Control {
    Play,
    Pause,
    Toggle,
    Stop,
    Seek {
        position_ms: f64,
    },
    SetPassage {
        passage: Option<PassageMs>,
    },
    SetLooping {
        looping: bool,
    },
    SetVolume {
        volume: f32,
    },
    /// Hear only one frequency band.
    SetBand {
        band: Band,
    },
    /// Hear the other recording of a pair, at the same position.
    Switch,
    /// Say which recording is which in a blind pair.
    Reveal,
}

impl From<Control> for Command {
    fn from(c: Control) -> Self {
        match c {
            Control::Play => Self::Play,
            Control::Pause => Self::Pause,
            Control::Toggle => Self::Toggle,
            Control::Stop => Self::Stop,
            Control::Seek { position_ms } => Self::Seek { position_ms },
            Control::SetPassage { passage } => Self::SetPassage(passage),
            Control::SetLooping { looping } => Self::SetLooping(looping),
            Control::SetVolume { volume } => Self::SetVolume(volume),
            Control::SetBand { band } => Self::SetBand(band),
            Control::Switch => Self::Switch,
            Control::Reveal => Self::Reveal,
        }
    }
}

/// How two tracks are played as one, as the interface sends it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PairOptions {
    pub offset_ms: f64,
    /// Gains that make both equally loud; without them each recording plays at
    /// its own level.
    pub gains_db: Option<[f64; 2]>,
    pub blind: bool,
    /// Start with B. A blind trial always starts with "the first one".
    pub second: bool,
    pub position_ms: f64,
    pub passage: Option<PassageMs>,
    pub looping: bool,
}

impl PairOptions {
    /// The command that plays `a` and `b` this way. A blind trial is given its
    /// hidden order here.
    pub fn load(self, a: Track, b: Track) -> Command {
        // Matching only ever turns a recording down.
        let gains = self
            .gains_db
            .filter(|g| g.iter().all(|db| db.is_finite()))
            .map(|g| g.map(|db| db.min(0.0)));
        Command::LoadPair {
            pair: Pair {
                a,
                b,
                offset_ms: if self.offset_ms.is_finite() {
                    self.offset_ms
                } else {
                    0.0
                },
                gains_db: gains.unwrap_or_default(),
                matched: gains.is_some(),
                blind: self.blind.then(coin),
                revealed: None,
                second: self.second && !self.blind,
            },
            position_ms: self.position_ms,
            passage: self.passage,
            looping: self.looping,
        }
    }
}

/// A fair coin, from the random keys of the standard hasher.
fn coin() -> bool {
    RandomState::new().build_hasher().finish() & 1 == 1
}
