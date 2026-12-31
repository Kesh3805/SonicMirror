//! Digital signal processing primitives.
//!
//! All functions operate on mono `f32` PCM in the nominal range `[-1.0, 1.0]`
//! and return explicit unavailable states instead of NaN or infinity.

pub mod arc;
pub mod contrast;
pub mod fold;
pub mod hpss;
pub mod kweighting;
pub mod level;
pub mod loudness;
pub mod mfcc;
pub mod resample;
pub mod rhythm;
pub mod roughness;
pub mod spectral;
pub mod spectrogram;
pub mod streams;
pub mod structure;
pub mod synth;
pub mod tempo;
pub mod tonal;
pub mod truepeak;
pub mod waveform;
pub mod window;
pub mod zwicker;
