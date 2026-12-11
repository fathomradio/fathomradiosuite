//! Reproducible decoder scenarios.
//!
//! SNR figures in this module are inside 500 Hz, the bandwidth CW spotting
//! networks quote. The generator's SNR is full-band, so each scenario converts.

use std::time::Instant;

use crate::analyze::{analyze_audio, AnalyzeOptions};
use crate::callsign::extract_sending_calls;
use crate::decode::{char_accuracy, levenshtein};
use crate::generate::{add_qrn, key_click_images, render_audio, Fist, Station};
use crate::quality::{ConfirmConfig, CopyLedger, MasterList};

#[derive(Clone, Debug)]
pub struct BenchRow {
    pub scenario: String,
    pub detail: String,
    pub stations: usize,
    /// Mean character error rate. A missed station counts as 1.
    pub cer: f32,
    /// Fraction of planted calls copied on the right frequency.
    pub call_rate: f32,
    /// Published spots that are not an exact planted call, over spots
    /// published. A spot is published as it would be live: once the copy
    /// ledger confirms it (two copies, or one for a call in the prior list).
    pub false_rate: f32,
    /// Published spots one character off a planted call, over spots published.
    pub busted_rate: f32,
    /// Spots the decoder emitted that are not an exact planted call, over
    /// spots emitted, before the confirmation rule.
    pub raw_false_rate: f32,
    /// Mean seconds until the planted call is complete. None if nobody was copied.
    pub first_spot_sec: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct CpuRow {
    pub sample_rate: u32,
    pub audio_sec: f32,
    pub wall_sec: f32,
    pub channels: usize,
    pub cpu_ms_per_channel: f32,
    pub realtime: f32,
}

struct Plant {
    call: String,
    text: String,
    freq_hz: f32,
}

/// Full-band SNR that lands at `db` inside a 500 Hz bandwidth.
fn snr_500(db: f32, sample_rate: u32) -> f32 {
    let nyquist = sample_rate as f32 * 0.5;
    db - 10.0 * (nyquist / 500.0).log10()
}

fn machine(text: &str, freq: f32, wpm: f32, snr: f32, seed: u64) -> Station {
    let mut station = Station::new(text, freq, wpm, snr);
    station.seed = seed;
    station.start_sec = 0.25;
    station
}

/// Every scenario the results table reports, in a fixed order.
#[must_use]
pub fn bench_rows() -> Vec<BenchRow> {
    let rate = 8_000;
    let seconds = 10.0;
    let mut rows = Vec::new();
    rows.push(run(
        "clean",
        "+18 dB, 22 WPM machine",
        rate,
        seconds,
        &one("CQ DE W1AXXY K", "W1AXXY", 1200.0, 22.0, 18.0, rate),
        &[],
        false,
    ));
    rows.push(run(
        "weak-0",
        "0 dB in 500 Hz",
        rate,
        seconds,
        &one("CQ DE W1AXXY K", "W1AXXY", 1200.0, 22.0, 0.0, rate),
        &[],
        false,
    ));
    rows.push(run(
        "weak-8",
        "-8 dB in 500 Hz",
        rate,
        seconds,
        &one("CQ DE W1AXXY K", "W1AXXY", 1200.0, 22.0, -8.0, rate),
        &[],
        false,
    ));
    rows.push(run(
        "weak-15",
        "-15 dB in 500 Hz",
        rate,
        seconds,
        &one("CQ DE W1AXXY K", "W1AXXY", 1200.0, 22.0, -15.0, rate),
        &[],
        false,
    ));
    rows.push(run(
        "speed-10",
        "10 WPM, +8 dB",
        rate,
        14.0,
        &one("DE K8AXLR K", "K8AXLR", 900.0, 10.0, 8.0, rate),
        &[],
        false,
    ));
    rows.push(run(
        "speed-50",
        "50 WPM, +8 dB",
        rate,
        8.0,
        &one("CQ DE K6AXSS K", "K6AXSS", 1500.0, 50.0, 8.0, rate),
        &[],
        false,
    ));
    let mut hand = one("CQ DE N7AXZR K", "N7AXZR", 1100.0, 16.0, 8.0, rate);
    hand[0].fist = Fist::Straight;
    hand[0].jitter = 0.22;
    rows.push(run(
        "hand",
        "straight key, 0.22 jitter, +8 dB",
        rate,
        seconds,
        &hand,
        &[],
        false,
    ));
    rows.push(qsb_row(rate, 14.0));
    rows.push(run(
        "qrn",
        "+10 dB plus 8 static crashes/s",
        rate,
        seconds,
        &one("CQ DE W8AXAA K", "W8AXAA", 1000.0, 18.0, 10.0, rate),
        &[],
        true,
    ));
    rows.push(run(
        "qrm-70",
        "two calls 70 Hz apart, +6 dB",
        rate,
        seconds,
        &[
            machine(&fmt_cq("W1AXXY"), 1000.0, 24.0, snr_500(6.0, rate), 11),
            machine(&fmt_cq("K8AXLR"), 1070.0, 28.0, snr_500(6.0, rate), 12),
        ],
        &[],
        false,
    ));
    let mut chirpy = one("CQ DE K1AXXT K", "K1AXXT", 1400.0, 26.0, 8.0, rate);
    chirpy[0].chirp_hz = 45.0;
    chirpy[0].clicks = true;
    rows.push(run(
        "chirp",
        "45 Hz drift and key clicks, +8 dB",
        rate,
        seconds,
        &chirpy,
        &[],
        false,
    ));
    rows.push(run(
        "pileup",
        "six contest exchanges, -4 to +10 dB",
        rate,
        12.0,
        &pileup(rate),
        &[],
        false,
    ));
    let weak = one("CQ DE W1AXXY K", "W1AXXY", 1200.0, 22.0, -6.0, rate);
    rows.push(run(
        "weak-6",
        "-6 dB, no call list",
        rate,
        seconds,
        &weak,
        &[],
        false,
    ));
    rows.push(run(
        "weak-6-master",
        "-6 dB, W1AXXY in the prior",
        rate,
        seconds,
        &weak,
        &["W1AXXY".into()],
        false,
    ));
    rows.push(ghost_row());
    rows
}

/// Ten tones, one fist. Only the 750 Hz carrier is a station.
fn ghost_row() -> BenchRow {
    let images = key_click_images();
    let audio = render_audio(&images, 8_000, 8.0, 0.02, 99);
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        dial_khz: 7_000.0,
        max_channels: 24,
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(&audio, 8_000, &opts);
    let plant = Plant {
        call: "W1AXXY".into(),
        text: images[0].text.clone(),
        freq_hz: 750.0,
    };
    let mut tally = Tally::default();
    tally.add(&[plant], &analysis, &[]);
    tally.row("ghosts", "one carrier plus nine key-click images")
}

fn one(text: &str, call: &str, freq: f32, wpm: f32, snr_db: f32, rate: u32) -> Vec<Station> {
    let _ = call;
    vec![machine(text, freq, wpm, snr_500(snr_db, rate), 3)]
}

fn fmt_cq(call: &str) -> String {
    format!("CQ TEST DE {call} {call}")
}

fn pileup(rate: u32) -> Vec<Station> {
    let specs = [
        ("W1AXXY", "CQ TEST DE W1AXXY", 600.0, 28.0, 10.0, Fist::Machine),
        (
            "K8AXLR",
            "W1AXXY DE K8AXLR 599 5",
            980.0,
            32.0,
            4.0,
            Fist::Paddle,
        ),
        (
            "N7AXZR",
            "CQ TEST DE N7AXZR",
            1400.0,
            22.0,
            0.0,
            Fist::Straight,
        ),
        (
            "K6AXSS",
            "N7AXZR DE K6AXSS 599 10",
            1750.0,
            36.0,
            8.0,
            Fist::Machine,
        ),
        ("NQ7X", "CQ TEST DE NQ7X", 2100.0, 18.0, -4.0, Fist::Paddle),
        (
            "W8AXAA",
            "NQ7X DE W8AXAA 599 15",
            2500.0,
            30.0,
            6.0,
            Fist::Machine,
        ),
    ];
    specs
        .into_iter()
        .enumerate()
        .map(|(i, (call, text, freq, wpm, snr, fist))| {
            let _ = call;
            let mut station = machine(text, freq, wpm, snr_500(snr, rate), 40 + i as u64);
            station.fist = fist;
            if fist == Fist::Straight {
                station.jitter = 0.16;
            }
            station
        })
        .collect()
}

fn plants(stations: &[Station]) -> Vec<Plant> {
    stations
        .iter()
        .map(|station| Plant {
            call: extract_sending_calls(&station.text)
                .into_iter()
                .next()
                .unwrap_or_default(),
            text: station.text.clone(),
            freq_hz: station.freq_hz,
        })
        .collect()
}

fn run(
    name: &str,
    detail: &str,
    rate: u32,
    seconds: f32,
    stations: &[Station],
    prior: &[String],
    qrn: bool,
) -> BenchRow {
    let mut audio = render_audio(stations, rate, seconds, 0.02, 99);
    if qrn {
        add_qrn(&mut audio, rate, 8.0, 77);
    }
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        dial_khz: 7_000.0,
        max_channels: 24,
        prior: prior.to_vec(),
        ..AnalyzeOptions::default()
    };
    let analysis = analyze_audio(&audio, rate, &opts);
    let mut tally = Tally::default();
    tally.add(&plants(stations), &analysis, prior);
    tally.row(name, detail)
}

