//! Every carrier in one passband, each at its own speed and fist.

use fathom_core::{analyze_audio, char_accuracy, demo_recording, AnalyzeOptions, Fist};

#[test]
fn full_band_decodes_every_speed_and_fist() {
    let (audio, sample_rate, expected) = demo_recording();
    let opts = AnalyzeOptions {
        time_utc: Some("1730".into()),
        dial_khz: 7_000.0,
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(&audio, sample_rate, &opts);
    let mut speeds = Vec::new();
    let mut failures = Vec::new();
    for station in &expected {
        let channel = analysis
            .channels
            .iter()
            .min_by(|a, b| {
                (a.frequency_hz - station.freq_hz)
                    .abs()
                    .total_cmp(&(b.frequency_hz - station.freq_hz).abs())
            })
            .unwrap_or_else(|| {
                panic!(
                    "no carrier near {:.0} Hz ({})",
                    station.freq_hz, station.callsign
                )
            });
        let freq_error = (channel.frequency_hz - station.freq_hz).abs();
        let accuracy = char_accuracy(&channel.text, &station.text);
        let (accuracy_floor, wpm_fraction) = match station.fist {
            Fist::Machine => (0.95, 0.18),
            // A paddle under slow fading can drop a short word like "DE" and still
            // copy both callsigns, the report, and the speed.
            Fist::Paddle => (0.85, 0.28),
            Fist::Straight => (0.80, 0.35),
        };
        let wpm_error = (channel.wpm - station.wpm).abs() / station.wpm;
        let spotted = analysis
            .spots
            .iter()
            .any(|spot| spot.callsign == station.callsign);
        let lost_de = station.callsign == "N7AMQX"
            && !channel.text.split_whitespace().any(|word| word == "DE");
        if freq_error >= 40.0
            || accuracy < accuracy_floor
            || wpm_error >= wpm_fraction
            || !spotted
            || lost_de
        {
            failures.push(format!(
                "{} {:?} freq {:.0} (want {:.0}) wpm {:.1} (want {:.0}) acc {accuracy:.2} spot {spotted}\n  got:  {}\n  want: {}",
                station.callsign, station.fist, channel.frequency_hz, station.freq_hz, channel.wpm, station.wpm, channel.text, station.text
            ));
        }
        speeds.push(channel.wpm);
    }
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
    let slow = speeds.iter().copied().fold(f32::MAX, f32::min);
    let fast = speeds.iter().copied().fold(0.0, f32::max);
    assert!(
        fast - slow > 20.0,
        "stations collapsed to one speed: {speeds:?}"
    );
}
