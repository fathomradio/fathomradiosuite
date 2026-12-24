//! A passband with stations the operator describes, to try the decoder on.
//! It is only written to a file: no sound device, radio or spot list.

use fathom_core::{encode_morse, render_audio, ExpectedStation, Station};

const RATE: u32 = 8_000;
const MOST: usize = 20;
/// Longest recording.
const MOST_SECONDS: f32 = 600.0;

/// Audio, its rate and what is in it, for stations written `HZ:WPM:TEXT`.
///
/// # Errors
///
/// A station is not written that way, or cannot be made.
pub fn passband(
    stations: &[String],
    snr_db: f32,
) -> Result<(Vec<f32>, u32, Vec<ExpectedStation>), String> {
    if stations.len() > MOST {
        return Err(format!("at most {MOST} stations"));
    }
    if !(-30.0..=60.0).contains(&snr_db) {
        return Err("--snr goes from -30 to 60 dB".into());
    }
    let mut made = Vec::new();
    let mut seconds = 5.0_f32;
    for (text, seed) in stations.iter().zip(1..) {
        let mut station = parse(text, snr_db)?;
        station.seed = seed;
        seconds = seconds.max(length(&station) + 1.5);
        made.push(station);
    }
    if seconds > MOST_SECONDS {
        return Err(format!(
            "that takes {seconds:.0} s, and the most is {MOST_SECONDS:.0} s"
        ));
    }
    let expected = made
        .iter()
        .map(|s| ExpectedStation {
            text: s.text.clone(),
            freq_hz: s.freq_hz,
            wpm: s.wpm,
            callsign: s.text.clone(),
            fist: s.fist,
        })
        .collect();
    let audio = render_audio(&made, RATE, seconds, 0.02, 0x00C0_FFEE);
    Ok((audio, RATE, expected))
}

fn parse(text: &str, snr_db: f32) -> Result<Station, String> {
    let wrong = || format!("{text:?} is not HZ:WPM:TEXT, such as \"700:20:CQ DE N0CALL\"");
    let mut parts = text.splitn(3, ':');
    let mut number = || parts.next()?.trim().parse::<f32>().ok();
    let (hz, wpm) = number().zip(number()).ok_or_else(wrong)?;
    let words = parts.next().ok_or_else(wrong)?.trim().to_ascii_uppercase();
    if !(100.0..=3_900.0).contains(&hz) {
        return Err(format!("{hz} Hz: a station goes from 100 to 3900 Hz"));
    }
    if !(5.0..=60.0).contains(&wpm) {
        return Err(format!("{wpm} WPM: the speed goes from 5 to 60"));
    }
    if let Some(odd) = words
        .replace("<SK>", "")
        .replace("<KN>", "")
        .chars()
        .find(|c| *c != ' ' && encode_morse(&c.to_string()).trim().is_empty())
    {
        return Err(format!("{odd:?} has no Morse code here"));
    }
    if words.is_empty() {
        return Err(wrong());
    }
    Ok(Station::new(&words, hz, wpm, snr_db))
}

/// Seconds the text takes: a dot is 1.2 s over the speed.
fn length(station: &Station) -> f32 {
    // A letter gap is written as a space and a word gap as " / ".
    let units: usize = encode_morse(&station.text)
        .chars()
        .map(|c| match c {
            '-' => 4,
            '.' => 2,
            '/' => 0,
            _ => 3,
        })
        .sum();
    station.start_sec + units as f32 * 1.2 / station.wpm
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_core::{analyze_audio, AnalyzeOptions};

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn each_station_is_heard_where_it_was_put() {
        let (audio, rate, expected) = passband(
            &words(&[
                "600:20:cq cq de n0call n0call k",
                "1450:25:CQ TEST K1ABC K1ABC TEST",
            ]),
            20.0,
        )
        .unwrap();
        assert_eq!(expected.len(), 2);
        let heard = analyze_audio(&audio, rate, &AnalyzeOptions::default()).channels;
        for (hz, call) in [(600.0, "N0CALL"), (1_450.0, "K1ABC")] {
            assert!(
                heard
                    .iter()
                    .any(|c| (c.frequency_hz - hz).abs() < 20.0 && c.text.contains(call)),
                "{call}"
            );
        }
    }

    #[test]
    fn what_cannot_be_made_is_refused() {
        for (station, why) in [
            ("700:20", "HZ:WPM:TEXT"),
            ("700:20: ", "HZ:WPM:TEXT"),
            ("50:20:E", "3900 Hz"),
            ("NaN:20:E", "3900 Hz"),
            ("700:90:E", "60"),
            ("700:20:CQ ☃", "no Morse"),
        ] {
            let error = passband(&words(&[station]), 15.0).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        assert!(passband(&words(&["700:20:E"; 21]), 15.0).is_err());
        assert!(passband(&words(&["700:20:E"]), f32::NAN).is_err());
        assert!(passband(&[format!("700:5:{}", "0 ".repeat(200))], 15.0).is_err());
    }
}
