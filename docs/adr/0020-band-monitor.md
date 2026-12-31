# ADR-020: Band monitor and playback under load

**Status:** Accepted · **Date:** 2026-12-31

## Context

Hearing only the bass or only the treble helps to judge what two recordings do differently. It
must never leak into a measurement, or be forgotten while it is on. Separately, starting a track
while every core was busy sometimes ran dry for a moment.

## Decision

**A fourth-order Linkwitz-Riley crossover after the mix**, at 150 Hz and 4 kHz, in 64-bit
arithmetic. The low band passes through the upper crossover's all-pass, so the three bands add up
to a flat response. With the full range chosen, samples bypass the filters unchanged. A change of
band is a 5 ms crossfade. Analysis, loudness matching and subtraction never see the filter.

**The band outlives the track**, so a badge stays in the playback strip while one is on, also when
nothing is loaded. `0` returns to the full range.

**The decode thread runs at raised priority, and audio starts on 85 ms instead of 21 ms.** The
thread decodes 85 ms in one go anyway. A system that refuses the priority still plays.

## Measured

Intel i5-1135G7, Windows 11, WASAPI shared output.

`--example latency`, every core analyzing, 60 track starts and 8 s of playback per run:

| Variant | Runs with an underrun |
| --- | --- |
| 21 ms, normal priority | 2 of 3 |
| 85 ms, normal priority | 1 of 9 |
| 21 ms, raised priority | 2 of 8 |
| 85 ms, raised priority | 0 of 8 |

The last two were run in alternation; the first two earlier, on the same machine. Median start
time was the same, about 27 ms.

`--example loopback` switches 80 times between two tones and finds the change in Windows' own
mix: median 68 ms and worst 93 ms idle; median 67 ms and worst 86 ms with every core busy. This
includes the capture stream's buffer. The device's buffer and any wireless link come on top.

## Consequences

- Loudness matching is for the full range; one band of two matched recordings can differ in level.
- A band of a very loud recording can peak slightly higher than the recording did.