/// The fading scenario over four calls and four points in the fade cycle,
/// so the score does not hang on where one call's letters fall in the fade.
/// Each call is sent twice, as a station calling CQ does, and the clip is
/// long enough for both.
fn qsb_row(rate: u32, seconds: f32) -> BenchRow {
    let mut tally = Tally::default();
    for (k, call) in ["NQ7X", "K1ABC", "W9AXYZ", "KD9AXTE"].into_iter().enumerate() {
        for quarter in 0..4 {
            let text = format!("CQ DE {call} {call} K");
            let mut station = machine(&text, 1300.0, 20.0, snr_500(8.0, rate), 3 + k as u64);
            station.qsb_hz = 0.4;
            station.qsb_depth = 0.75;
            station.qsb_phase = quarter as f32 * std::f32::consts::FRAC_PI_2;
            let stations = [station];
            let audio = render_audio(&stations, rate, seconds, 0.02, 99 + quarter);
            let opts = AnalyzeOptions {
                time_utc: Some("1200".into()),
                dial_khz: 7_000.0,
                max_channels: 24,
                ..AnalyzeOptions::default()
            };
            let analysis = analyze_audio(&audio, rate, &opts);
            tally.add(&plants(&stations), &analysis, &[]);
        }
    }
    tally.row(
        "qsb",
        "0.4 Hz fade, depth 0.75, +8 dB; 4 calls x 4 fade phases",
    )
}

