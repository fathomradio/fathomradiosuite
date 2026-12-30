//! What a receiver was last used at, one small file for each on this
//! computer. `--center last` tunes it there again.

use std::fmt;
use std::path::PathBuf;

/// What a receiver was tuned to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Last {
    /// On the air, also with a converter.
    pub center_hz: f64,
    pub sample_rate: f64,
    pub gain_db: Option<f64>,
}

impl fmt::Display for Last {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            center_hz,
            sample_rate,
            gain_db,
        } = self;
        write!(f, "{center_hz} Hz, {sample_rate} samples a second, ")?;
        f.write_str(&crate::live::gain_words(*gain_db))
    }
}

/// `receiver` is what names it after `live:`.
fn file(receiver: &str) -> Option<PathBuf> {
    let dir = fathom_stream::streams_dir()?.parent()?.join("receivers");
    let plain = |c: char| {
        if c.is_ascii_alphanumeric() {
            c
        } else {
            '_'
        }
    };
    Some(dir.join(receiver.chars().map(plain).collect::<String>()))
}

fn parse(text: &str) -> Option<Last> {
    let mut words = text.split_whitespace();
    let mut hz = || {
        let value: f64 = words.next()?.parse().ok()?;
        (value.is_finite() && value >= 0.0).then_some(value)
    };
    Some(Last {
        center_hz: hz()?,
        sample_rate: hz()?,
        gain_db: words.next()?.parse().ok(),
    })
}

pub fn read(receiver: &str) -> Option<Last> {
    parse(&std::fs::read_to_string(file(receiver)?).ok()?)
}

/// Keep it. A receiver works as well without, so a failure is not told.
pub fn keep(receiver: &str, last: Last) {
    let Some(file) = file(receiver) else { return };
    let gain = last.gain_db.map_or("auto".to_owned(), |db| db.to_string());
    let text = format!("{} {} {gain}\n", last.center_hz, last.sample_rate);
    let partial = file.with_extension(format!("{}.partial", std::process::id()));
    let _ = file.parent().map(std::fs::create_dir_all);
    if std::fs::write(&partial, text).is_ok() {
        let _ = std::fs::rename(&partial, &file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_makes_no_sense_is_as_good_as_none() {
        let last = parse("7100000 250000 29.7\n").unwrap();
        assert_eq!((last.center_hz, last.gain_db), (7_100_000.0, Some(29.7)));
        assert_eq!(parse("7100000 250000 auto").unwrap().gain_db, None);
        for text in ["", "7100000", "7100000 250000", "-7 1 auto", "NaN 1 auto"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
