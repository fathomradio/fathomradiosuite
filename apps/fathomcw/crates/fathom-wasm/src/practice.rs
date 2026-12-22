//! Learning practice for the browser: lessons, scores and an on-screen key.
//! Text, samples and times only; nothing here reaches a radio, a spot feed
//! or a log.

use fathom_core::{
    course_characters, encode_wav, next_level, practice_audio, practice_text, read_keying,
    score_copy, IambicMode, KeyEdge, Material, Paddle, PaddleKeyer, SendSpeed,
};
use serde_json::json;
use wasm_bindgen::prelude::*;

/// Rate of lesson audio, Hz.
const AUDIO_RATE: u32 = 8_000;

fn material(kind: &str) -> Result<Material, String> {
    Ok(match kind {
        "groups" => Material::Groups,
        "words" => Material::Words,
        "calls" => Material::Calls,
        "exchanges" => Material::Exchanges,
        "message" => Material::Message,
        _ => return Err(format!("unknown lesson kind {kind}")),
    })
}

/// The characters of course level `level`.
#[wasm_bindgen]
#[must_use]
pub fn practice_characters(level: usize) -> String {
    course_characters(level).to_owned()
}

/// Lesson text. The same seed gives the same lesson.
#[wasm_bindgen]
pub fn practice_lesson(
    kind: &str,
    level: usize,
    count: usize,
    seed: u32,
) -> Result<String, String> {
    practice_text(
        material(kind)?,
        course_characters(level),
        count,
        seed.into(),
    )
    .map_err(|err| err.to_string())
}

/// The text as audio at 8000 samples a second.
#[wasm_bindgen]
pub fn practice_samples(
    text: &str,
    char_wpm: f32,
    overall_wpm: f32,
    pitch_hz: f32,
) -> Result<Vec<f32>, String> {
    let speed = SendSpeed::farnsworth(char_wpm, overall_wpm);
    practice_audio(text, speed, pitch_hz, AUDIO_RATE).map_err(|err| err.to_string())
}

/// The text as a mono WAV file.
#[wasm_bindgen]
pub fn practice_wav(
    text: &str,
    char_wpm: f32,
    overall_wpm: f32,
    pitch_hz: f32,
) -> Result<Vec<u8>, String> {
    practice_samples(text, char_wpm, overall_wpm, pitch_hz)
        .map(|audio| encode_wav(AUDIO_RATE, &audio))
}

/// Compare a copy with what was sent. `{accuracy, sent, copied, missed,
/// extra, characters: {K: [sent, copied]}, confused: [[sent, wrote, times]],
/// level}`, where `level` is the course level after this lesson.
#[wasm_bindgen]
pub fn practice_score(sent: &str, written: &str, level: usize) -> Result<String, String> {
    let score = score_copy(sent, written).map_err(|err| err.to_string())?;
    let characters: serde_json::Map<String, serde_json::Value> = score
        .characters
        .iter()
        .map(|(name, c)| (name.clone(), json!([c.sent, c.copied])))
        .collect();
    let confused: Vec<_> = score
        .confused
        .iter()
        .map(|((sent, wrote), times)| json!([sent, wrote, times]))
        .collect();
    Ok(json!({
        "accuracy": score.accuracy(),
        "sent": score.sent,
        "copied": score.copied,
        "missed": score.missed,
        "extra": score.extra,
        "characters": characters,
        "confused": confused,
        "level": next_level(level, &score),
    })
    .to_string())
}

/// Read keying given as `[time in microseconds, 1 down or 0 up, ...]`:
/// `{text, wpm, dahRatio, unevenness}`, or nothing before the first element.
#[wasm_bindgen]
#[must_use]
pub fn practice_keying(edges: &[f64], wpm: f32) -> Option<String> {
    let edges: Vec<KeyEdge> = edges
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[at, down]| (at as u64, down != 0.0))
        .collect();
    let copy = read_keying(&edges, SendSpeed::standard(wpm))?;
    Some(
        json!({
            "text": copy.text,
            "wpm": copy.wpm,
            "dahRatio": copy.dah_ratio,
            "unevenness": copy.unevenness,
        })
        .to_string(),
    )
}

/// An iambic keyer. Times are microseconds, and edges come back as in
/// `practice_keying`.
#[wasm_bindgen]
pub struct PracticePaddles(PaddleKeyer);

#[wasm_bindgen]
impl PracticePaddles {
    #[wasm_bindgen(constructor)]
    pub fn new(wpm: f32, mode_b: bool) -> Self {
        let mode = if mode_b { IambicMode::B } else { IambicMode::A };
        Self(PaddleKeyer::new(SendSpeed::standard(wpm), mode))
    }

    pub fn paddle(&mut self, now_us: f64, dah: bool, down: bool) -> Vec<f64> {
        let paddle = if dah { Paddle::Dah } else { Paddle::Dit };
        flat(self.0.paddle(now_us as u64, paddle, down))
    }

    pub fn advance(&mut self, now_us: f64) -> Vec<f64> {
        flat(self.0.advance(now_us as u64))
    }
}

fn flat(edges: Vec<KeyEdge>) -> Vec<f64> {
    edges
        .into_iter()
        .flat_map(|(at, down)| [at as f64, f64::from(u8::from(down))])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lesson_plays_and_scores() {
        let text = practice_lesson("groups", 4, 12, 7).unwrap();
        assert_eq!(text, practice_lesson("groups", 4, 12, 7).unwrap());
        assert!(text.chars().all(|c| "KRSU ".contains(c)));
        assert_eq!(
            &practice_wav(&text, 20.0, 10.0, 600.0).unwrap()[..4],
            b"RIFF"
        );
        let score: serde_json::Value =
            serde_json::from_str(&practice_score(&text, &text, 4).unwrap()).unwrap();
        assert_eq!(score["accuracy"], 1.0);
        assert_eq!(score["level"], 5);
        let score: serde_json::Value =
            serde_json::from_str(&practice_score("KRS", "KUS", 4).unwrap()).unwrap();
        assert_eq!(score["confused"], json!([["R", "U", 1]]));
        assert_eq!(score["characters"]["K"], json!([1, 1]));
        assert_eq!(score["level"], 4);
        assert!(practice_lesson("songs", 4, 1, 1).is_err());
        assert!(practice_wav("", 20.0, 20.0, 600.0).is_err());
        assert!(practice_wav("K", 0.0, 0.0, 600.0).is_err());
    }

    #[test]
    fn a_squeeze_reads_back_as_text() {
        // 20 WPM: a dit is 60 ms. Dah first, squeezed: dah dit dah is K.
        let mut paddles = PracticePaddles::new(20.0, false);
        let mut edges = paddles.paddle(0.0, true, true);
        edges.extend(paddles.paddle(50_000.0, false, true));
        edges.extend(paddles.advance(400_000.0));
        edges.extend(paddles.paddle(400_000.0, false, false));
        edges.extend(paddles.paddle(400_000.0, true, false));
        edges.extend(paddles.advance(2_000_000.0));
        let copy: serde_json::Value =
            serde_json::from_str(&practice_keying(&edges, 20.0).unwrap()).unwrap();
        assert_eq!(copy["text"], "K");
        assert!((copy["wpm"].as_f64().unwrap() - 20.0).abs() < 0.01);
        assert!(practice_keying(&[], 20.0).is_none());
    }
}