/// Counts over one or more runs of a scenario.
#[derive(Default)]
struct Tally {
    planted: usize,
    cer_sum: f32,
    copied: usize,
    firsts: Vec<f32>,
    published: usize,
    false_n: usize,
    busted_n: usize,
    emitted: usize,
    raw_false: usize,
}

impl Tally {
    fn add(&mut self, planted: &[Plant], analysis: &crate::analyze::Analysis, prior: &[String]) {
        let (cer_sum, copied, firsts) = copy_score(planted, analysis);
        self.planted += planted.len();
        self.cer_sum += cer_sum;
        self.copied += copied;
        self.firsts.extend(firsts);
        self.emitted += analysis.spots.len();
        self.raw_false += analysis
            .spots
            .iter()
            .filter(|spot| !is_planted(planted, spot))
            .count();
        // What goes out live: only spots the copy ledger confirms.
        let master = MasterList::parse(&prior.join("\n"));
        let update = CopyLedger::default().observe(
            &analysis.spots,
            1_000_000,
            &master,
            &ConfirmConfig::default(),
        );
        for spot in update.spots.iter().filter(|spot| spot.confirmed) {
            self.published += 1;
            if is_planted(planted, spot) {
                continue;
            }
            self.false_n += 1;
            let bust = planted.iter().any(|plant| {
                levenshtein(&plant.call, &spot.callsign) == 1
                    && (plant.freq_hz - spot.frequency_hz).abs() < 80.0
            });
            if bust {
                self.busted_n += 1;
            }
        }
    }

    fn row(self, name: &str, detail: &str) -> BenchRow {
        let n = self.planted.max(1) as f32;
        let rate = |count: usize, of: usize| {
            if of == 0 {
                0.0
            } else {
                count as f32 / of as f32
            }
        };
        BenchRow {
            scenario: name.into(),
            detail: detail.into(),
            stations: self.planted,
            cer: self.cer_sum / n,
            call_rate: self.copied as f32 / n,
            false_rate: rate(self.false_n, self.published),
            busted_rate: rate(self.busted_n, self.published),
            raw_false_rate: rate(self.raw_false, self.emitted),
            first_spot_sec: if self.firsts.is_empty() {
                None
            } else {
                Some(self.firsts.iter().sum::<f32>() / self.firsts.len() as f32)
            },
        }
    }
}

fn is_planted(planted: &[Plant], spot: &crate::spot::Spot) -> bool {
    planted.iter().any(|plant| {
        plant.call == spot.callsign && (plant.freq_hz - spot.frequency_hz).abs() < 80.0
    })
}

