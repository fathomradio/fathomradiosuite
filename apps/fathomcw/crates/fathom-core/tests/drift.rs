//! A carrier that slides while it sends is one station, not one per stop
//! along the slide, in a recording and in the live monitor.

use fathom_core::{analyze_audio, render_audio, AnalyzeOptions, Monitor, MonitorConfig, Station};

const TEXT: &str = "CQ CQ DE W8AXAA W8AXAA W8AXAA K";

fn drifting(drift_hz: f32) -> (Vec<f32>, u32) {
    let rate = 8_000;
    let mut station = Station::new(TEXT, 900.0, 22.0, 12.0);
    station.chirp_hz = drift_hz;
    (render_audio(&[station], rate, 14.0, 0.02, 3), rate)
}

#[test]
fn a_drifting_station_is_one_channel_in_a_recording() {
    for drift in [60.0, 150.0, 250.0] {
        let (audio, rate) = drifting(drift);
        let opts = AnalyzeOptions {
            time_utc: Some("1200".into()),
            ..AnalyzeOptions::default()
        };
        let analysis = analyze_audio(&audio, rate, &opts);
        let copies: Vec<_> = analysis
            .channels
            .iter()
            .map(|c| format!("{:.0} Hz {}", c.frequency_hz, c.text))
            .collect();
        assert_eq!(analysis.channels.len(), 1, "{drift} Hz drift: {copies:?}");
        assert!(analysis.channels[0].text.contains("W8AXAA"));
    }
}

#[test]
fn a_drifting_station_is_one_station_live() {
    for drift in [150.0, 250.0] {
        let (audio, rate) = drifting(drift);
        let mut cfg = MonitorConfig::audio(rate);
        cfg.time_utc = Some("1200".into());
        let mut monitor = Monitor::new(cfg);
        for chunk in audio.chunks(2_000) {
            let _ = monitor.push_real(chunk);
        }
        let heard: Vec<_> = monitor
            .channels()
            .iter()
            .filter(|c| c.text.contains("W8AXAA"))
            .map(|c| format!("{} @ {:.0} Hz: {}", c.id, c.frequency_hz, c.text))
            .collect();
        assert_eq!(heard.len(), 1, "{drift} Hz drift: {heard:?}");
    }
}

#[test]
fn two_stations_sending_alike_are_kept_apart() {
    // Two different calls, same CQ, 150 Hz apart, same level: two stations.
    let rate = 8_000;
    let stations = [
        Station::new("CQ CQ DE W8AXAA W8AXAA K", 900.0, 22.0, 12.0),
        Station::new("CQ CQ DE K1AXZT K1AXZT K", 1_050.0, 22.0, 12.0),
    ];
    let audio = render_audio(&stations, rate, 12.0, 0.02, 4);
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(&audio, rate, &opts);
    for call in ["W8AXAA", "K1AXZT"] {
        assert!(
            analysis.spots.iter().any(|s| s.callsign == call),
            "{call} missing: {:?}",
            analysis
                .channels
                .iter()
                .map(|c| &c.text)
                .collect::<Vec<_>>()
        );
    }
}
