// Presentation metadata for measured features: labels, groups and short,
// honest explanations (PRD OBS-006). Explanations state limitations rather
// than overclaiming what a number means.

import { PITCH_CLASSES } from "../../lib/pitch";

export type FeatureGroup = "Levels" | "Hearing" | "Spectrum" | "Harmony" | "Rhythm" | "Technical";

export type FeatureFormat =
  | "decibels"
  | "frequency"
  | "ratio"
  | "share"
  | "perceived"
  | "seconds"
  | "count"
  | "bpm"
  | "cents"
  | "sampleRate"
  | "vector";

export interface FeatureInfo {
  label: string;
  group: FeatureGroup;
  format: FeatureFormat;
  explanation: string;
  /** What each value of a vector stands for. Numbered c0, c1, … without it. */
  components?: string[];
  /** What a vector is counted in; coefficients without it. */
  counted?: string;
  /** The group's single hero value. Technical has none. */
  hero?: true;
}

/** Said of every value that depends on how loud the recording is played. */
const ASSUMED_LEVEL =
  "A file does not say how loud it is played, so a full-scale sine is assumed to reach 100 dB SPL.";

export const FEATURE_CATALOG: Record<string, FeatureInfo> = {
  integrated_loudness: {
    label: "Integrated loudness",
    group: "Levels",
    format: "decibels",
    hero: true,
    explanation:
      "Programme loudness over the whole recording per ITU-R BS.1770: frequency-weighted to approximate hearing, with quiet passages gated out. Streaming services normalize around −14 LUFS.",
  },
  loudness_range: {
    label: "Loudness range",
    group: "Levels",
    format: "decibels",
    explanation:
      "How much loudness varies over the recording (EBU Tech 3342): the spread between quieter and louder sections, ignoring brief extremes.",
  },
  rms_dbfs: {
    label: "RMS level",
    group: "Levels",
    format: "decibels",
    explanation:
      "Average signal power across all channels, relative to digital full scale. It is not perceived loudness: it ignores frequency weighting.",
  },
  sample_peak_dbfs: {
    label: "Sample peak",
    group: "Levels",
    format: "decibels",
    explanation:
      "The largest absolute sample value on any channel. True peaks between samples can be slightly higher.",
  },
  true_peak_dbtp: {
    label: "True peak",
    group: "Levels",
    format: "decibels",
    explanation:
      "The highest level the waveform reaches between its samples too, estimated by 4× oversampling. Above 0 dBTP a converter or an encoder may clip.",
  },
  crest_factor_db: {
    label: "Crest factor",
    group: "Levels",
    format: "decibels",
    explanation:
      "Peak minus RMS. Higher values suggest more dynamic, transient material; heavily compressed masters tend to be lower.",
  },
  loudness_n5: {
    label: "Loudness, loudest moments",
    group: "Hearing",
    format: "perceived",
    hero: true,
    explanation:
      `Loudness on a scale where twice the number sounds twice as loud, exceeded during 5% of the recording. ${ASSUMED_LEVEL} Zwicker's stationary method (ISO 532-1), applied to frames of about 0.2 s; it is not a certified measurement.`,
  },
  sharpness_mean: {
    label: "Sharpness",
    group: "Hearing",
    format: "perceived",
    explanation:
      `How much of the loudness lies high up, averaged over the audible moments (DIN 45692). A narrow noise at 1 kHz has 1 acum; hissing sounds have more. ${ASSUMED_LEVEL}`,
  },
  roughness_mean: {
    label: "Roughness",
    group: "Hearing",
    format: "perceived",
    explanation:
      `How strongly the sound flutters 20 to 300 times a second, as distortion and closely spaced notes do (Daniel and Weber). A fully modulated 1 kHz tone has 1 asper. Measured on a mono mix, on every second stretch of 0.2 s. ${ASSUMED_LEVEL}`,
  },
  specific_loudness_mean: {
    label: "Loudness by pitch region",
    group: "Hearing",
    format: "vector",
    counted: "Bark regions",
    components: Array.from({ length: 24 }, (_, z) => `${z}–${z + 1} Bark`),
    explanation:
      `Where along the inner ear the loudness arises, low to high, averaged over the recording. One Bark is the width of one region the ear hears as a unit. ${ASSUMED_LEVEL}`,
  },
  spectral_centroid_mean: {
    label: "Spectral centroid",
    group: "Spectrum",
    format: "frequency",
    hero: true,
    explanation:
      "The spectrum's centre of mass, averaged over time. Often read as brightness, but it is a measurement of energy balance, not a perception.",
  },
  spectral_centroid_std: {
    label: "Centroid variation",
    group: "Spectrum",
    format: "frequency",
    explanation: "How much the spectral centroid moves over the course of the recording.",
  },
  spectral_bandwidth_mean: {
    label: "Spectral bandwidth",
    group: "Spectrum",
    format: "frequency",
    explanation: "How widely energy spreads around the centroid.",
  },
  spectral_rolloff_mean: {
    label: "Spectral rolloff",
    group: "Spectrum",
    format: "frequency",
    explanation: "The frequency below which 85% of spectral energy lies, averaged over time.",
  },
  spectral_flatness_mean: {
    label: "Spectral flatness",
    group: "Spectrum",
    format: "ratio",
    explanation:
      "Near 0 for tonal sounds with distinct pitches, near 1 for noise-like sounds with evenly spread energy.",
  },
  spectral_flux_mean: {
    label: "Spectral flux",
    group: "Spectrum",
    format: "ratio",
    explanation:
      "How much the spectrum's shape changes from one analysis frame to the next, on a 0–1.41 scale.",
  },
  spectral_contrast_mean: {
    label: "Spectral contrast",
    group: "Spectrum",
    format: "vector",
    counted: "octave bands",
    components: [
      "Below 200 Hz",
      "200–400 Hz",
      "400–800 Hz",
      "0.8–1.6 kHz",
      "1.6–3.2 kHz",
      "3.2–6.4 kHz",
      "6.4–11 kHz",
    ],
    explanation:
      "How far the strongest parts of each octave stand above the weakest, in dB. Large where single tones stand out, small for noise and dense textures.",
  },
  harmonic_energy_ratio: {
    label: "Harmonic share",
    group: "Spectrum",
    format: "share",
    explanation:
      "The share of energy that stays at one pitch over time. Derived by median filtering, below 11 kHz: an estimate, not a stem of the recording.",
  },
  percussive_energy_ratio: {
    label: "Percussive share",
    group: "Spectrum",
    format: "share",
    explanation:
      "The share of energy in short sounds that cover many pitches at once. Derived by median filtering, below 11 kHz: an estimate, not a stem of the recording.",
  },
  residual_energy_ratio: {
    label: "Residual share",
    group: "Spectrum",
    format: "share",
    explanation:
      "The share of energy that is clearly neither held nor struck, such as noise. The three shares add up to 100%.",
  },
  mfcc_mean: {
    label: "MFCC mean",
    group: "Spectrum",
    format: "vector",
    explanation:
      "Thirteen mel-frequency cepstral coefficients averaged over the recording: a compact description of the spectral envelope (broad timbre). Individual coefficients have no direct perceptual meaning; they are useful for comparing tracks.",
  },
  mfcc_std: {
    label: "MFCC spread",
    group: "Spectrum",
    format: "vector",
    explanation:
      "How much each MFCC coefficient varies over the recording. Higher spread means the timbre changes more over time.",
  },
  chroma_mean: {
    label: "Pitch classes",
    group: "Harmony",
    format: "vector",
    components: PITCH_CLASSES,
    counted: "pitch classes",
    explanation:
      "How strongly each of the twelve pitch classes sounds on average, whatever its octave. Overtones count too, so a single note also raises its fifth and third.",
  },
  tuning_offset: {
    label: "Tuning",
    group: "Harmony",
    format: "cents",
    explanation:
      "How far the notes lie from concert pitch, A at 440 Hz, in hundredths of a semitone. It is found within half a semitone only: a recording tuned exactly a semitone lower reads as zero.",
  },
  tempo_bpm: {
    label: "Tempo",
    group: "Rhythm",
    format: "bpm",
    hero: true,
    explanation:
      "The dominant pulse, estimated from how regularly note onsets recur. Music with changing or ambiguous rhythm has no single correct tempo, and half or double time can be equally valid.",
  },
  duration: {
    label: "Duration",
    group: "Technical",
    format: "seconds",
    explanation: "Length of the decoded audio.",
  },
  sample_rate: {
    label: "Sample rate",
    group: "Technical",
    format: "sampleRate",
    explanation: "Samples per second in the source file.",
  },
  channel_count: {
    label: "Channels",
    group: "Technical",
    format: "count",
    explanation: "Number of audio channels in the source file.",
  },
};

