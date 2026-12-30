// SPDX-License-Identifier: GPL-2.0-or-later

//! The radio models an installed Hamlib supports, read from `rigctld -l`,
//! so a model picker lists every model that release can run and nothing is
//! hard-coded.

use std::path::Path;
use std::process::Stdio;

/// One radio model from the installed Hamlib.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RigModel {
    /// Hamlib's model number, as passed to `rigctld -m`.
    pub id: u32,
    /// Manufacturer.
    pub maker: String,
    /// Model name.
    pub model: String,
    /// Backend version.
    pub version: String,
    /// Hamlib's backend status: Stable, Beta, Alpha, Untested, Buggy, New.
    pub status: String,
}

const STATUS_WORDS: [&str; 6] = ["Stable", "Beta", "Alpha", "Untested", "Buggy", "New"];

/// Parse the model table that `rigctl -l` / `rigctld -l` print.
///
/// The column set changed between Hamlib releases (a Macro column was added
/// in 4.x, older releases have narrower columns), and long names can push a
/// row out of line with the header. So each row is read from both ends: the
/// number first, then status and version from the right (with the macro
/// name, when present, after the status), and what is left between them is
/// the maker and model, split at the header's Model column when the row
/// lines up with it and at the first run of two spaces otherwise. Lines that
/// are not model rows (backend start-up chatter, blank lines) are skipped.
#[must_use]
pub fn parse_model_list(text: &str) -> Vec<RigModel> {
    let mut model_col: Option<usize> = None;
    let mut rows = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line.contains("Mfg") && line.contains("Model") {
            model_col = line.find("Model");
            continue;
        }
        if let Some(row) = parse_model_row(line, model_col) {
            rows.push(row);
        }
    }
    rows.sort_by_key(|row| row.id);
    rows.dedup_by_key(|row| row.id);
    rows
}

fn parse_model_row(line: &str, model_col: Option<usize>) -> Option<RigModel> {
    let trimmed = line.trim_start();
    let lead = line.len() - trimmed.len();
    let id_end = trimmed.find(char::is_whitespace)?;
    let id: u32 = trimmed[..id_end].parse().ok()?;
    let tokens: Vec<(usize, &str)> = token_spans(line);
    if tokens.len() < 4 {
        return None;
    }
    // The status word is the last token, or the one before a macro name.
    let status_at = tokens.iter().rposition(|(_, word)| {
        STATUS_WORDS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(word))
    })?;
    if status_at + 2 < tokens.len() || status_at < 3 {
        return None;
    }
    let (version_start, version) = tokens[status_at - 1];
    if !version.chars().any(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let middle_start = lead + id_end;
    let middle = &line[middle_start..version_start];
    let (maker, model) = split_maker_model(
        middle,
        model_col.map(|col| col.saturating_sub(middle_start)),
    )?;
    Some(RigModel {
        id,
        maker,
        model,
        version: version.to_string(),
        status: canonical_status(tokens[status_at].1),
    })
}

fn token_spans(line: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, ch) in line.char_indices() {
        if ch.is_whitespace() {
            if let Some(begin) = start.take() {
                out.push((begin, &line[begin..at]));
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    if let Some(begin) = start {
        out.push((begin, &line[begin..]));
    }
    out
}

fn split_maker_model(middle: &str, model_col: Option<usize>) -> Option<(String, String)> {
    if let Some(col) = model_col {
        let lines_up = col > 0
            && col < middle.len()
            && middle.is_char_boundary(col)
            && middle.as_bytes()[col - 1] == b' '
            && middle.as_bytes()[col] != b' ';
        if lines_up {
            let maker = middle[..col].trim();
            let model = middle[col..].trim();
            if !maker.is_empty() && !model.is_empty() {
                return Some((maker.to_string(), model.to_string()));
            }
        }
    }
    let text = middle.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(gap) = text.find("  ") {
        return Some((
            text[..gap].trim().to_string(),
            text[gap..].trim().to_string(),
        ));
    }
    match text.split_once(' ') {
        Some((maker, model)) => Some((maker.to_string(), model.trim().to_string())),
        None => Some((text.to_string(), text.to_string())),
    }
}

fn canonical_status(word: &str) -> String {
    STATUS_WORDS
        .iter()
        .find(|known| known.eq_ignore_ascii_case(word))
        .map_or_else(|| word.to_string(), |known| (*known).to_string())
}

/// The models `program` (a rigctld) lists with `-l`.
///
/// # Errors
///
/// The program did not run, or it listed no radios.
pub fn list_models(program: &Path) -> Result<Vec<RigModel>, String> {
    let out = crate::rigctld::command(program)
        .arg("-l")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| format!("{}: {err}", program.display()))?;
    let models = parse_model_list(&String::from_utf8_lossy(&out.stdout));
    if models.is_empty() {
        return Err(format!("{} -l listed no radios", program.display()));
    }
    Ok(models)
}

/// Rows of `models` matching every word of `query` (maker, model or number),
/// ignoring case and punctuation, so "ic7300" finds "IC-7300".
#[must_use]
pub fn search_models<'a>(models: &'a [RigModel], query: &str) -> Vec<&'a RigModel> {
    fn flat(text: &str) -> String {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|ch| ch.to_ascii_lowercase())
            .collect()
    }
    let words: Vec<String> = query
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    models
        .iter()
        .filter(|row| {
            let hay = format!("{} {} {}", row.maker, row.model, row.id).to_ascii_lowercase();
            let bare = flat(&hay);
            let id = row.id.to_string();
            words.iter().all(|word| {
                id == *word || hay.contains(word.as_str()) || {
                    let word = flat(word);
                    !word.is_empty() && bare.contains(&word)
                }
            })
        })
        .collect()
}
