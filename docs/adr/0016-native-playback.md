# ADR-016: Native playback on cpal in its own crate

**Status:** Accepted · **Date:** 2026-12-30

## Context

The architecture document names Rodio over cpal and a playback module inside
`sonic-runtime`. SonicMirror needs exact passage boundaries, a position taken from the audio
that was actually rendered, and switching between recordings without clicks or leftovers of
the previous one. It also needs to test those properties without an audio device.

## Decision

`sonic-playback` is a separate crate that depends only on `sonic-core`:

- **One actor thread** owns the decoder, the output and the transport state. Commands arrive
  over a channel; a burst is reduced to its last load and seek (latest wins).
- **A lock-free ring** carries 256-frame blocks to the audio callback, each tagged with a
  generation and its position. A load or seek starts a new generation, and the callback drops
  every block of an older one.
- **The callback** does no allocation, locking or I/O. It fades over 5 ms around every
  interruption, holds and fades if the ring runs dry, counts that as an underrun, and
  continues without skipping audio.
- **Seeks** use Symphonia's accurate mode, reset the decoder, decode 8,192 frames of pre-roll
  and drop them, so the first frame heard is the one asked for.
- **cpal is behind the `device` feature**, off by default. The mixer, feeder and actor are
  tested offline on every platform; only the desktop app links an audio backend.

The interface names catalogued track ids; paths are resolved natively. State goes out as one
`playback:state` event, because Tauri event names cannot contain dots, on every change and
four times a second while playing.

## Alternatives

- **Rodio** — less code, but it owns the mixing and buffering that passage accuracy, generation
  tags and underrun handling depend on.
- **The webview's audio element** — would need file access from the interface, and its codecs
  and clock differ from the analysis.
- **A module in `sonic-runtime`** — would tie audio backends to the catalog services and their
  tests.

## Consequences

- We own the real-time code and its tests.
- Tracks are resampled to the device rate for listening; analysis never sees that signal.
- The output follows the system default when it is opened. If it disappears, playback stops
  with an error and the next Play opens the current default.

## Revisit when

Loudness-matched A/B comparison needs a second deck, or exclusive-mode output is wanted.