/// CER summed over the planted stations, how many had their call copied,
/// and when each call was first complete.
fn copy_score(planted: &[Plant], analysis: &crate::analyze::Analysis) -> (f32, usize, Vec<f32>) {
    let mut cer_sum = 0.0f32;
    let mut copied = 0usize;
    let mut firsts = Vec::new();
    for plant in planted {
        let channel = analysis.channels.iter().min_by(|a, b| {
            (a.frequency_hz - plant.freq_hz)
                .abs()
                .total_cmp(&(b.frequency_hz - plant.freq_hz).abs())
        });
        let Some(channel) = channel.filter(|ch| (ch.frequency_hz - plant.freq_hz).abs() < 55.0)
        else {
            cer_sum += 1.0;
            continue;
        };
        cer_sum += 1.0 - char_accuracy(&channel.text, &plant.text);
        let got = channel.callsigns.iter().any(|call| call == &plant.call)
            || channel
                .text
                .split_whitespace()
                .any(|word| word.eq_ignore_ascii_case(&plant.call));
        if got {
            copied += 1;
            if let Some(t) = first_copy(channel, &plant.call) {
                firsts.push(t);
            }
        }
    }
    (cer_sum, copied, firsts)
}

fn first_copy(channel: &crate::analyze::ChannelResult, call: &str) -> Option<f32> {
    let mut acc = String::new();
    for ch in &channel.chars {
        acc.push(ch.ch);
        if acc
            .split_whitespace()
            .any(|word| word.eq_ignore_ascii_case(call))
        {
            return Some(ch.time_sec);
        }
    }
    None
}

/// Markdown table of [`bench_rows`].
#[must_use]
pub fn bench_table() -> String {
    let mut out = String::from(
        "| Scenario | What it is | CER | Call copy | False spots | Busted spots | False before confirming | Time to first spot |\n| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |\n",
    );
    for row in bench_rows() {
        let first = row
            .first_spot_sec
            .map(|sec| format!("{sec:.2} s"))
            .unwrap_or_else(|| "—".into());
        out.push_str(&format!(
            "| {} | {} | {:.0}% | {:.0}% | {:.0}% | {:.0}% | {:.0}% | {first} |\n",
            row.scenario,
            row.detail,
            row.cer * 100.0,
            row.call_rate * 100.0,
            row.false_rate * 100.0,
            row.busted_rate * 100.0,
            row.raw_false_rate * 100.0,
            first = first,
        ));
    }
    out
}

/// Time one full-rate passband. `sample_rate` 192_000 is the wide case.
#[must_use]
pub fn bench_cpu(sample_rate: u32, seconds: f32) -> CpuRow {
    let nyquist = sample_rate as f32 * 0.45;
    let mut stations = Vec::new();
    let count = 16usize;
    for i in 0..count {
        let freq = 800.0 + (nyquist - 1600.0) * i as f32 / (count as f32 - 1.0);
        let call = ["W1AXXY", "K8AXLR", "N7AXZR", "K6AXSS", "NQ7X", "W8AXAA"][i % 6];
        stations.push(machine(
            &format!("CQ DE {call} {call} K"),
            freq,
            20.0 + (i as f32 % 5.0) * 4.0,
            snr_500(12.0, sample_rate),
            200 + i as u64,
        ));
    }
    let audio = render_audio(&stations, sample_rate, seconds, 0.02, 5);
    let opts = AnalyzeOptions {
        time_utc: Some("1200".into()),
        dial_khz: 14_000.0,
        max_channels: 32,
        ..AnalyzeOptions::default()
    };
    let started = Instant::now();
    let analysis = analyze_audio(&audio, sample_rate, &opts);
    let wall = started.elapsed().as_secs_f32();
    let channels = analysis.channels.len().max(1);
    CpuRow {
        sample_rate,
        audio_sec: seconds,
        wall_sec: wall,
        channels,
        cpu_ms_per_channel: wall * 1000.0 / channels as f32,
        realtime: seconds / wall.max(1e-6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_machine_copy_is_perfect() {
        let row = bench_rows()
            .into_iter()
            .find(|row| row.scenario == "clean")
            .unwrap();
        assert_eq!(row.call_rate, 1.0, "{row:?}");
        assert!(row.cer < 0.05, "{row:?}");
        assert_eq!(row.false_rate, 0.0, "{row:?}");
    }

    #[test]
    fn key_click_images_collapse_to_the_carrier() {
        let images = key_click_images();
        let audio = render_audio(&images, 8_000, 8.0, 0.02, 99);
        let opts = AnalyzeOptions {
            time_utc: Some("1200".into()),
            ..AnalyzeOptions::default()
        };
        let analysis = analyze_audio(&audio, 8_000, &opts);
        assert_eq!(analysis.channels.len(), 1, "{:?}", analysis.channels);
        assert!((analysis.channels[0].frequency_hz - 750.0).abs() < 20.0);
        assert_eq!(analysis.spots.len(), 1);
        assert_eq!(analysis.spots[0].callsign, "W1AXXY");
        let row = bench_rows()
            .into_iter()
            .find(|row| row.scenario == "ghosts")
            .unwrap();
        assert_eq!(row.call_rate, 1.0, "{row:?}");
        assert_eq!(row.false_rate, 0.0, "{row:?}");
    }
}
