//! Score a decoded practice tape against its published text.
//!
//! The practice answer files mix ordinary punctuation with a few control bytes that
//! the keyer sends as prosigns. `=` and 0x89 are BT, `<` and 0x83 are AR.
//! Morse has no case, so the comparison is uppercase.

use crate::analyze::{analyze_audio, AnalyzeOptions, ChannelResult};
use crate::decode::levenshtein;

#[derive(Clone, Debug)]
pub struct PracticeCopy {
    pub text: String,
    pub wpm: f32,
    pub frequency_hz: f32,
    pub cer: f32,
    pub word_accuracy: f32,
}

/// Decode one real carrier and score it against `expected`.
///
/// The carrier nearest 750 Hz wins when it has any text. That is the sidetone
/// the practice files are published with. Any other tone is a harmonic or a click.
#[must_use]
pub fn score_practice(samples: &[f32], sample_rate: u32, expected: &str) -> PracticeCopy {
    let channel = decode_practice_channel(samples, sample_rate);
    let text = channel
        .as_ref()
        .map(|ch| ch.text.clone())
        .unwrap_or_default();
    let wpm = channel.as_ref().map(|ch| ch.wpm).unwrap_or(0.0);
    let frequency_hz = channel.as_ref().map(|ch| ch.frequency_hz).unwrap_or(0.0);
    let want = normalize_practice(expected);
    let got = normalize_practice(&text);
    PracticeCopy {
        text,
        wpm,
        frequency_hz,
        cer: practice_cer(&got, &want),
        word_accuracy: practice_word_accuracy(&got, &want),
    }
}

fn pick_practice_channel(channels: &[ChannelResult]) -> Option<&ChannelResult> {
    let letters = |ch: &ChannelResult| {
        ch.text
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .count()
    };
    let mut near: Vec<&ChannelResult> = channels
        .iter()
        .filter(|ch| (ch.frequency_hz - 750.0).abs() < 160.0 && letters(ch) > 0)
        .collect();
    if near.is_empty() {
        return channels.iter().max_by_key(|ch| letters(ch));
    }
    near.sort_by(|a, b| {
        let da = (a.frequency_hz - 750.0).abs();
        let db = (b.frequency_hz - 750.0).abs();
        da.total_cmp(&db)
    });
    // A key-click sideband can invent extra letters. Stay on the tone closest
    // to 750 Hz unless that carrier copied almost nothing.
    let closest = near[0];
    let most = near.iter().map(|ch| letters(ch)).max().unwrap_or(0);
    if letters(closest) * 3 >= most {
        Some(closest)
    } else {
        near.into_iter().max_by_key(|ch| letters(ch))
    }
}

/// Character error rate on letters, digits, and the punctuation a practice
/// tape actually sends. Spaces are a word-accuracy question, not a character one.
#[must_use]
pub fn practice_cer(decoded: &str, expected: &str) -> f32 {
    let got = practice_chars(decoded);
    let want = practice_chars(expected);
    if want.is_empty() {
        return if got.is_empty() { 0.0 } else { 1.0 };
    }
    let dist = levenshtein(&got, &want);
    (dist as f32 / want.len() as f32).min(1.0)
}

/// `1.0` when the word sequence matches. Inserted and missing words both count.
#[must_use]
pub fn practice_word_accuracy(decoded: &str, expected: &str) -> f32 {
    let got = practice_words(decoded);
    let want = practice_words(expected);
    if want.is_empty() {
        return if got.is_empty() { 1.0 } else { 0.0 };
    }
    let dist = word_distance(&got, &want);
    (1.0 - dist as f32 / want.len() as f32).max(0.0)
}

/// Uppercase, map the answer files' prosign bytes onto the characters the decoder emits.
#[must_use]
pub fn normalize_practice(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let mapped = match ch {
            // BT, the pause between the header and the text.
            '=' | '\u{89}' => '=',
            // AR, end of message. The keyer file writes `<` or a control byte.
            '<' | '+' | '\u{82}' | '\u{83}' => '+',
            c if c.is_ascii_alphanumeric() || matches!(c, '.' | ',' | '?' | '/' | '-') => {
                c.to_ascii_uppercase()
            }
            _ => ' ',
        };
        out.push(mapped);
    }
    let mut collapsed = String::with_capacity(out.len());
    let mut space = true;
    for ch in out.chars() {
        if ch == ' ' {
            if !space {
                collapsed.push(' ');
                space = true;
            }
        } else {
            // The answer file glues the AR prosign to the period. The decoder
            // sends it as its own character, so it is its own word.
            if matches!(ch, '+' | '=') && !collapsed.is_empty() && !space {
                collapsed.push(' ');
            }
            collapsed.push(ch);
            space = false;
        }
    }
    collapsed.trim().to_string()
}

