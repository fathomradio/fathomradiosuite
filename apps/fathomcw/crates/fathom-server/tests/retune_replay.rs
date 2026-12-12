//! A contest band replayed through the live path with scripted dial, mode
//! and band changes: the queue stamps audio with the dial it was heard on,
//! the monitor decodes it, and the copy ledger decides what is published.
//!
//! The dial is read late, as a radio polled once a second is, and the
//! decoder takes audio in batches, so audio from before each change is
//! still queued or buffered when the change is seen. No published spot may
//! carry a dial its station was not heard on, no move between bands may be
//! called a QSY, and a station that sends a busted form of its own call is
//! published under its own call, with the busted form only ever tagged as
//! busted.

use std::time::Duration;

use fathom_core::{
    render_audio, BandSource, ConfirmConfig, CopyLedger, DialReference, MasterList, Monitor,
    MonitorConfig, Sideband, SkimQuality, Spot, Station, Tune,
};
use fathom_server::live::{Heard, LiveQueue, MAX_BEHIND_SEC, SETTLE_SEC};

const RATE: u32 = 8000;
/// How late the dial reading follows the radio, in seconds.
const DIAL_LAG_SEC: f32 = 0.9;
/// Audio the decoder takes in one go, in seconds.
const BATCH_SEC: f32 = 1.5;
/// A published spot this close to a station's RF is that station.
const SAME_KHZ: f64 = 0.25;
const SECONDS: f32 = 140.0;

struct OnAir {
    call: &'static str,
    rf_khz: f64,
    wpm: f32,
    /// What the station sends, one CQ per entry, over and over.
    cq: Vec<String>,
}

fn cq(call: &str) -> String {
    format!("CQ TEST {call} {call} TEST")
}

fn stations() -> Vec<OnAir> {
    let plain = |call: &'static str, rf_khz: f64, wpm: f32| OnAir {
        call,
        rf_khz,
        wpm,
        cq: vec![cq(call)],
    };
    // This station's call reads as K6AXSE in one of every nine CQs: about
    // once a minute, so twice in the replay, far enough apart to count as
    // two independent copies.
    let mut busting = vec![cq("K6AXSS"); 9];
    busting[2] = cq("K6AXSE");
    vec![
        plain("K1AMXT", 7_020.0, 26.0),
        plain("W1AMXY", 7_020.4, 24.0),
        plain("K8AXLR", 7_021.2, 28.0),
        OnAir {
            call: "K6AXSS",
            rf_khz: 7_021.7,
            wpm: 25.0,
            cq: busting,
        },
        plain("N7AXZR", 14_025.3, 25.0),
        plain("W8IXAA", 14_026.0, 27.0),
        // The same call on another band is a second sighting, not a move.
        plain("K1AMXT", 14_025.7, 24.0),
    ]
}

fn usb() -> Tune {
    Tune {
        pitch_hz: 600.0,
        sideband: Sideband::Usb,
        dial: DialReference::SuppressedCarrier,
        source: BandSource::Audio,
    }
}

/// What the receiver hears on `dial_khz` in `tune`, for the whole replay.
fn audio_on(dial_khz: f64, tune: Tune) -> Vec<f32> {
    let dial_hz = dial_khz * 1000.0;
    let zero = tune.rf_hz(dial_hz, 0.0);
    let slope = tune.rf_hz(dial_hz, 1.0) - zero;
    let heard: Vec<Station> = stations()
        .iter()
        .enumerate()
        .filter_map(|(k, s)| {
            let offset = (s.rf_khz * 1000.0 - zero) / slope;
            if !(300.0..=3_200.0).contains(&offset) {
                return None;
            }
            let text =
                s.cq.iter()
                    .cycle()
                    .take(40)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ");
            Some(Station {
                seed: k as u64 + 1,
                ..Station::new(text, offset as f32, s.wpm, 10.0)
            })
        })
        .collect();
    render_audio(&heard, RATE, SECONDS, 0.02, 99)
}

struct Leg {
    from_sec: f32,
    dial_khz: f64,
    tune: Tune,
}

fn script() -> Vec<Leg> {
    let leg = |from_sec, dial_khz, tune| Leg {
        from_sec,
        dial_khz,
        tune,
    };
    vec![
        leg(0.0, 7_020.0, Tune::cw_audio()),
        // A small retune: every station moves 500 Hz in the audio.
        leg(30.0, 7_020.5, Tune::cw_audio()),
        // A mode change: the same stations on the other dial reference.
        leg(55.0, 7_019.4, usb()),
        // A band change.
        leg(80.0, 14_025.0, Tune::cw_audio()),
        // And back.
        leg(115.0, 7_020.0, Tune::cw_audio()),
    ]
}

