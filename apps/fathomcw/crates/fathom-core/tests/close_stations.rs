//! Two stations that no filter parts, and one station that must stay one.

use fathom_core::{
    analyze_audio, analyze_iq, render_audio, render_iq, AnalyzeOptions, ChannelResult, Fist,
    Monitor, MonitorConfig, Station,
};

const RATE: u32 = 8_000;

fn in_500(db: f32, rate: u32) -> f32 {
    db - 10.0 * ((rate as f32 / 2.0) / 500.0).log10()
}

fn pair(low: f32, apart: f32, rate: u32) -> [Station; 2] {
    [
        ("CQ DE W1AMXY W1AMXY K", low, 26.0, 17.0, 1),
        ("CQ DE K8AXLR K8AXLR K", low + apart, 21.0, 9.0, 2),
    ]
    .map(|(text, freq, wpm, db, seed)| {
        let mut st = Station::new(text, freq, wpm, in_500(db, rate));
        st.seed = seed;
        st
    })
}

fn signs<'a>(channels: &'a [ChannelResult], call: &str) -> Option<&'a ChannelResult> {
    channels
        .iter()
        .find(|c| c.callsigns.iter().any(|a| a == call))
}

#[test]
fn a_weaker_station_15_hz_away_is_read_and_spotted() {
    for apart in [-15.0, 15.0, 30.0] {
        let audio = render_audio(&pair(900.0, apart, RATE), RATE, 14.0, 0.02, 7);
        let analysis = analyze_audio(&audio, RATE, &AnalyzeOptions::default());
        for (call, freq) in [("W1AMXY", 900.0), ("K8AXLR", 900.0 + apart)] {
            let found = signs(&analysis.channels, call)
                .unwrap_or_else(|| panic!("{call} at {apart} Hz: {:?}", analysis.channels));
            assert!((found.frequency_hz - freq).abs() < 4.0, "{found:?}");
            assert!(analysis.spots.iter().any(|s| s.callsign == call), "{call}");
        }
        assert_eq!(analysis.channels.len(), 2);
    }
}

#[test]
fn it_is_read_from_iq_below_the_centre_too() {
    let rate = 48_000;
    let (i, q) = render_iq(&pair(-3_000.0, 16.0, rate), rate, 14.0, 0.02, 7);
    let analysis = analyze_iq(&i, &q, rate, &AnalyzeOptions::default());
    for call in ["W1AMXY", "K8AXLR"] {
        assert!(signs(&analysis.channels, call).is_some(), "{call}");
    }
}

#[test]
fn both_keep_their_own_line_while_they_are_received() {
    let audio = render_audio(&pair(900.0, 18.0, RATE), RATE, 16.0, 0.02, 7);
    let mut monitor = Monitor::new(MonitorConfig::audio(RATE));
    let mut last = Vec::new();
    for block in audio.chunks(800) {
        let update = monitor.push_real(block);
        if !update.channels.is_empty() {
            last = update.channels;
        }
    }
    let line = |freq: f32| {
        last.iter()
            .find(|c| (c.frequency_hz - freq).abs() < 5.0)
            .unwrap_or_else(|| panic!("nothing at {freq}: {last:?}"))
    };
    let (one, two) = (line(900.0), line(918.0));
    assert_ne!(one.id, two.id);
    assert!(
        one.text.contains("W1AMXY") && !one.text.contains("AXLR"),
        "{one:?}"
    );
    assert!(
        two.text.contains("K8AXLR") && !two.text.contains("AMXY"),
        "{two:?}"
    );
}

/// What is left of a station that keys, drifts or fades oddly is not another.
#[test]
fn one_station_stays_one() {
    type Fault = (&'static str, fn(&mut Station));
    let faults: [Fault; 8] = [
        ("plain", |_| {}),
        ("hard", |s| s.hard = true),
        ("clicks", |s| s.clicks = true),
        ("drift", |s| s.chirp_hz = 12.0),
        ("slide", |s| s.chirp_hz = 40.0),
        ("hand", |s| {
            s.fist = Fist::Straight;
            s.jitter = 0.16;
        }),
        ("fade", |s| {
            s.qsb_hz = 0.6;
            s.qsb_depth = 0.75;
        }),
        ("flutter", |s| {
            s.qsb_hz = 5.0;
            s.qsb_depth = 0.6;
        }),
    ];
    for (name, fault) in faults {
        for (seed, db) in [(1, 14.0), (2, 22.0), (3, 32.0)] {
            let text = "CQ DE K8AXLR K8AXLR K";
            let mut st = Station::new(text, 900.0, 24.0, in_500(db, RATE));
            st.seed = seed;
            fault(&mut st);
            let audio = render_audio(&[st], RATE, 14.0, 0.02, seed + 20);
            let analysis = analyze_audio(&audio, RATE, &AnalyzeOptions::default());
            let calls: Vec<&String> = analysis.spots.iter().map(|s| &s.callsign).collect();
            assert!(calls.len() <= 1, "{name} at {db} dB: {calls:?}");
        }
    }
}
