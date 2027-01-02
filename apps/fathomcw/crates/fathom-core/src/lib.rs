//! Fathom's Morse decoder.
//!
//! The same code runs on a Raspberry Pi, in a desktop shell, and in the
//! browser via WebAssembly. One passband comes back as a spectrum plus an
//! independent decoder on every carrier, each with its own speed.

#![forbid(unsafe_code)]

mod analyze;
mod bench;
mod beneath;
mod blanker;
mod callsign;
mod cancel;
mod dc;
mod decode;
mod detect;
pub mod display;
mod envelope;
mod filtered;
mod generate;
mod ingest;
mod iqbal;
mod key;
mod learn;
mod letters;
mod monitor;
mod morse;
mod practice;
mod quality;
mod send;
mod slices;
mod spot;
mod timing;
mod tune;
mod wav;
mod workers;

pub use analyze::{analyze_audio, analyze_iq, Analysis, AnalyzeOptions, ChannelResult, HeldSpeed};
pub use bench::{bench_cpu, bench_table, BenchRow};
pub use blanker::{BlankerLevel, NoiseBlanker};
pub use callsign::{
    answering, base_call, call_occurrences, extract_sending_calls, full_call, is_callsign,
    is_event_shape, is_one_by_one, is_plausible_callsign,
};
pub use dc::DcBlocker;
pub use decode::{char_accuracy, levenshtein};
pub use filtered::{copy_filtered, FILTER_HZ};
pub use generate::{
    demo_recording, render_audio, render_iq, ExpectedStation, Fist, Station, MIX_PEAK,
};
pub use ingest::{load_offline, Recording, SampleLayout};
pub use iqbal::{balance_recording, IqBalancer, IqImbalance};
pub use key::{read_keying, IambicMode, KeyEdge, KeyedCopy, Paddle, PaddleKeyer};
pub use learn::{
    course_characters, next_level, practice_audio, practice_text, score_copy, CharacterScore,
    LearnError, Material, Score, COURSE, COURSE_TARGET, FIRST_LEVEL, MAX_LESSON_CHARS,
};
pub use monitor::{Monitor, MonitorConfig, MonitorUpdate, SpectrumColumn};
pub use morse::{decode_morse, encode_morse};
pub use practice::{
    normalize_practice, practice_cer, practice_word_accuracy, resample_linear, score_practice,
    PracticeCopy,
};
pub use quality::{ConfirmConfig, CopyLedger, MasterList, QualityUpdate};
pub use send::{SendError, SendEvent, SendSpeed, Sender, MIN_EFFECTIVE_WPM, SEND_WPM_RANGE};
pub use slices::{copy_recording, slice_starts, SliceCopy};
pub use spot::{
    activity_tag, band_name, format_cluster_spot, format_cluster_spot_now, hhmm_from_unix,
    parse_skimmer_spot, spotter_id, ParsedSpot, SkimQuality, Spot,
};
pub use timing::{fingering, Element, Fingering, Lengths, Style};
pub use tune::{
    rig_mode_note, round_spot_khz, BandSource, DialChoice, DialReference, Sideband, Tune,
};
pub use wav::{encode_wav, parse_wav, parse_wav_iq, read_wav, write_wav, WavData, WavError};
pub use workers::Workers;

/// Audio frequency of a display-spectrogram bin center, in hertz.
#[must_use]
pub fn bin_center_hz(bin: usize, bin_hz: f32) -> f32 {
    (bin as f32 + 0.5) * bin_hz
}
