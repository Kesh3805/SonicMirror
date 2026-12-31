# ADR-022: Streams over time and what is read from them

**Status:** Accepted · **Date:** 2026-12-31

## Context

One number per track cannot say where a recording changes, what returns, or how its rhythm goes.
Answering that needs measurements over time, small enough to keep for every track. Rhythm is where
software most often claims too much: a tempo and four beats to the bar are forced on music that has
neither.

## Decision

**Store streams, derive the rest.** Each analyzed track keeps one artifact, `streams`, with one
signed byte per value and compressed with zstd:

- ten times a second: level, spectral tilt, 12 pitch classes, 12 timbre coefficients;
- 43 times a second: onset strength below 150 Hz, up to 4 kHz, and above.

The value −128 means "not measured". Everything else is computed when a page asks for it. The full
similarity matrix is never stored; it is sampled at 256 × 256 at most.

The plan was ten frames a second for everything, about 72 KB for four minutes. At ten frames a
second a beat cannot be placed, so the onsets keep the rate they are measured at. That makes about
93 KB before compression.

**Pitch.** A constant-Q transform from C2 to B6 with three bins per semitone, folded to pitch
classes at the recording's own tuning, which is withheld when its peaks do not agree. Harmonic
change is the movement of the tonal centre (Harte, Sandler and Gasser, 2006). A key is suggested
only when the profiles of Krumhansl and of Temperley name the same one and both correlate by 0.6 or
more, and never for a section under eight seconds.

**Structure.** Novelty follows Foote (2000), over timbre, level and harmony relative to the
recording's own average. A repeat is a stretch of eight seconds or more whose similarity stays at
0.7 on average.

**Rhythm** gets the strongest description that its events support, and no metre is assumed:

1. a *cycle* that keeps its length for at least four rounds, or one the listener marks. Where it
   begins is not claimed. If only the beat repeats, that is what is said;
2. a *pattern* that recurs without a steady length, compared by the scale transform of each band's
   autocorrelation (Holzapfel and Stylianou, 2011);
3. a *gesture*: the ratios of successive waits and the changes of accent;
4. "No stable pulse detected here", which never stops anyone from choosing a passage.

**The arc of a passage** is 32 signed bytes: eight Haar coefficients for each of four trajectories.
It is computed but not used yet; passage search (#10) will need it.

## Consequences

- Tracks measured earlier are queued when their folder is imported again. Until then the page says
  that the lanes will follow.
- Pitch above 2 kHz and below 65 Hz does not count. Overtones do, so a single note also raises its
  fifth and third. Nothing is transcribed.
- A relative or parallel key is easily suggested in place of the one a listener would name.
- The similarity of two patterns orders them but is not a percentage: different metres score up to
  0.99, the same one 0.93 and more.

## Measured

On generated sound only. **No recordings of non-Western music were used**: the metres of seven,
five, three and more beats are synthetic strokes in the groupings of Misra Chapu, Khanda Chapu and
Rupaka. How the lanes do on real performances, with drifting tempo and ornament, is not known.

| Check | Result |
|---|---|
| Cycles of 7, 5 and 3 beats | length within 10 ms |
| Same metre nearest at another speed, 12 metres, 3 speeds | 72 of 72 |
| The same with the bands added together, in an earlier trial | 65 of 72 |
| Strokes placed in time | within 12 ms |
| Tuning, −40 to +45 cents | within 4 cents |
| Streams of a four-minute file | 64 KB |
| Lanes, rhythm or map of a four-minute file | 4 to 14 ms |
| The same for one hour | lanes 0.6 s, the others under 0.1 s |
| Analysis of a four-minute stereo file | 3.2 to 3.3 s, was 2.6 to 3.0 s |

The settings of the pattern measure were chosen with the same twelve metres that it is scored on.
