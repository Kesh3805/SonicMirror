//! Core domain model and computational engine for SonicMirror.
//!
//! This crate must not depend on Tauri, React or any platform UI code.

pub mod alignment;
pub mod analysis;
pub mod decomposition;
pub mod difference;
pub mod domain;
pub mod dsp;
pub mod levels;
pub mod media;
pub mod scout;
pub mod similarity;
