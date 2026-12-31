# ADR-021: Hearing models and derived separation

**Status:** Accepted · **Date:** 2026-12-31

## Context

Loudness in LUFS and spectral averages say little about how harsh, rough or percussive a recording
is. Models of hearing do, but they need the sound pressure at the ear, which a file does not hold.
Splitting a recording into held and struck sound is useful too, but looks like stem separation,
which it is not.

## Decision

**State the assumption with the value.** Loudness (sone), sharpness (acum) and roughness (asper)
assume that a full-scale sine reaches 100 dB SPL in a free field from the front. A feature now
carries its `conditions`; the interface shows them with the number.

**Loudness** follows Zwicker's stationary method (ISO 532-1), applied to frames of about 0.2 s. We
report the value exceeded during 5 % of the recording and the average over 24 Bark regions.
**Sharpness** follows DIN 45692, **roughness** Daniel and Weber on a mono mix, on every second
frame. The constants were taken from MoSQITo (Apache-2.0), not from the text of the standards.

**Separation** is median filtering of the spectrogram (Fitzgerald), with a margin so that what is
clearly neither goes to a residual. The three parts add up to the mono signal, and their shares of
the energy to 1. They are always called derived estimates. The split waveforms and spectrograms
are computed when asked for and not stored.

**Contrast** is the distance between the strongest and weakest parts of seven octave bands, in dB.

**No silent zeros.** Digital silence, a recording too short to separate, a band without energy and
sound below the hearing threshold are each unavailable, with their own reason.

**Old measurements stay.** Tracks measured by an earlier version are queued when their folder is
imported again and keep what they have until then.

## Consequences

- The hearing values compare recordings at the same volume setting. They do not say how loud a
  recording is in a particular room, and they are not certified measurements.
- Separation, contrast and roughness see nothing above 11 kHz. Loudness, sharpness and true peak are
  measured at the file's own sample rate.
- Vibrato and fast glides count partly as residual; the attack of a held note counts as percussive.

## Measured

| Check | Reference | Result |
|---|---|---|
| ISO 532-1 worked example, from band levels | 83.296 sone | within 0.05 |
| 250 Hz tone, 80 dB | 14.655 sone | 14.71 |
| 1 kHz tone, 60 dB | 4.019 sone | 4.10 |
| 4 kHz tone, 40 dB | 1.549 sone | 1.594 |
| DIN 45692 narrow-band noise, five frequencies | table | within 5 % or 0.05 acum |
| Roughness of a fully modulated 1 kHz tone | 1 asper | within 17 % |

The pink-noise example of ISO 532-1 (10.498 sone) was **not** reproduced. Equal band levels give
12.35 to 12.6 sone, and we do not have the spectrum of the reference recording to tell why.

Analysis of a generated four-minute stereo file takes 2.6 to 3.0 s, up from 1.1 to 1.6 s.
Separating it on request takes 1.1 s.
