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

fn confirmed_calls(
    call: &str,
    wpm: f32,
    db: f32,
    seed: u64,
    noise_seed: u64,
    jitter: f32,
) -> Vec<String> {
    let one = format!("CQ CQ DE {call} {call} K");
    let text = format!("{one}   {one}   {one}");
    let mut st = Station::new(&text, 700.0, wpm, in_500(db));
    st.seed = seed;
    st.start_sec = 0.5;
    st.jitter = jitter;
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

/// Six example calls, four sendings each (different keying and noise).
const CALLS: [&str; 6] = ["VE3AMXJ", "9A1X", "K1ABC", "W9AXYZ", "N2ABCD", "K6ABCD"];

fn tally(db: f32, wpm: f32, jitter: f32) -> (usize, usize, usize) {
    let (mut right, mut wrong, mut rows) = (0, 0, 0);
    for call in CALLS {
        for k in 0..4u64 {
            let got = confirmed_calls(call, wpm, db, 1000 + k * 17, 4000 + k * 31, jitter);
            rows += 1;
            if got.iter().any(|c| c == call) {
                right += 1;
            }
            wrong += got.iter().filter(|c| *c != call).count();
        }
    }
    (right, wrong, rows)
}

/// At -6 dB about a quarter of the rows get the call confirmed (today 6 of
/// 24) and almost none confirm a wrong one.
#[test]
fn calls_read_twice_by_one_look_are_spotted() {
    let (right, wrong, rows) = tally(-6.0, 16.0, 0.0);
    assert!(right >= 6, "right {right}/{rows}");
    assert!(wrong <= 1, "wrong {wrong}/{rows}");
}

/// At -8 dB the copy is mostly lost in the noise; whatever is confirmed
/// must still be the call that was sent.
#[test]
fn nothing_wrong_is_confirmed_at_minus_eight() {
    let (_, wrong, rows) = tally(-8.0, 22.0, 0.03);
    assert_eq!(wrong, 0, "wrong {wrong}/{rows}");
}
