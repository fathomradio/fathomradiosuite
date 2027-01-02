//! An operator who sends a CQ, waits a second or three, and sends it again.
//! The pause is longer than a word space, and must not be mistaken for one:
//! when it was, every real word space fell on the letter side and the copy
//! read "CQCQDEK1ABCK1ABCK" with no call in it.

use fathom_core::{analyze_audio, render_audio, AnalyzeOptions, Station};

const RATE: u32 = 8_000;

fn message_seconds(station: &Station) -> f32 {
    let solo = render_audio(std::slice::from_ref(station), RATE, 30.0, 1e-6, 1);
    let peak = solo.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let last = solo.iter().rposition(|x| x.abs() > peak * 0.3).unwrap_or(0);
    last as f32 / RATE as f32
}

fn copy_with_pauses(wpm: f32, pause: f32) -> (String, Vec<String>) {
    let text = "CQ CQ DE K1ABC K1ABC K";
    let mut one = Station::new(text, 700.0, wpm, 20.0);
    one.start_sec = 0.0;
    let length = message_seconds(&one);
    let stations: Vec<Station> = (0..3)
        .map(|n| {
            let mut station = one.clone();
            station.start_sec = 0.5 + n as f32 * (length + pause);
            station
        })
        .collect();
    let seconds = 0.5 + 3.0 * (length + pause) + 1.0;
    let audio = render_audio(&stations, RATE, seconds, 0.02, 3);
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(&audio, RATE, &opts);
    let text = analysis
        .channels
        .iter()
        .map(|c| c.text.clone())
        .collect::<Vec<_>>()
        .join(" | ");
    let calls = analysis.spots.iter().map(|s| s.callsign.clone()).collect();
    (text, calls)
}

#[test]
fn pauses_between_repeated_cqs_keep_the_word_spaces() {
    for wpm in [15.0f32, 22.0] {
        for pause in [1.0f32, 2.0, 3.0, 6.0] {
            let (text, calls) = copy_with_pauses(wpm, pause);
            assert!(
                text.contains("CQ CQ DE K1ABC K1ABC K"),
                "{wpm} WPM, {pause} s pause: {text}"
            );
            assert!(
                calls.iter().any(|call| call == "K1ABC"),
                "{wpm} WPM, {pause} s pause: {calls:?} from {text}"
            );
        }
    }
}