/// Index of the leg in effect at `t`.
fn leg_at(script: &[Leg], t: f32) -> usize {
    script
        .iter()
        .rposition(|leg| leg.from_sec <= t)
        .unwrap_or(0)
}

fn band_of(khz: f64) -> u32 {
    if khz < 10_000.0 {
        40
    } else {
        20
    }
}

/// Every spot the ledger publishes, with the replay time it came out at.
fn replay() -> Vec<(f32, Spot)> {
    let script = script();
    let renders: Vec<Vec<f32>> = script
        .iter()
        .map(|leg| audio_on(leg.dial_khz, leg.tune))
        .collect();

    let queue = LiveQueue::new(RATE, MAX_BEHIND_SEC).with_settle_sec(SETTLE_SEC);
    let mut cfg = MonitorConfig::audio(RATE);
    cfg.dial_khz = script[0].dial_khz;
    cfg.time_utc = Some("1200".into());
    cfg.workers = 2;
    let mut monitor = Monitor::new(cfg);
    monitor.set_columns(false);
    let mut ledger = CopyLedger::default();
    let master = MasterList::default();
    let confirm = ConfirmConfig::default();
    let mut published = Vec::new();

    let block = RATE as usize / 10;
    let blocks = (SECONDS * 10.0) as usize;
    let batch_blocks = (BATCH_SEC * 10.0) as usize;
    for b in 0..blocks {
        let t = b as f32 / 10.0;
        // The radio changes at the leg's start; the dial reading follows late.
        let on_air = leg_at(&script, t);
        let read = &script[leg_at(&script, (t - DIAL_LAG_SEC).max(0.0))];
        let heard = Heard {
            dial_khz: read.dial_khz,
            tune: read.tune,
        };
        queue.push_real(heard, &renders[on_air][b * block..(b + 1) * block]);
        if (b + 1) % batch_blocks != 0 && b + 1 != blocks {
            continue;
        }
        let taken = queue.take(Duration::ZERO).unwrap_or_default();
        if taken.dropped > 0 {
            monitor.note_gap();
        }
        for segment in taken.segments {
            if segment.retuned {
                monitor.forget_recent(queue.settle_sec());
            }
            monitor.set_tune(segment.heard.tune);
            monitor.set_dial_khz(segment.heard.dial_khz);
            let update = monitor.push_real(&segment.i);
            let judged = ledger.observe(&update.spots, 1_000 + t as u64, &master, &confirm);
            published.extend(judged.publish.into_iter().map(|spot| (t, spot)));
        }
    }
    published
}

#[test]
fn a_replayed_contest_band_keeps_every_spot_on_its_own_dial() {
    let published = replay();
    let on_air = stations();
    let mut problems = Vec::new();
    for (t, spot) in &published {
        let heard_there = on_air
            .iter()
            .filter(|s| {
                s.cq.iter()
                    .any(|text| text.contains(spot.callsign.as_str()))
            })
            .any(|s| (s.rf_khz - spot.frequency_khz).abs() <= SAME_KHZ);
        if !heard_there {
            problems.push(format!(
                "{t:5.1} s: {} published at {:.1} kHz, where it was not heard",
                spot.callsign, spot.frequency_khz
            ));
        }
        if spot.quality == SkimQuality::Qsy {
            problems.push(format!(
                "{t:5.1} s: {} at {:.1} kHz tagged QSY; no station moved",
                spot.callsign, spot.frequency_khz
            ));
        }
        if spot.callsign == "K6AXSE" && spot.quality != SkimQuality::Busted {
            problems.push(format!(
                "{t:5.1} s: K6AXSE published as {:?}, not as a busted K6AXSS",
                spot.quality
            ));
        }
    }
    for s in &on_air {
        let found = published.iter().any(|(_, spot)| {
            spot.callsign == s.call
                && spot.quality != SkimQuality::Busted
                && band_of(spot.frequency_khz) == band_of(s.rf_khz)
                && (s.rf_khz - spot.frequency_khz).abs() <= SAME_KHZ
        });
        if !found {
            problems.push(format!("{} at {:.1} kHz never published", s.call, s.rf_khz));
        }
    }
    let list: Vec<String> = published
        .iter()
        .map(|(t, s)| {
            format!(
                "{t:5.1} s {} {:.1} {:?}",
                s.callsign, s.frequency_khz, s.quality
            )
        })
        .collect();
    assert!(
        problems.is_empty(),
        "\n{}\npublished:\n{}\n",
        problems.join("\n"),
        list.join("\n")
    );
}
