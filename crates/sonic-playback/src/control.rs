use serde::Deserialize;

use crate::actor::Command;
use crate::state::PassageMs;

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
    Seek { position_ms: f64 },
    SetPassage { passage: Option<PassageMs> },
    SetLooping { looping: bool },
    SetVolume { volume: f32 },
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
        }
    }
}
