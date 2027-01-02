//! A weak station beside a very loud one is still copied, under its own call,
//! and the loud station's key clicks do not turn into a busted call beside it.

use fathom_core::{analyze_audio, render_audio, AnalyzeOptions, Station};

#[test]
fn a_weak_station_beside_a_loud_one_is_copied() {
    let rate = 8_000;
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let mut copied = 0;
    let mut wrong = Vec::new();
    for seed in 0..4u64 {
        let mut loud = Station::new(
            "CQ TEST K1ABC K1ABC TEST CQ TEST K1ABC K1ABC TEST",
            1_000.0,
            26.0,
            40.0,
        );
        loud.seed = seed;
        loud.clicks = seed % 2 == 0;
        let mut weak = Station::new(
            "CQ W9AXYZ W9AXYZ TEST CQ W9AXYZ W9AXYZ TEST",
            690.0,
            20.0,
            10.0,
        );
        weak.seed = seed + 50;
        weak.start_sec = 0.6;
        let audio = render_audio(&[loud, weak], rate, 12.0, 0.02, 300 + seed);
        let analysis = analyze_audio(&audio, rate, &opts);
        for spot in &analysis.spots {
            match spot.callsign.as_str() {
                "W9AXYZ" => copied += 1,
                "K1ABC" => {}
                other => wrong.push(format!(
                    "{other} at {:.0} Hz: {}",
                    spot.frequency_hz, spot.text
                )),
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(
        copied, 4,
        "the weak station was spotted in {copied} of 4 runs"
    );
}

/// Full-band SNR that lands at `db` inside 500 Hz at 8 kHz.
fn in_500(db: f32) -> f32 {
    db - 10.0 * (4_000.0f32 / 500.0).log10()
}

fn loud(seed: u64) -> Station {
    let mut loud = Station::new(
        "CQ TEST K1ABC K1ABC TEST CQ TEST K1ABC K1ABC TEST",
        700.0,
        26.0,
        in_500(40.0),
    );
    loud.seed = seed;
    loud.clicks = true;
    loud.start_sec = 0.2;
    loud
}

/// +10 dB, 150 Hz from a hard-keyed +40 dB carrier (in 500 Hz). The loud
/// one's splatter must not be read as the noise floor, and its carrier must
/// not come through the weak station's filter and hide the weak one.
#[test]
fn a_weak_station_150_hz_from_a_loud_one_is_copied() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let mut copied = 0;
    let mut wrong = Vec::new();
    for seed in 0..4u64 {
        let side = if seed % 2 == 0 { 150.0 } else { -150.0 };
        let mut weak = Station::new(
            "CQ W9AXYZ W9AXYZ TEST CQ W9AXYZ W9AXYZ TEST",
            700.0 + side,
            20.0,
            in_500(10.0),
        );
        weak.seed = seed + 50;
        weak.start_sec = 0.6;
        let audio = render_audio(&[loud(seed), weak], 8_000, 14.0, 0.02, 300 + seed);
        let analysis = analyze_audio(&audio, 8_000, &opts);
        let weak_text: Vec<&str> = analysis
            .channels
            .iter()
            .filter(|ch| (ch.frequency_hz - 700.0 - side).abs() < 20.0)
            .map(|ch| ch.text.as_str())
            .collect();
        if weak_text
            .iter()
            .any(|t| t.split_whitespace().any(|w| w == "W9AXYZ"))
        {
            copied += 1;
        }
        // Key clicks beside the loud one are not shown as a copy of their own.
        for ch in &analysis.channels {
            let letters: Vec<char> = ch
                .text
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect();
            let dits = letters.iter().filter(|c| "EISH5".contains(**c)).count();
            assert!(
                letters.len() < 8 || dits * 4 < letters.len() * 3,
                "click junk at {:.0} Hz: {}",
                ch.frequency_hz,
                ch.text
            );
        }
        for spot in &analysis.spots {
            if !matches!(spot.callsign.as_str(), "K1ABC" | "W9AXYZ") {
                wrong.push(spot.callsign.clone());
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(copied >= 3, "copied in {copied} of 4 runs");
}

/// Two +8 dB stations 250 Hz either side of a +40 dB one sit where a key
/// click's two sidebands would. They key on their own, so both are copied.
#[test]
fn twin_stations_either_side_of_a_loud_one_are_both_spotted() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let mut spotted = 0;
    for seed in 0..3u64 {
        let mut low = Station::new(
            "CQ W9AXYZ W9AXYZ TEST CQ W9AXYZ W9AXYZ TEST",
            450.0,
            20.0,
            in_500(8.0),
        );
        low.seed = seed + 50;
        low.start_sec = 0.6;
        let mut high = Station::new(
            "CQ N2ABCD N2ABCD TEST CQ N2ABCD N2ABCD TEST",
            950.0,
            23.0,
            in_500(8.0),
        );
        high.seed = seed + 60;
        high.start_sec = 1.0;
        let audio = render_audio(&[loud(seed), low, high], 8_000, 14.0, 0.02, 400 + seed);
        let analysis = analyze_audio(&audio, 8_000, &opts);
        for call in ["W9AXYZ", "N2ABCD"] {
            if analysis.spots.iter().any(|s| s.callsign == call) {
                spotted += 1;
            }
        }
        for spot in &analysis.spots {
            assert!(
                matches!(spot.callsign.as_str(), "K1ABC" | "W9AXYZ" | "N2ABCD"),
                "{}",
                spot.callsign
            );
        }
    }
    assert_eq!(spotted, 6, "spotted {spotted} of 6");
}

/// The same stations, 150 and 250 Hz from a +40 dB carrier keyed with
/// square edges (no shaping at all). Its splatter at every edge sits right
/// on top of them, 5 dB or more over them, so no filter can help; the loud
/// carrier is subtracted, splatter and all, before they are read.
#[test]
fn weak_stations_beside_a_square_keyed_carrier_are_copied() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let mut copied = 0;
    let mut wrong = Vec::new();
    for seed in 0..4u64 {
        let mut hard = loud(seed);
        hard.clicks = false;
        hard.hard = true;
        let side = [150.0, -150.0, 250.0, -250.0][seed as usize];
        let mut weak = Station::new(
            "CQ W9AXYZ W9AXYZ TEST CQ W9AXYZ W9AXYZ TEST",
            700.0 + side,
            20.0,
            in_500(8.0),
        );
        weak.seed = seed + 50;
        weak.start_sec = 0.6;
        let audio = render_audio(&[hard, weak], 8_000, 14.0, 0.02, 300 + seed);
        let analysis = analyze_audio(&audio, 8_000, &opts);
        if analysis
            .channels
            .iter()
            .filter(|ch| (ch.frequency_hz - 700.0 - side).abs() < 20.0)
            .any(|ch| ch.text.split_whitespace().any(|w| w == "W9AXYZ"))
        {
            copied += 1;
        }
        for spot in &analysis.spots {
            if !matches!(spot.callsign.as_str(), "K1ABC" | "W9AXYZ") {
                wrong.push(spot.callsign.clone());
            }
        }
        // The splatter is not shown as carriers of its own.
        assert!(
            analysis.channels.len() <= 4,
            "{:?}",
            analysis
                .channels
                .iter()
                .map(|ch| format!("{:.0} Hz {}", ch.frequency_hz, ch.text))
                .collect::<Vec<_>>()
        );
    }
    // At 150 Hz the copy is still shaky (`CQ W9AXYME W9AXNMZ`), and a spot
    // here is only a candidate until the ledger hears it again.
    assert!(wrong.len() <= 1, "{wrong:?}");
    assert!(copied >= 3, "copied in {copied} of 4 runs");
}

/// A square-keyed carrier 45 dB over the noise, alone. Once its splatter is
/// taken out, the bare noise beside it is not read as carriers of its own.
#[test]
fn a_lone_square_keyed_carrier_opens_no_junk_channels() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    for seed in 0..2u64 {
        let mut hard = loud(seed);
        hard.clicks = false;
        hard.hard = true;
        hard.snr_db = in_500(45.0);
        let audio = render_audio(&[hard], 8_000, 14.0, 0.02, 300 + seed);
        let analysis = analyze_audio(&audio, 8_000, &opts);
        let junk: Vec<String> = analysis
            .channels
            .iter()
            .filter(|ch| !ch.text.contains("K1ABC"))
            .map(|ch| format!("{:.0} Hz {}", ch.frequency_hz, ch.text))
            .collect();
        assert!(junk.is_empty(), "{junk:?}");
    }
}

/// +12 dB, 100 Hz from a hard-keyed +40 dB carrier. Once the carrier is taken
/// out, the band within 100 Hz of it is searched again.
#[test]
fn a_weak_station_100_hz_from_a_loud_one_is_copied() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let mut copied = 0;
    let mut wrong = Vec::new();
    for seed in 0..4u64 {
        let side = if seed % 2 == 0 { 100.0 } else { -100.0 };
        let mut weak = Station::new(
            "CQ JA1AXLO JA1AXLO TEST CQ JA1AXLO JA1AXLO TEST",
            700.0 + side,
            20.0,
            in_500(12.0),
        );
        weak.seed = seed + 50;
        weak.start_sec = 0.6;
        let mut loud = loud(seed);
        loud.hard = true;
        loud.clicks = false;
        let audio = render_audio(&[loud, weak], 8_000, 14.0, 0.02, 300 + seed);
        for spot in &analyze_audio(&audio, 8_000, &opts).spots {
            match spot.callsign.as_str() {
                "JA1AXLO" => copied += 1,
                "K1ABC" => {}
                other => wrong.push(format!("{other} at {:.0} Hz", spot.frequency_hz)),
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(
        copied >= 3,
        "the weak station was spotted in {copied} of 4 runs"
    );
}

/// +8 dB halfway between two hard-keyed +38 dB carriers 400 Hz apart. Each
/// carrier's phasor lets the other through unless both are nulled together;
/// otherwise the weak one is never found and the splatter of both reads as
/// junk rows.
#[test]
fn a_weak_station_between_two_loud_ones_is_copied() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let mut copied = 0;
    let mut extra = Vec::new();
    for seed in 0..4u64 {
        let mut low = Station::new(
            "CQ TEST K1ABC K1ABC TEST CQ TEST K1ABC K1ABC TEST",
            600.0,
            26.0,
            in_500(38.0),
        );
        low.seed = seed;
        low.hard = true;
        low.start_sec = 0.2;
        let mut high = Station::new(
            "CQ TEST K8AXLR K8AXLR TEST CQ TEST K8AXLR K8AXLR TEST",
            1_000.0,
            28.0,
            in_500(38.0),
        );
        high.seed = seed + 20;
        high.hard = true;
        high.start_sec = 0.4;
        let mut weak = Station::new(
            "CQ W0AXIH W0AXIH TEST CQ W0AXIH W0AXIH TEST",
            800.0,
            20.0,
            in_500(8.0),
        );
        weak.seed = seed + 50;
        weak.start_sec = 0.6;
        let audio = render_audio(&[low, high, weak], 8_000, 14.0, 0.02, 300 + seed);
        let analysis = analyze_audio(&audio, 8_000, &opts);
        if analysis.spots.iter().any(|s| s.callsign == "W0AXIH") {
            copied += 1;
        }
        for ch in &analysis.channels {
            let near = [600.0, 800.0, 1_000.0]
                .iter()
                .any(|f| (ch.frequency_hz - f).abs() < 30.0);
            if !near {
                extra.push(format!("{:.0} Hz: {}", ch.frequency_hz, ch.text));
            }
        }
    }
    assert!(extra.is_empty(), "{extra:?}");
    assert!(
        copied >= 3,
        "the weak station was spotted in {copied} of 4 runs"
    );
}

/// A copy of a loud hard-keyed station kilohertz away, keyed in step with it
/// (a harmonic, a sound card image, its click spectrum), is not a second
/// station: it is dropped from the copy, however far off it is.
#[test]
fn a_far_image_of_a_loud_station_is_dropped() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let text = "CQ CQ DE K1ABC K1ABC K CQ CQ DE K1ABC K1ABC K";
    for seed in 0..3u64 {
        let mut main = Station::new(text, 700.0, 22.0, in_500(40.0));
        main.seed = seed;
        main.start_sec = 0.4;
        main.hard = true;
        main.clicks = true;
        let mut image = main.clone();
        image.freq_hz = 2_500.0;
        image.snr_db = in_500(12.0);
        image.clicks = false;
        let audio = render_audio(&[main, image], 8_000, 34.0, 0.02, 900 + seed);
        let analysis = analyze_audio(&audio, 8_000, &opts);
        let copies: Vec<String> = analysis
            .channels
            .iter()
            .filter(|c| c.text.contains("K1ABC"))
            .map(|c| format!("{:.0} Hz: {}", c.frequency_hz, c.text))
            .collect();
        assert_eq!(copies.len(), 1, "seed {seed}: {copies:?}");
    }
}

/// Four stations sending the same exchange, started on the same instant at
/// the same speed, key letter for letter in step with the loudest one. Each
/// still signs its own call, so none of them is the loud one's image: all
/// four are spotted, the one 11 dB under the loud one included.
#[test]
fn stations_keyed_in_step_with_their_own_calls_are_kept() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    let calls = [
        ("K1ABC", 700.0, 35.0),
        ("W4AXKY", 1_500.0, 26.0),
        ("N2AXRP", 2_100.0, 24.0),
        ("VE3AMXJ", 2_600.0, 17.0),
    ];
    for seed in 0..3u64 {
        let stations: Vec<Station> = calls
            .iter()
            .enumerate()
            .map(|(i, &(call, freq, db))| {
                let text = format!("5NN 05 5NN 05 DE {call} 5NN 05 5NN 05 DE {call}");
                let mut station = Station::new(text, freq, 26.0, in_500(db));
                station.seed = seed * 10 + i as u64;
                station.start_sec = 1.0;
                station.hard = i == 0;
                station
            })
            .collect();
        let audio = render_audio(&stations, 8_000, 20.0, 0.02, 1_200 + seed);
        let analysis = analyze_audio(&audio, 8_000, &opts);
        let mut spotted: Vec<&str> = analysis.spots.iter().map(|s| s.callsign.as_str()).collect();
        spotted.sort_unstable();
        spotted.dedup();
        let rows: Vec<String> = analysis
            .channels
            .iter()
            .map(|c| format!("{:.0} Hz: {}", c.frequency_hz, c.text))
            .collect();
        assert_eq!(
            spotted,
            ["K1ABC", "N2AXRP", "VE3AMXJ", "W4AXKY"],
            "seed {seed}: {rows:?}"
        );
    }
}

/// A lone +45 dB carrier, square keyed with loud key clicks. Once it is taken
/// out its clicks are left, spread across the whole band; no bump in them may
/// read as a junk row of E, I, S and H.
#[test]
fn key_clicks_across_the_band_open_no_junk_channels() {
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        ..AnalyzeOptions::default()
    };
    for seed in 0..3u64 {
        let mut clicky = Station::new(
            "CQ CQ DE K8AXLR K8AXLR K CQ CQ DE K8AXLR K8AXLR K",
            1_500.0,
            30.0,
            in_500(45.0),
        );
        clicky.seed = seed;
        clicky.start_sec = 0.5;
        clicky.hard = true;
        clicky.clicks = true;
        let audio = render_audio(&[clicky], 8_000, 16.0, 0.02, 1_700 + seed);
        let analysis = analyze_audio(&audio, 8_000, &opts);
        let junk: Vec<String> = analysis
            .channels
            .iter()
            .filter(|ch| !ch.text.contains("K8AXLR"))
            .map(|ch| format!("{:.0} Hz {}", ch.frequency_hz, ch.text))
            .collect();
        assert!(junk.is_empty(), "seed {seed}: {junk:?}");
    }
}