fn practice_chars(text: &str) -> String {
    normalize_practice(text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn practice_words(text: &str) -> Vec<String> {
    normalize_practice(text)
        .split_whitespace()
        .map(|word| word.to_string())
        .collect()
}

fn word_distance(a: &[String], b: &[String]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, left) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            let cost = if left == right { 0 } else { 1 };
            cur[j + 1] = (cur[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Linear resample used to reproduce the browser's AudioContext rate.
#[must_use]
pub fn resample_linear(input: &[f32], from_hz: u32, to_hz: u32) -> Vec<f32> {
    if from_hz == 0 || to_hz == 0 || from_hz == to_hz || input.is_empty() {
        return input.to_vec();
    }
    let n = ((input.len() as f64) * f64::from(to_hz) / f64::from(from_hz))
        .round()
        .max(1.0) as usize;
    let mut out = vec![0.0; n];
    for (i, sample) in out.iter_mut().enumerate() {
        let src = i as f64 * f64::from(from_hz) / f64::from(to_hz);
        let j = src.floor() as usize;
        let t = (src - j as f64) as f32;
        let a = input.get(j).copied().unwrap_or(0.0);
        let b = input.get(j + 1).copied().unwrap_or(a);
        *sample = a + (b - a) * t;
    }
    out
}

/// Same slices the offline worker uses. Each slice overlaps the next by a
/// few seconds, and only the characters away from the cut are kept, so a
/// word that straddles the boundary is not torn in half.
#[must_use]
pub fn score_practice_chunked(
    samples: &[f32],
    sample_rate: u32,
    expected: &str,
    chunk_secs: f32,
) -> PracticeCopy {
    let chunk_secs = chunk_secs.max(2.0);
    let overlap = (4.0f32).min(chunk_secs * 0.25);
    let step_secs = (chunk_secs - overlap).max(1.0);
    let chunk = (chunk_secs * sample_rate as f32).round().max(1.0) as usize;
    let step = (step_secs * sample_rate as f32).round().max(1.0) as usize;
    let mut text = String::new();
    let mut wpm = 0.0f32;
    let mut frequency_hz = 0.0f32;
    let mut frame = 0usize;
    while frame < samples.len() {
        let end = (frame + chunk).min(samples.len());
        let duration = (end - frame) as f32 / sample_rate as f32;
        let first = frame == 0;
        let last = end == samples.len();
        let keep_from = if first { 0.0 } else { overlap * 0.5 };
        let keep_to = if last {
            duration + 1.0
        } else {
            duration - overlap * 0.5
        };
        if let Some(channel) = decode_practice_channel(&samples[frame..end], sample_rate) {
            let mut piece = String::new();
            for timed in &channel.chars {
                if timed.time_sec >= keep_from && timed.time_sec < keep_to {
                    piece.push(timed.ch);
                }
            }
            if !text.is_empty()
                && !piece.is_empty()
                && !text.ends_with(' ')
                && !piece.starts_with(' ')
            {
                text.push(' ');
            }
            text.push_str(&piece);
            if channel.wpm > 0.0 {
                wpm = channel.wpm;
            }
            frequency_hz = channel.frequency_hz;
        }
        if last {
            break;
        }
        let next = frame + step;
        if next <= frame {
            break;
        }
        frame = next;
    }
    let want = normalize_practice(expected);
    let got = normalize_practice(&text);
    PracticeCopy {
        text,
        wpm,
        frequency_hz,
        cer: practice_cer(&got, &want),
        word_accuracy: practice_word_accuracy(&got, &want),
    }
}

fn decode_practice_channel(samples: &[f32], sample_rate: u32) -> Option<ChannelResult> {
    let opts = AnalyzeOptions {
        time_utc: Some("0000".into()),
        dial_khz: 0.0,
        max_channels: 6,
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(samples, sample_rate, &opts);
    pick_practice_channel(&analysis.channels).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prosigns_and_case_normalize() {
        let raw = "\u{89}  Now 5 WPM  \u{89}\r\nThe letter K.\u{83}";
        assert_eq!(normalize_practice(raw), "= NOW 5 WPM = THE LETTER K. +");
    }

    #[test]
    fn word_accuracy_counts_a_split_word() {
        let cer = practice_cer("T H E LETTER", "THE LETTER");
        assert!(cer < 0.01, "{cer}");
        let words = practice_word_accuracy("T H E LETTER", "THE LETTER");
        assert!(words < 0.5, "{words}");
    }
}
