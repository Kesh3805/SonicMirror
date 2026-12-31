# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- A new interface, Prism: black and white, with colour reserved for sound. Every track is drawn
  from its own spectrogram as a disc that is played, turned and compared directly. The library
  shows discs or a list and can be ordered by brightness and loudness.
- Hearing measurements: loudness in sone, sharpness, roughness and loudness by pitch region, each
  shown with the playback level it assumes. Also true peak, spectral contrast by octave, and the
  harmonic, percussive and residual shares of the energy.
- The Observatory can show the waveform and spectrogram of the harmonic, percussive or residual
  part, labelled as derived estimates. See ADR-021. Tracks analyzed by an earlier build are
  measured again when their folder is imported again. Catalog schema version 7.
- Folder import: choose a folder and its audio files are listed and playable within moments,
  while analysis continues in the background. Progress can be paused, resumed or cancelled,
  survives closing the app, and picks up where it stopped after a crash. Unreadable files are
  named, failed tracks say why and can be tried again, and importing the same folder again
  finds new, changed and deleted files. See ADR-007. Catalog schema version 4.
- A/B listening in Compare: both recordings play on one timeline and Space switches between
  them in place, without a gap or click. Loudness is matched by turning the louder one down by
  a fixed gain, measured per BS.1770 over the passage on the stereo signal you actually hear,
  and lowered further if a true peak would pass −1 dBTP. Sample peak, true peak and the
  loudness of the file's own channels are listed separately. A blind trial hides which
  recording is which, from the interface too, until you have chosen. See ADR-018.
- Align and subtract in Compare: lines up two versions of a recording by one delay, gain and
  polarity, tests the fit on seconds it was not fitted to, and shows the evidence. Where it
  holds, the level difference and the subtraction residual are drawn over time and frequency,
  with their coverage stated; two different performances are refused with a reason. A constant
  speed difference is corrected only when allowed. See ADR-019.
- Band monitor: hear only what lies below 150 Hz, between 150 Hz and 4 kHz, or above 4 kHz. It
  changes what you hear and nothing that is measured. A badge stays up until you return to the
  full range, which `0` does and which leaves the sound untouched.
- Playback no longer drops out when a track is started while every core is busy.
- Quick first pass: every imported track is sampled in four short excerpts before any is
  analyzed in full, so a new library can be searched by texture early. The Observatory names
  the excerpts, keeps the values apart from full measurements, lists tracks with similar
  texture, and shows what each track can answer yet: playback, texture, pulse and harmony.
  See ADR-017. Catalog schema version 6.
- Moved and renamed files are recognized by their content once analyzed, and keep their
  collections. Catalog schema version 5.
- Albums and Artists views, grouped only from the tags in your files, with tracks in disc and
  track order. Tracks without the tag are counted, not guessed at. Tracks imported by an
  earlier build show album artist and order after their folder is imported again.
- Native playback: play a track from the Library, Observatory, Atlas inspector or Compare.
  In the Observatory, click the waveform or spectrogram to play from that point, or drag
  across the waveform to loop a passage (Enter, `[` and `]` from the keyboard). The Atlas
  inspector has the same waveform. The strip has play/pause (Space), stop, seek, loop, volume
  and mute, and says when a file is still opening. Playback runs on its own native
  thread and decodes all seven supported codecs with sample-accurate seeks; starts, stops
  and switches are faded so they do not click. Losing the output device stops with a message, and Play
  continues on the current one. See ADR-016.
- Sonic Atlas: a deterministic PCA map of 19 measured dimensions (MFCC 1–12, spectral
  balance, texture and dynamics) with robust median/IQR normalization and equal group
  weights. Nearest neighbours are exact and measured in the original space, shown with
  three-significant-digit distances and the group that drives each difference. Tracks that
  cannot be placed are listed with the missing measurement. Colour by centroid, loudness,
  tempo or flatness with measured endpoints and unknown counts, plus a track-list view.
- Atlas filters and region selection: filter by title or artist and by unit-labelled
  ranges of centroid, loudness, tempo and flatness. Filters only hide points, never refit
  the map, and say how many tracks a missing measurement hides. Drag a rectangle in
  Select region mode or Ctrl+click to build a multi-track selection; selections hidden by
  a filter are dropped with a notice.