export const GROUP_ORDER: FeatureGroup[] = ["Levels", "Hearing", "Spectrum", "Harmony", "Rhythm", "Technical"];

/** Human-readable reasons for diagnostic codes. */
export const UNAVAILABLE_REASONS: Record<string, string> = {
  digital_silence: "The recording is digitally silent.",
  no_common_tuning: "Its notes do not agree on one tuning.",
  empty_signal: "No samples were decoded.",
  signal_shorter_than_frame: "The recording is too short to analyze.",
  single_frame: "Too short to measure change over time.",
  non_finite_value: "The calculation did not produce a valid number.",
  signal_shorter_than_separation_window: "Too short to separate (under 0.8 s).",
  band_without_energy: "At least one octave holds no sound, so it has no contrast.",
  below_hearing_threshold: "Too quiet to be heard at the assumed playback level.",
  below_absolute_gate: "Too quiet to measure loudness (below −70 LUFS).",
  signal_shorter_than_block: "Too short to measure loudness (under 0.4 s).",
  signal_shorter_than_short_term_window: "Too short to measure loudness range (under 3 s).",
  insufficient_short_term_blocks: "Too little audible material to measure loudness range.",
  unsupported_channel_layout: "Loudness is not measured for this channel layout.",
  sample_rate_too_low: "The sample rate is too low for loudness measurement.",
  signal_too_short_for_tempo: "Too short to estimate tempo (under 8 s).",
  no_rhythmic_onsets: "No rhythmic onsets were detected.",
  low_confidence: "No steady pulse was found with enough confidence.",
};
