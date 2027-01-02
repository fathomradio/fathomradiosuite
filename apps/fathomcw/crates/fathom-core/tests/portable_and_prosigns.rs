//! A portable call keeps its `/4` all the way to the spot, and `SK` copies as
//! a prosign, through the real decoder and the live monitor.

use fathom_core::{
    analyze_audio, render_audio, AnalyzeOptions, BlankerLevel, Monitor, MonitorConfig, Station,
};

fn band() -> (Vec<f32>, u32) {
    let rate = 8_000;
    let stations = [
        Station::new("CQ CQ DE K1AMXT/4 K1AMXT/4 K", 700.0, 24.0, 18.0),
        Station::new("K1AMXT DE N7AMQX TU 73 <SK> N7AMQX", 1_400.0, 22.0, 18.0),
    ];
    (render_audio(&stations, rate, 16.0, 0.02, 5), rate)
}

#[test]
fn offline_copy_keeps_the_suffix_and_the_prosign() {
    let (audio, rate) = band();
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        dial_khz: 7_030.0,
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(&audio, rate, &opts);
    let texts: Vec<&str> = analysis.channels.iter().map(|c| c.text.as_str()).collect();
    assert!(
        analysis
            .spots
            .iter()
            .any(|spot| spot.callsign == "K1AMXT/4"),
        "spots {:?}\ncopy {texts:?}",
        analysis
            .spots
            .iter()
            .map(|s| &s.callsign)
            .collect::<Vec<_>>()
    );
    assert!(
        !analysis.spots.iter().any(|spot| spot.callsign == "K1AMXT"),
        "the bare call should not be a second spot"
    );
    assert!(texts.iter().any(|t| t.contains("<SK>")), "{texts:?}");
    assert!(analysis.spots.iter().any(|spot| spot.callsign == "N7AMQX"));
}

#[test]
fn live_monitor_keeps_the_suffix_with_the_blanker_on() {
    let (audio, rate) = band();
    for level in [BlankerLevel::Off, BlankerLevel::Medium] {
        let mut cfg = MonitorConfig::audio(rate);
        cfg.time_utc = Some("1200".into());
        cfg.dial_khz = 7_030.0;
        cfg.noise_blanker = level;
        let mut monitor = Monitor::new(cfg);
        let mut spots = Vec::new();
        for chunk in audio.chunks(rate as usize / 4) {
            spots.extend(monitor.push_real(chunk).spots);
        }
        // Flush the end of the copy.
        for _ in 0..12 {
            spots.extend(monitor.push_real(&vec![0.0; rate as usize / 2]).spots);
        }
        let calls: Vec<&str> = spots.iter().map(|s| s.callsign.as_str()).collect();
        assert!(calls.contains(&"K1AMXT/4"), "{level:?}: {calls:?}");
        assert!(!calls.contains(&"K1AMXT"), "{level:?}: {calls:?}");
        let copy: Vec<&str> = monitor.channels().iter().map(|c| c.text.as_str()).collect();
        assert!(
            copy.iter().any(|t| t.contains("<SK>")),
            "{level:?}: {copy:?}"
        );
    }
}
