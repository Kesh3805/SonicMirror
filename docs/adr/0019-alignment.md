# ADR-019: Alignment evidence and gated subtraction

**Status:** Accepted · **Date:** 2026-12-31

## Context

Subtracting two recordings shows what a remaster changed, but only if they are the same
performance, lined up to a fraction of a sample. Anything else produces a plausible picture of
nothing. The usual check, magnitude-squared coherence, does not catch this: it stays at 1 under
any equalization, equals 1 for a single unsmoothed segment, and a quarter of a sample at 48 kHz
already leaves a residual of −3.8 dB at 20 kHz.

## Decision

**The simplest transform.** One delay, one gain and one polarity. A constant speed difference is
estimated and reported, but corrected only if the user allows it. Nothing else is warped.

**Fitted on half, tested on the other half.** The stretch is cut into one-second blocks. The fit
sees the even ones: a coarse normalized cross-correlation over ±30 s, a local search per block,
medians across blocks, then two refinements from the cross-spectral phase. The odd blocks decide.
A block holds if both recordings have signal, they correlate by at least 0.5, their phase agrees
on one delay, and that delay is within half a sample of the model. At least three odd blocks, and
half of those with signal, must hold.

**Otherwise it is withheld, with a reason:** too short, unrelated, ambiguous (another position
scores within 3 %), drift, or unsteady timing as between two performances. For the last two the
position is still used to start listening from the same phrase, and the page says that it is
approximate.

**The residual exists only where blocks hold.** The page states the coverage literally, such as
"Residual available for 17.0 of 24.0 s". Everything else is hatched, never drawn as "no
difference". The level difference `B − A` uses one fixed scale of ±18 dB for every pair, after the
constant gain is taken out.

Both recordings are compared in mono at the lower of their two sample rates, for at most five
minutes at a time.

## Consequences

- Differences that exist only between left and right are not seen.
- A louder element added in B can lower the correlation of its blocks below 0.5; they are then left
  out rather than shown.
- The thresholds were set on synthetic signals. They have not been tried on a corpus of real
  remasters and live versions; #20 is the place for that.
- Playback uses the delay but does not correct a speed difference.

## Measured

`cargo run --release -p sonic-runtime --example align -- a.wav b.wav` on an Intel i5-1135G7 with
generated 16-bit recordings:

| Pair | Result | Time |
| --- | --- | --- |
| 5 min, delayed by 777 samples, −3.1 dB | all 300 s validated, residual −69.5 dB | 11 s |
| 24 s, delayed, louder, brighter, 6 s replaced | 17 of 24 s validated, residual −17 dB | 0.6 s |
| 24 s, same notes with ±30 ms timing | withheld: unsteady | 0.5 s |

## Alternatives

- **A coherence threshold:** rejected for the reasons above.
- **Dynamic time warping:** makes any two performances look aligned.
