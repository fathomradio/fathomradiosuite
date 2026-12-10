//! Score cached code-practice recordings. The audio is not in git.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use fathom_core::{
    load_offline, resample_linear, score_practice, score_practice_chunked, PracticeCopy,
};
use serde::Deserialize;

#[derive(Clone, Debug)]
pub struct PracticeOptions {
    pub manifest: PathBuf,
    pub cache: PathBuf,
    pub limit_secs: Option<f32>,
    /// Reproduce the browser fallback: resample to 48 kHz and decode 20 second slices.
    pub browser_path: bool,
    /// Slice the file at its own sample rate. `browser_path` uses 20 seconds at 48 kHz.
    pub chunk_secs: Option<f32>,
    pub preview_chars: usize,
}

#[derive(Deserialize)]
struct Manifest {
    files: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    id: String,
    speed_wpm: f32,
    timing: String,
    audio: String,
    text: String,
    audio_sha256: String,
    text_sha256: String,
}

pub fn practice_table(opts: &PracticeOptions) -> Result<String, String> {
    let raw = fs::read_to_string(&opts.manifest).map_err(|err| {
        format!(
            "could not read {} ({err}). Run scripts/fetch-practice.sh first.",
            opts.manifest.display()
        )
    })?;
    let manifest: Manifest =
        serde_json::from_str(&raw).map_err(|err| format!("practice manifest: {err}"))?;
    let mut lines = Vec::new();
    lines
        .push("| File | Speed | Timing | CER | Word accuracy | Heard | Tone | Audio |".to_string());
    lines.push("| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |".to_string());
    for entry in &manifest.files {
        let audio_path = opts.cache.join(&entry.audio);
        let text_path = opts.cache.join(&entry.text);
        if !audio_path.exists() || !text_path.exists() {
            return Err(format!(
                "missing {} or {}. Run scripts/fetch-practice.sh.",
                audio_path.display(),
                text_path.display()
            ));
        }
        check_sha(&audio_path, &entry.audio_sha256)?;
        check_sha(&text_path, &entry.text_sha256)?;
        eprint!("scoring {} ... ", entry.id);
        let bytes = fs::read(&audio_path).map_err(|err| err.to_string())?;
        let recording = load_offline(&bytes, "mp3", 0)?;
        let expected_bytes = fs::read(&text_path).map_err(|err| err.to_string())?;
        let expected: String = expected_bytes.iter().copied().map(char::from).collect();
        let mut samples = recording.samples;
        let mut rate = recording.sample_rate;
        if let Some(limit) = opts.limit_secs {
            let n = ((limit.max(1.0)) * rate as f32).round() as usize;
            if n < samples.len() {
                samples.truncate(n);
            }
        }
        let copy = if opts.browser_path {
            let up = resample_linear(&samples, rate, 48_000);
            rate = 48_000;
            samples = up;
            score_practice_chunked(&samples, rate, &expected, opts.chunk_secs.unwrap_or(90.0))
        } else if let Some(chunk) = opts.chunk_secs {
            score_practice_chunked(&samples, rate, &expected, chunk)
        } else {
            score_practice(&samples, rate, &expected)
        };
        let audio_secs = samples.len() as f32 / rate as f32;
        eprintln!(
            "cer {:.0}% words {:.0}%",
            copy.cer * 100.0,
            copy.word_accuracy * 100.0
        );
        if opts.preview_chars > 0 {
            let got = fathom_core::normalize_practice(&copy.text);
            let want = fathom_core::normalize_practice(&expected);
            let n = opts.preview_chars;
            eprintln!("  got: {}", clip(&got, n));
            eprintln!("  exp: {}", clip(&want, n));
        }
        lines.push(format_row(entry, &copy, audio_secs, rate));
    }
    Ok(lines.join("\n") + "\n")
}

fn format_row(entry: &Entry, copy: &PracticeCopy, audio_secs: f32, rate: u32) -> String {
    format!(
        "| {} | {:.1} | {} | {:.0}% | {:.0}% | {:.0} WPM | {:.0} Hz | {:.0} s @ {rate} Hz |",
        entry.id,
        entry.speed_wpm,
        entry.timing,
        copy.cer * 100.0,
        copy.word_accuracy * 100.0,
        copy.wpm,
        copy.frequency_hz,
        audio_secs,
    )
}

fn clip(text: &str, n: usize) -> String {
    let end = text.chars().take(n).collect::<String>();
    if text.chars().count() > n {
        format!("{end}…")
    } else {
        end
    }
}

fn check_sha(path: &Path, expect: &str) -> Result<(), String> {
    if expect.is_empty() || expect == "pending" {
        return Ok(());
    }
    let output = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|err| format!("sha256sum: {err}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let got = stdout.split_whitespace().next().unwrap_or("");
    if !got.eq_ignore_ascii_case(expect) {
        return Err(format!(
            "{} checksum {got} does not match {expect}",
            path.display()
        ));
    }
    Ok(())
}