- Saved Atlas snapshots: the map is stored on first use with each point tied to the
  analysis it came from, and coordinates only change on Refresh map. Imports, deletions,
  reanalysis or an engine change mark the map stale with a banner that says what changed;
  reanalyzed and new tracks are left off the old map instead of being placed from other
  measurements. Catalog schema version 2.
- Track comparison: choose two recordings and see every measurement side by side with
  B − A in its own unit (loudness differences in LU), unavailable values with their
  reason, MFCC coefficients in full, and the original-space distance with each feature
  group's share. No difference is shown across algorithm versions, and no distance across
  feature schemas. Open it from the Observatory, the Atlas inspector, or a two-track
  Atlas selection.
- Collections: create, rename and delete named collections, add tracks from a searchable
  multi-select picker, and remove them one at a time. Save an Atlas selection as a
  collection, or add a track from the Observatory. Collections hold membership only:
  deleting one, or removing a track from it, never touches the track or its file. Names
  are 1–100 characters. Catalog schema version 3.
- Codec fixtures generated from a synthetic signal (WAV, AIFF, FLAC, ALAC, MP3, Vorbis,
  AAC) with integration tests; lossless codecs are verified bit-exact.
- Spectrograms: 256 linear bands with bounded memory for any track length, stored as a
  versioned artifact in dB re a full-scale sine, shown as an Observatory lane on the shared
  time axis with a fixed −80…0 dB colour ruler and a cell readout.
- MFCC timbre summaries (13 coefficients, 40 mel bands; mean and spread per track), shown as
  coefficient tables in the Observatory's technical details. Feature schema `features/0.3.0`.
- Interface redesign from a 652-site research survey (`docs/design/REDESIGN_BRIEF.md`):
  neutral surface and rule tokens, an oxide accent reserved for playhead, selection and
  primary action, lightness-ordered data ramps, square geometry, a serif/sans/mono role
  system with tabular numerals and thin-space units, and WCAG contrast tests for both themes.
- Track Observatory as an instrument: mono file-fact kicker, display title, a headline
  sentence built only from valid measurements, a provenance chain, the waveform as a
  labelled lane with a crosshair readout, hero measurements per group with a neutral
  loudness reference scale, and inline method disclosure.
- Dense Library table, an Overview of collection counts and recent additions, typographic
  empty states, a Settings page with appearance and reduce-motion preferences, and an honest
  playback strip with no dead controls.
- Product requirements document and product design specification.
- Cargo workspace with `sonic-core`, `sonic-catalog` and `sonic-runtime` crates.
- Versioned acoustic feature result contract with explicit unavailable and failed states.
- Deterministic synthetic signal generators for tests and benchmarks.
- RMS level, sample peak and crest factor measurements.
- Streaming spectral analyzer: centroid, bandwidth, rolloff, flatness and flux with a periodic Hann window.
- Architecture decision records for the core architecture.
- Design tokens, locally bundled fonts and light/dark themes.
- Desktop application shell with Overview, Library, Atlas and Settings routes.
- Tauri 2 desktop shell with minimal capabilities and a strict content security policy.
- Continuous integration for Rust and the frontend.
- Streaming Symphonia decoder with structured, path-free media errors.
- Sanitized tag metadata via Lofty.
- Mono downmix and streaming FFT resampling to the 22,050 Hz analysis rate.
- Multiresolution waveform envelope with a versioned little-endian format.
- Single-pass analysis pipeline with cancellation.
- BLAKE3 content digests and length-prefixed analysis cache keys.
- SQLite catalog with migrations, tracks, analysis runs, features and artifacts;
  the schema itself rejects stored values on unavailable features.
- Library service and Tauri commands: import through the native file dialog,
  list tracks, read features and waveform data.
- BS.1770-4 K-weighting with rate-independent coefficients matching the
  published 48 kHz values.
- Integrated loudness (LUFS) with absolute and relative gating, and EBU Tech
  3342 loudness range (LU); 5.0/5.1 surround weighting with LFE excluded.
- Onset strength envelope and autocorrelation tempo estimation with
  confidence; tempo is withheld with a reason when the pulse is unclear.
- Library tracks table with import flow and the Track Observatory screen with a
  real-sample waveform and explained measurements.
