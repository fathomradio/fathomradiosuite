//! The decoder gives the same channels, copy and spots on any number of
//! worker threads.

use fathom_core::{
    analyze_audio, analyze_iq, render_audio, render_iq, AnalyzeOptions, Monitor, MonitorConfig,
    Station, Workers,
};

const RATE: u32 = 8_000;
const CALLS: [&str; 6] = ["W1AMXY", "K8AXLR", "N7AXZR", "K6AXSS", "N7AMQX", "K1ABC"];

/// A busy 3 kHz contest passband: twelve stations from the noise up to
/// +40 dB, the loudest keyed hard with clicks so the loud-carrier take-out
/// runs as well as the per-channel reads.
fn busy_band(offset_hz: f32) -> Vec<Station> {
    let count = 12;
    (0..count)
        .map(|k| {
            let call = CALLS[k % CALLS.len()];
            let freq = offset_hz + 380.0 + 2_840.0 * k as f32 / (count - 1) as f32;
            let snr = [4.0, 12.0, 20.0, 8.0, 30.0, 16.0, 0.0, 40.0][k % 8];
            let mut station = Station::new(
                format!("CQ TEST {call} {call} TEST ").repeat(6),
                freq,
                22.0 + (k % 6) as f32 * 3.0,
                snr - 10.0 * (RATE as f32 / 2.0 / 500.0).log10(),
            );
            station.seed = 100 + k as u64;
            station.start_sec = 0.1 * k as f32;
            if snr >= 30.0 {
                station.clicks = true;
                station.hard = true;
            }
            station
        })
        .collect()
}

fn options() -> AnalyzeOptions {
    AnalyzeOptions {
        time_utc: Some("1200".into()),
        dial_khz: 28_017.0,
        ..AnalyzeOptions::default()
    }
}

/// Everything a listener publishes from a run: channels with their timed
/// characters, and spots.
fn fingerprint(channels: &[fathom_core::ChannelResult], spots: &[fathom_core::Spot]) -> String {
    format!("{channels:?}\n{spots:?}")
}

#[test]
fn a_busy_band_decodes_the_same_on_one_thread_and_on_several() {
    let audio = render_audio(&busy_band(0.0), RATE, 10.0, 0.02, 11);
    let opts = options();
    let one = Workers::new(1).run(|| analyze_audio(&audio, RATE, &opts));
    assert!(
        one.channels.len() >= 6,
        "only {} channels",
        one.channels.len()
    );
    assert!(!one.spots.is_empty());
    let want = fingerprint(&one.channels, &one.spots);
    for threads in [2, 3, 4] {
        let many = Workers::new(threads).run(|| analyze_audio(&audio, RATE, &opts));
        assert_eq!(
            fingerprint(&many.channels, &many.spots),
            want,
            "{threads} workers"
        );
    }
}

#[test]
fn iq_decodes_the_same_on_one_thread_and_on_several() {
    let (i, q) = render_iq(&busy_band(-1_800.0), RATE, 8.0, 0.02, 12);
    let opts = options();
    let one = Workers::new(1).run(|| analyze_iq(&i, &q, RATE, &opts));
    assert!(!one.channels.is_empty());
    let many = Workers::new(3).run(|| analyze_iq(&i, &q, RATE, &opts));
    assert_eq!(
        fingerprint(&many.channels, &many.spots),
        fingerprint(&one.channels, &one.spots)
    );
}

/// The live path: the same audio fed in 100 ms blocks gives the same
/// channel text and spots, in the same order, at the same moments.
#[test]
fn a_live_monitor_publishes_the_same_on_one_thread_and_on_several() {
    let audio = render_audio(&busy_band(0.0), RATE, 14.0, 0.02, 13);
    let run = |threads: usize| {
        let mut cfg = MonitorConfig::audio(RATE);
        cfg.dial_khz = 28_017.0;
        cfg.time_utc = Some("1200".into());
        cfg.workers = threads;
        let mut monitor = Monitor::new(cfg);
        assert_eq!(monitor.workers(), threads);
        let mut log = Vec::new();
        for (block, chunk) in audio.chunks(RATE as usize / 10).enumerate() {
            let update = monitor.push_real(chunk);
            if !update.spots.is_empty() || block % 10 == 9 {
                log.push(format!(
                    "{block} {}",
                    fingerprint(&update.channels, &update.spots)
                ));
            }
        }
        log
    };
    let one = run(1);
    assert!(
        one.iter().any(|line| line.contains("callsign")),
        "no spots at all"
    );
    for threads in [2, 4] {
        assert_eq!(run(threads), one, "{threads} workers");
    }
}
