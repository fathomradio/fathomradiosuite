//! Special-event, short and portable calls come in many shapes. Each shape
//! below is a fictional call. The shape check must accept it, the copy
//! ledger must confirm it on independent copies without calling it a bust,
//! and the cluster line must carry it whole in the call column.

use fathom_core::{
    analyze_audio, base_call, extract_sending_calls, format_cluster_spot, is_callsign,
    is_event_shape, is_one_by_one, is_plausible_callsign, parse_skimmer_spot, render_audio,
    AnalyzeOptions, ConfirmConfig, CopyLedger, MasterList, SkimQuality, Spot, Station,
};

/// Each shape, with how many independent copies it takes to confirm.
const SHAPES: &[(&str, u32)] = &[
    // One by one.
    ("N3Q", 3),
    // Two by one.
    ("AA1X", 2),
    // Two-letter prefix, four-letter suffix.
    ("DL1AMXT", 2),
    // Digit-letter prefix, four-letter suffix.
    ("5B4AMXT", 2),
    // A letter-digit country block with a four-letter suffix.
    ("S52AMXB", 2),
    // Canadian blocks with a word for a suffix.
    ("VX3AMXTEST", 3),
    ("XK2AMXTOWN", 3),
    ("CG7AMXTEXPO", 3),
    // Anniversary and year numbers in place of the call-area digit.
    ("CF150AMX", 3),
    ("XM2026AMX", 3),
    ("W100AMX", 3),
    ("GB1000AMX", 3),
    ("8J150AMX", 3),
    // Portable forms.
    ("VE3/K1AMXT", 2),
    ("K1AMXT/P", 2),
    ("K1AMXT/M", 2),
    ("K1AMXT/MM", 2),
    ("K1AMXT/QRP", 2),
    ("K1AMXT/1", 2),
];

fn spot(call: &str, khz: f64) -> Spot {
    Spot {
        callsign: call.into(),
        frequency_khz: khz,
        rf_hz: khz * 1000.0,
        frequency_hz: 600.0,
        wpm: 26.0,
        snr_db: 20.0,
        time_utc: "1200".into(),
        text: format!("CQ TEST {call}"),
        confirmed: false,
        copies: 0,
        copies_needed: 0,
        in_master: false,
        stale: false,
        quality: SkimQuality::Valid,
    }
}

#[test]
fn every_shape_is_a_plausible_call() {
    for (call, _) in SHAPES {
        assert!(is_callsign(call), "{call}");
        assert!(is_plausible_callsign(call), "{call}");
        assert_eq!(
            extract_sending_calls(&format!("CQ TEST DE {call} {call} TEST")),
            vec![call.to_string()],
            "{call}"
        );
    }
    assert_eq!(base_call("VE3/K1AMXT"), "K1AMXT");
    assert_eq!(base_call("VE3/CF150AMX"), "CF150AMX");
    assert!(is_one_by_one("N3Q"));
    assert!(is_event_shape("VX3AMXTEST"));
    assert!(is_event_shape("W100AMX"));
    assert!(!is_event_shape("DL1AMXT"));
    assert!(!is_event_shape("K1AMXT/QRP"));
}

#[test]
fn shapes_close_to_these_stay_noise() {
    for noise in [
        // Two digits after a letter that is no country block.
        "K12ABC",
        "W10X",
        "N55AA",
        // A report run into letters.
        "K599K",
        "TU599K",
        // A long word without a Canadian prefix, or without a digit.
        "DL1AMXTEST",
        "VXAMXTEST",
        // Too many digits, or a run of one letter.
        "W10000AMX",
        "VX3EEEEEE",
    ] {
        assert!(!is_plausible_callsign(noise), "{noise}");
    }
}

#[test]
fn each_shape_confirms_on_independent_copies_and_is_not_busted() {
    let master = MasterList::default();
    let cfg = ConfirmConfig::default();
    for (k, (call, needed)) in SHAPES.iter().enumerate() {
        let khz = 28_010.0 + k as f64;
        let mut ledger = CopyLedger::default();
        let mut sent = Vec::new();
        let mut confirmed_at = None;
        for copy in 1..=3u32 {
            let at = 1_000 + u64::from(copy) * 40;
            let update = ledger.observe(&[spot(call, khz)], at, &master, &cfg);
            let shown = update.spots.iter().find(|s| s.callsign == *call);
            let shown = shown.unwrap_or_else(|| panic!("{call} not shown: {:?}", update.spots));
            assert_eq!(shown.copies_needed, *needed, "{call}");
            if shown.confirmed && confirmed_at.is_none() {
                confirmed_at = Some(copy);
            }
            sent.extend(update.publish);
        }
        assert_eq!(confirmed_at, Some(*needed), "{call}");
        assert_eq!(sent.len(), 1, "{call}: {sent:?}");
        assert_eq!(sent[0].callsign, *call);
        assert_ne!(sent[0].quality, SkimQuality::Busted, "{call}");
    }
}

#[test]
fn the_cluster_line_carries_each_call_whole() {
    for (call, _) in SHAPES {
        let mut s = spot(call, 28_025.3);
        s.confirmed = true;
        let line = format_cluster_spot("N0CALL", &s);
        let parsed = parse_skimmer_spot(&line).unwrap_or_else(|| panic!("{line}"));
        assert_eq!(parsed.call, *call, "{line}");
        assert!((parsed.frequency_khz - 28_025.3).abs() < 1e-6, "{line}");
    }
    // Past the twelve-column call field, the portable designators go first;
    // no letter of the call is cut.
    for (call, sent) in [
        ("VE3/K1AMXT/QRP", "VE3/K1AMXT"),
        ("VE3/K1AMXT/MM", "VE3/K1AMXT"),
        ("VE3/CF150AMX/P", "VE3/CF150AMX"),
    ] {
        let mut s = spot(call, 28_025.3);
        s.confirmed = true;
        let line = format_cluster_spot("N0CALL", &s);
        assert_eq!(parse_skimmer_spot(&line).unwrap().call, sent, "{line}");
    }
}

/// The decoder copies a long special-event call off the air and spots it.
#[test]
fn long_event_calls_are_copied_from_audio() {
    for call in ["VX3AMXTEST", "CF150AMX"] {
        let mut station = Station::new(&format!("CQ TEST {call} {call} TEST"), 700.0, 24.0, 20.0);
        station.start_sec = 0.5;
        let audio = render_audio(&[station], 8_000, 14.0, 0.02, 7);
        let spots = analyze_audio(&audio, 8_000, &AnalyzeOptions::default()).spots;
        assert!(
            spots.iter().any(|spot| spot.callsign == call),
            "{call}: {spots:?}"
        );
    }
}
