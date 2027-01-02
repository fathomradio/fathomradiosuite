//! A fade that takes longer than a call is followed through its trough.

use fathom_core::{render_audio, Monitor, MonitorConfig, Station};

#[test]
fn a_fade_of_eight_seconds_costs_little() {
    const RATE: u32 = 8_000;
    let message = ["CQ DE K8AXLR K8AXLR"; 4].join(" ") + " K";
    for phase in [0.0, 3.0] {
        let snr = 10.0 - 10.0f32 * 8.0f32.log10();
        let mut station = Station::new(&message, 750.0, 25.0, snr);
        station.seed = 4;
        station.qsb_hz = 0.12;
        station.qsb_depth = 0.75;
        station.qsb_phase = phase;
        let audio = render_audio(&[station], RATE, 46.0, 0.02, 84);
        let mut monitor = Monitor::new(MonitorConfig::audio(RATE));
        let mut copy = String::new();
        for block in audio.chunks(800) {
            if let Some(channel) = monitor.push_real(block).channels.first() {
                copy.clone_from(&channel.text);
            }
        }
        // Eight sendings of the call. Read like a steady signal, five came out.
        let whole = copy.matches("K8AXLR").count();
        assert!(whole >= 7, "phase {phase}: {copy:?}");
    }
}
