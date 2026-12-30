//! Native playback (SAD Part XI).
//!
//! ```text
//! commands ─► actor thread ─► Feeder ─► lock-free ring ─► Mixer ─► device
//!                 ▲          decode, stereo,             fades, volume
//!                 └──────────── atomics: position, end, underruns ◄──┘
//! ```
//!
//! The mixer runs in the audio callback and only touches the ring and atomics.
//! Everything that can block happens on the actor thread.

mod feeder;
mod mixer;
mod ring;

pub use feeder::{Feeder, Passage, deck};
pub use mixer::Mixer;
pub use ring::{BLOCK_FRAMES, Frame, Shared};
