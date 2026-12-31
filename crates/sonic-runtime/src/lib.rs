//! Application runtime for SonicMirror: services that coordinate analysis,
//! persistence and playback, plus the persistent background job scheduler.

pub mod alignment;
pub mod atlas;
pub mod comparison;
pub mod ingest;
pub mod lanes;
pub mod library;
pub mod listening;
pub mod scan;
pub mod texture;

pub use alignment::SignalComparison;
pub use atlas::{AtlasNeighbour, AtlasSnapshot};
pub use comparison::TrackComparison;
pub use ingest::{Activity, Ingest};
pub use lanes::{LanesView, RhythmView, SimilarityMap};
pub use library::{DecompositionView, LibraryService, RuntimeError, SpectrogramView, WaveformView};
pub use listening::{LevelMatch, Stretch};
pub use scan::AUDIO_EXTENSIONS;
pub use texture::TextureSearch;
