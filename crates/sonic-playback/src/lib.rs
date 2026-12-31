//! Native playback (SAD Part XI).
//!
//! ```text
//! commands ─► actor thread ─► Feeder ─► lock-free ring ─► Mixer ─► device
//!                 ▲          decode, stereo,             fades, band, volume
//!                 └──────────── atomics: position, end, underruns ◄──┘
//! ```
//!
//! The mixer runs in the audio callback and only touches the ring and atomics.
//! Everything that can block happens on the actor thread.

mod actor;
mod control;
#[cfg(feature = "device")]
mod device;
mod feeder;
mod mixer;
mod monitor;
mod ring;
mod state;

pub use actor::{Actor, Command, Output, Player};
pub use control::{Control, PairOptions};
#[cfg(feature = "device")]
pub use device::DeviceOutput;
pub use feeder::{Feeder, Passage, deck};
pub use mixer::Mixer;
pub use monitor::{Band, CROSSOVERS_HZ};
pub use ring::{BLOCK_FRAMES, Frame, Shared};
pub use state::{
    ErrorInfo, Pair, PairState, PassageMs, PlaybackError, PlaybackState, Side, Status, Track,
    TrackSummary,
};
