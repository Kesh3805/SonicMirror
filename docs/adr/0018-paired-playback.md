# ADR-018: Paired playback and loudness matching

**Status:** Accepted · **Date:** 2026-12-31

## Context

Comparing two recordings by ear needs them at the same position and the same loudness: a louder
version is easily taken for a better one. ADR-016 left the second deck open.

## Decision

**One ring, two recordings.** The decode thread fills every block with the same stretch of both.
The callback mixes them with a 5 ms crossfade that Space moves from one to the other. A seek, a
loop, a pause or an underrun acts on both at once, so they cannot drift apart, and a switch needs
no seek and no buffering. Each recording keeps its own resampler, and an offset between them is
part of the pair, ready for alignment.

A pair lasts as long as both recordings do. Its timeline is the first one's.

**Loudness is matched on what is heard.** Integrated loudness (BS.1770) is measured over the
chosen passage, or the whole shared stretch, on the stereo signal playback produces. Mono is heard
from both sides, 3 LU louder than its one channel measures, and surround is folded down, so
matching native measurements would leave an audible difference. The native value is shown beside
it when a file is not stereo.

**Gains are fixed and never positive.** The louder recording is turned down to the quieter one.
If the true peak of either would still pass −1 dBTP, both go down further. True peak is estimated
by 4× oversampling as in BS.1770-4 Annex 2, and is listed apart from the sample peak.

**A blind trial is kept on the native side.** The order is drawn there, and until it is revealed
the state sent to the interface has no track, level or order in it. The interface also hides the
page's measurements meanwhile.

## Measured

`cargo run --release -p sonic-playback --features device --example latency -- <files>` on an Intel
i5-1135G7 with WASAPI shared output: 120 switches within a pair, 15 a second, gave no underrun,
idle or with every core analyzing. A switch takes effect in the next audio callback; the time
until it leaves the loudspeaker was not measured.

## Alternatives

- **Two rings and two streams**, as issue #2 sketches: both must be primed, seeked and starved
  together, and every one of those is a way to slip.
- **A target such as −14 LUFS**: quiet recordings would need a boost, and with it a limiter.
- **Tab as a second switch key**: it moves focus, and taking it would lock out keyboard users.

## Consequences

- Both files are decoded while a pair is loaded, including the one not heard.
- Levels are measured when a pair is opened and again for each new passage, which takes a moment
  for long recordings.
- Playback is not aligned musically: equal positions are only the same music if both recordings
  start together.

## Revisit when

Alignment (issue #13) provides an offset, or a limiter is added.
