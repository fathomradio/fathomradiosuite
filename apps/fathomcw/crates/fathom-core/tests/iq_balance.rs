//! A strong carrier's mirror image lands on whatever sits at the mirror
//! frequency. The detector already drops an image that keys in step with a
//! louder carrier, but a real weak station underneath it is buried. Once
//! the I/Q corrector removes the receiver's gain and phase mismatch, the
//! weak station is read, and the loud one is read exactly as before.

use fathom_core::{analyze_iq, render_iq, AnalyzeOptions, IqBalancer, Station};

const RATE: u32 = 8_000;
const OFFSET_HZ: f32 = 1_500.0;

/// A loud station above the centre and a weak one exactly on its mirror
/// frequency, as a quadrature receiver with Q at `gain` and `phase_deg` off
/// quadrature would deliver them.
fn mismatched(gain: f32, phase_deg: f32, weak: bool) -> (Vec<f32>, Vec<f32>) {
    // SNR in a 500 Hz detector bandwidth, converted to full band.
    let full_band = |snr: f32| snr - 10.0 * (RATE as f32 / 2.0 / 500.0).log10();
    let mut loud = Station::new(
        "CQ TEST K1AMXT K1AMXT TEST ".repeat(4),
        OFFSET_HZ,
        24.0,
        full_band(40.0),
    );
    loud.seed = 7;
    let mut stations = vec![loud];
    if weak {
        let mut w = Station::new(
            "CQ CQ DE K8AXLR K8AXLR K ".repeat(4),
            -OFFSET_HZ,
            20.0,
            full_band(14.0),
        );
        w.seed = 8;
        w.start_sec = 0.4;
        stations.push(w);
    }
    let (i, q) = render_iq(&stations, RATE, 10.0, 0.02, 21);
    let (s, c) = phase_deg.to_radians().sin_cos();
    let q = i
        .iter()
        .zip(&q)
        .map(|(&a, &b)| gain * (b * c + a * s))
        .collect();
    (i, q)
}

fn options() -> AnalyzeOptions {
    AnalyzeOptions {
        time_utc: Some("1200".into()),
        dial_khz: 7_030.0,
        ..AnalyzeOptions::default()
    }
}

fn near(channels: &[fathom_core::ChannelResult], hz: f32) -> Vec<&fathom_core::ChannelResult> {
    channels
        .iter()
        .filter(|c| (c.frequency_hz - hz).abs() < 40.0)
        .collect()
}

fn corrected(i: &[f32], q: &[f32]) -> (Vec<f32>, IqBalancer) {
    let mut fixed = q.to_vec();
    let mut balancer = IqBalancer::new(RATE);
    for (ci, cq) in i.chunks(800).zip(fixed.chunks_mut(800)) {
        balancer.process(ci, cq);
    }
    (fixed, balancer)
}

#[test]
fn a_lone_image_stays_rejected_and_the_loud_station_is_unchanged() {
    let (i, q) = mismatched(1.122, 5.0, false);
    let (fixed, balancer) = corrected(&i, &q);
    let est = balancer.estimate().unwrap();
    assert!(est.correcting);
    assert!((est.image_rejection_db - 24.0).abs() < 1.5, "{est:?}");
    for analysis in [
        analyze_iq(&i, &q, RATE, &options()),
        analyze_iq(&i, &fixed, RATE, &options()),
    ] {
        assert!(near(&analysis.channels, -OFFSET_HZ).is_empty());
        let loud = near(&analysis.channels, OFFSET_HZ);
        assert_eq!(loud.len(), 1);
        assert!(loud[0].callsigns.iter().any(|c| c == "K1AMXT"));
        assert!(analysis.spots.iter().all(|s| s.callsign == "K1AMXT"));
    }
}

#[test]
fn a_weak_station_under_the_image_is_read_after_correction() {
    for (gain, phase_deg) in [(1.122, 5.0), (1.259, 8.0)] {
        let (i, q) = mismatched(gain, phase_deg, true);
        let raw = analyze_iq(&i, &q, RATE, &options());
        assert!(
            near(&raw.channels, -OFFSET_HZ)
                .iter()
                .all(|c| !c.text.contains("K8AXLR")),
            "{gain}/{phase_deg}: the weak station should be buried without correction"
        );
        let (fixed, _) = corrected(&i, &q);
        let clean = analyze_iq(&i, &fixed, RATE, &options());
        let weak = near(&clean.channels, -OFFSET_HZ);
        assert_eq!(weak.len(), 1, "{gain}/{phase_deg}");
        assert!(weak[0].text.contains("K8AXLR"), "{:?}", weak[0].text);
        let loud = near(&clean.channels, OFFSET_HZ);
        assert!(loud[0].callsigns.iter().any(|c| c == "K1AMXT"));
    }
}

#[test]
fn the_live_monitor_measures_and_corrects_only_when_asked() {
    use fathom_core::{Monitor, MonitorConfig};
    let (i, q) = mismatched(1.122, 5.0, true);
    let config = MonitorConfig {
        complex: true,
        ..MonitorConfig::audio(RATE)
    };
    // Off by default: measured, not applied.
    let mut off = Monitor::new(config.clone());
    for (ci, cq) in i.chunks(800).zip(q.chunks(800)) {
        let _ = off.push_iq(ci, cq);
    }
    let est = off.iq_imbalance().unwrap();
    assert!(!est.correcting);
    // 22.8 dB for a steady signal; the last half second of keyed CW and
    // noise moves the running estimate a little.
    assert!((20.0..27.0).contains(&est.image_rejection_db), "{est:?}");
    assert!((est.phase_deg - 5.0).abs() < 1.0, "{est:?}");

    let mut on = Monitor::new(config);
    on.set_iq_balance(true);
    for (ci, cq) in i.chunks(800).zip(q.chunks(800)) {
        let _ = on.push_iq(ci, cq);
    }
    assert!(on.iq_imbalance().unwrap().correcting);
    // A retune starts the measurement again.
    on.set_dial_khz(7_031.0);
    assert_eq!(on.iq_imbalance(), None);
}

#[test]
fn a_recording_corrected_whole_reads_the_weak_station() {
    let (i, q) = mismatched(1.122, 5.0, true);
    let (fixed, est) = fathom_core::balance_recording(&i, &q, RATE);
    assert!(est.unwrap().correcting);
    let clean = analyze_iq(&i, &fixed, RATE, &options());
    let weak = near(&clean.channels, -OFFSET_HZ);
    assert_eq!(weak.len(), 1);
    assert!(weak[0].text.contains("K8AXLR"), "{:?}", weak[0].text);
}
