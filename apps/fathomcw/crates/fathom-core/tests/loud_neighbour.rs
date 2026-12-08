//! A weak station beside a very loud one is still copied, under its own call,
//! and the loud station's key clicks do not turn into a busted call beside it.

use fathom_core::{analyze_audio, render_audio, AnalyzeOptions, Station};

#[test]
fn a_weak_station_beside_a_loud_one_is_copied() {
    let rate = 8_000;
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let mut copied = 0;
    let mut wrong = Vec::new();
    for seed in 0..4u64 {
        let mut loud = Station::new(
            "CQ TEST K1ABC K1ABC TEST CQ TEST K1ABC K1ABC TEST",
            1_000.0,
            26.0,
            40.0,
        );
        loud.seed = seed;
        loud.clicks = seed % 2 == 0;
        let mut weak = Station::new("CQ W9AXYZ W9AXYZ TEST CQ W9AXYZ W9AXYZ TEST", 690.0, 20.0, 10.0);
        weak.seed = seed + 50;
        weak.start_sec = 0.6;
        let audio = render_audio(&[loud, weak], rate, 12.0, 0.02, 300 + seed);
        let analysis = analyze_audio(&audio, rate, &opts);
        for spot in &analysis.spots {
            match spot.callsign.as_str() {
                "W9AXYZ" => copied += 1,
                "K1ABC" => {}
                other => wrong.push(format!(
                    "{other} at {:.0} Hz: {}",
                    spot.frequency_hz, spot.text
                )),
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(
        copied, 4,
        "the weak station was spotted in {copied} of 4 runs"
    );
}
