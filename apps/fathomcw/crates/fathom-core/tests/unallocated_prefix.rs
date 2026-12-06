//! A bust such as `D1ADC` (for `K1ABC`) is call-shaped, and when the same
//! audio is heard twice it meets the two-copy rule. No country holds the
//! `D1` prefix, so it must never confirm or reach a logger.

use fathom_core::{
    analyze_audio, render_audio, AnalyzeOptions, ConfirmConfig, CopyLedger, MasterList, Spot,
    Station,
};

const RATE: u32 = 8_000;

fn heard(text: &str, call: &str) -> Spot {
    let mut station = Station::new(text, 700.0, 22.0, 20.0);
    station.start_sec = 0.5;
    let audio = render_audio(&[station], RATE, 9.0, 0.02, 7);
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    analyze_audio(&audio, RATE, &opts)
        .spots
        .into_iter()
        .find(|spot| spot.callsign == call)
        .unwrap_or_else(|| panic!("{call} not decoded"))
}

/// Two copies a minute apart, as from looping the same recording.
fn published_after_two_copies(spot: &Spot) -> Vec<String> {
    let mut ledger = CopyLedger::default();
    let master = MasterList::default();
    let cfg = ConfirmConfig::default();
    let mut out = Vec::new();
    for at in [0, 60] {
        let update = ledger.observe(std::slice::from_ref(spot), at, &master, &cfg);
        out.extend(update.publish.into_iter().map(|s| s.callsign));
    }
    out
}

#[test]
fn a_twice_copied_unallocated_prefix_stays_unconfirmed() {
    let real = heard("CQ DE K1ABC K1ABC K", "K1ABC");
    assert_eq!(published_after_two_copies(&real), vec!["K1ABC".to_string()]);

    // The decoder itself no longer offers the bust as a spot...
    let mut station = Station::new("CQ DE D1ADC D1ADC K", 700.0, 22.0, 20.0);
    station.start_sec = 0.5;
    let audio = render_audio(&[station], RATE, 9.0, 0.02, 7);
    let spots = analyze_audio(&audio, RATE, &AnalyzeOptions::default()).spots;
    assert!(
        spots.iter().all(|spot| spot.callsign != "D1ADC"),
        "{spots:?}"
    );

    // ...and the ledger, which every live path goes through, refuses it too.
    let mut bust = real.clone();
    bust.callsign = "D1ADC".into();
    bust.text = "CQ DE D1ADC D1ADC K".into();
    assert!(published_after_two_copies(&bust).is_empty());
}
