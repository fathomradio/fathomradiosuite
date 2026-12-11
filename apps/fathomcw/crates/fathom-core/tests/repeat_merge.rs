//! A call sent several times near the noise is read once more with every
//! sending's evidence summed. That shared read is one copy: written into
//! every sending, a bust it settled on came out spelled the same way each
//! time and passed the two-copy rule as a confirmed spot.

use fathom_core::{
    analyze_audio, render_audio, AnalyzeOptions, ConfirmConfig, CopyLedger, MasterList, Station,
};

fn in_500(db: f32) -> f32 {
    db - 10.0 * (4_000.0f32 / 500.0).log10()
}

/// Three CQs, the call twice in each, at 700 Hz.
fn confirmed_calls(call: &str, wpm: f32, db: f32, seed: u64, noise_seed: u64) -> Vec<String> {
    let one = format!("CQ CQ DE {call} {call} K");
    let text = format!("{one}   {one}   {one}");
    let mut st = Station::new(&text, 700.0, wpm, in_500(db));
    st.seed = seed;
    st.start_sec = 0.5;
    let secs = text.len() as f32 * 13.0 * 1.2 / wpm + 2.0;
    let audio = render_audio(&[st], 8_000, secs, 0.02, noise_seed);
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(&audio, 8_000, &opts);
    let judged = CopyLedger::default().observe(
        &analysis.spots,
        1_000_000,
        &MasterList::default(),
        &ConfirmConfig::default(),
    );
    judged
        .spots
        .into_iter()
        .filter(|s| s.confirmed)
        .map(|s| s.callsign)
        .collect()
}

/// Both of these went out confirmed as busts (WB4AXXS, OH2AXXD) when the
/// shared read was written into every sending.
#[test]
fn a_shared_read_is_not_confirmed_by_itself() {
    for (call, wpm, db, seed, noise_seed) in [
        ("WB4AXSS", 22.0, -4.0, 1094, 4147),
        ("OH2AXXH", 24.0, -6.0, 1038, 6727),
    ] {
        let confirmed = confirmed_calls(call, wpm, db, seed, noise_seed);
        let wrong: Vec<&String> = confirmed.iter().filter(|c| *c != call).collect();
        assert!(wrong.is_empty(), "{call}: {wrong:?} confirmed");
    }
}
