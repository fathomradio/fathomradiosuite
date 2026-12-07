//! DX calls with a two-digit prefix (S5 + 0, T8 + 8, E7 + 7) were never
//! recognized as calls, so S50A or T88AB calling CQ was never spotted.

use fathom_core::{analyze_audio, render_audio, AnalyzeOptions, Station};

#[test]
fn letter_digit_digit_calls_are_spotted() {
    for call in ["S50A", "T88AB", "E77AA"] {
        let mut station = Station::new(&format!("CQ DE {call} {call} K"), 700.0, 22.0, 20.0);
        station.start_sec = 0.5;
        let audio = render_audio(&[station], 8_000, 12.0, 0.02, 11);
        let spots = analyze_audio(&audio, 8_000, &AnalyzeOptions::default()).spots;
        assert!(
            spots.iter().any(|spot| spot.callsign == call),
            "{call}: {spots:?}"
        );
    }
}
