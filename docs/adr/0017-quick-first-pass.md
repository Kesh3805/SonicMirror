# ADR-017: Quick first pass and per-lens readiness

**Status:** Accepted · **Date:** 2026-12-31

## Context

Measuring a track in full means decoding all of it. For a library of a thousand tracks that is
many minutes in which nothing can be compared, although how a recording sounds at any moment
can be estimated from a few seconds of it. A single "analyzed" status also hides which questions
a track can already answer.

## Decision

**Every queued track is sampled before any is measured.** The quick pass decodes four windows of
five seconds, centred in four equal parts of the track, and measures only the features behind the
timbre, spectral balance and texture groups. Each window has its own analyzer, so the jump
between two is never heard as flux. Values are the mean over the windows where they are valid.

**A sample never passes for a measurement.**

- It lives in its own table, `track_scouts`, not among analyses, and is deleted in the
  transaction that attaches the full result or when the file changes.
- It stores the windows it heard, and the interface shows them next to the values.
- Its algorithm versions end in `scout/1.0.0`.
- It contains no loudness, dynamics or tempo: those need the whole recording.
- The Atlas, neighbours and comparison use full analyses only.

**Texture search** compares the 17 dimensions without dynamics, with the same normalization
and distance as ADR-010, over full analyses and samples together. Every match says when it rests
on a sample. The normalization is fitted to the tracks heard so far, so distances move while a
library is being analyzed.

**Readiness is per lens.** The catalog gives texture coverage (`none`, `preview`, `full`) and
whether a tempo was found; playback readiness follows from the file. Harmony is reported as not
measured, because no engine version measures it.

A sample is tried once. Tracks under one minute, of unknown length, or that cannot seek are left
to the full pass, which also reports any error.

## Measured

`cargo run --release -p sonic-runtime --example import -- <data-dir> <folder>` on 1,000 synthetic
four-minute files (900 MP3 at 192 kbit/s, 100 FLAC, 5.9 GB), Intel i5-1135G7, SSD, four workers,
empty catalog, two runs:

| Milestone | Time |
|---|---|
| First tracks playable | 0.15–0.24 s |
| All 1,000 listed | 1.2–1.8 s |
| All 1,000 searchable by texture | 43–49 s |
| One search over 999 tracks | 30 ms |

The files had been written shortly before, so the system file cache was probably warm. A cold or
external disk will be slower. Synthetic signals say nothing about how well a sample stands for a
real recording; the tests only show that both passes agree on a steady sound.

## Alternatives

- **A partial analysis run** in the existing tables — every reader would have to remember to
  check for it, and one that forgot would show a sample as the track.
- **One longer excerpt** — hears a single section of the music.
- **Skipping the content hash** in the full pass as well — it is what makes caching and move
  recovery sound.

## Consequences

- A track is decoded twice in part: about 20 seconds of extra decoding per track.
- A track whose sections differ strongly may move in texture search once measured in full.

## Revisit when

A real, licensed corpus allows the error of a sample to be measured, or harmony is added.
