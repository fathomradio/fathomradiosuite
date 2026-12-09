//! Near the noise every look at a station reads its call a different way,
//! so no two looks agree and the copy was taken as disputed: the call was
//! copied but never spotted. A read that spells the call the same way in
//! two sendings, more often than any other way, and that another look
//! comes within a letter of, has the call backed and spots it.

use fathom_core::{
    analyze_audio, render_audio, AnalyzeOptions, ConfirmConfig, CopyLedger, MasterList, Station,
};

fn in_500(db: f32) -> f32 {
    db - 10.0 * (4_000.0f32 / 500.0).log10()
}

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
    CopyLedger::default()
        .observe(
            &analysis.spots,
            1_000_000,
            &MasterList::default(),
            &ConfirmConfig::default(),
        )
        .spots
        .into_iter()
        .filter(|s| s.confirmed)
        .map(|s| s.callsign)
        .collect()
}

#[test]
fn a_call_read_twice_by_one_look_is_spotted() {
    let confirmed = confirmed_calls("VE3AXEJ", 16.0, -6.0, 1153, 4648);
    assert_eq!(confirmed, vec!["VE3AXEJ".to_string()]);
}

/// v7 N10: at -8 dB the letter read copies `9A1A` whole three times while
/// every other look loses it in the noise. A call spelled the same way
/// three times, more often than any other way, is backed.
#[test]
fn a_call_read_whole_in_three_sendings_is_spotted() {
    let call = "9A1A";
    let one = format!("CQ CQ DE {call} {call} K");
    let text = format!("{one}   {one}   {one}");
    let mut st = Station::new(&text, 700.0, 22.0, in_500(-8.0));
    st.seed = 33;
    st.start_sec = 0.5;
    st.jitter = 0.03;
    let secs = text.len() as f32 * 13.0 * 1.2 / 22.0 + 2.0;
    let audio = render_audio(&[st], 8_000, secs, 0.02, 9_123);
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(&audio, 8_000, &opts);
    let confirmed: Vec<String> = CopyLedger::default()
        .observe(
            &analysis.spots,
            1_000_000,
            &MasterList::default(),
            &ConfirmConfig::default(),
        )
        .spots
        .into_iter()
        .filter(|s| s.confirmed)
        .map(|s| s.callsign)
        .collect();
    assert_eq!(
        confirmed,
        vec![call.to_string()],
        "{:?}",
        analysis
            .channels
            .iter()
            .map(|c| &c.text)
            .collect::<Vec<_>>()
    );
}
