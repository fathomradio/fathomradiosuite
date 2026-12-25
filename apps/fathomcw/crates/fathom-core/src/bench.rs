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
    /// Lowest and highest character error rate of the single runs the mean
    /// is taken over (one run per call, or per call and fade phase).
    pub cer_range: (f32, f32),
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

/// The calls each scenario is run over. A row reports the mean over all of
/// them, so a score does not hang on where one call's letters fall.
const CALLS: [&str; 4] = ["W1AMXY", "K8AXLR", "K1ABC", "N7AMQX"];

/// Every scenario the results table reports, in a fixed order.
#[must_use]
pub fn bench_rows() -> Vec<BenchRow> {
    let rate = 8_000;
    let seconds = 10.0;
    let cq = |freq: f32, wpm: f32, snr: f32| {
        move |call: &str, _: usize| one(&format!("CQ DE {call} K"), freq, wpm, snr, rate)
    };
    let mut rows = vec![
        run_calls(
            "clean",
            "+18 dB, 22 WPM machine",
            rate,
            seconds,
            cq(1200.0, 22.0, 18.0),
            false,
            false,
        ),
        run_calls(
            "weak-0",
            "0 dB in 500 Hz",
            rate,
            seconds,
            cq(1200.0, 22.0, 0.0),
            false,
            false,
        ),
        run_calls(
            "weak-8",
            "-8 dB in 500 Hz",
            rate,
            seconds,
            cq(1200.0, 22.0, -8.0),
            false,
            false,
        ),
        run_calls(
            "weak-15",
            "-15 dB in 500 Hz",
            rate,
            seconds,
            cq(1200.0, 22.0, -15.0),
            false,
            false,
        ),
        run_calls(
            "speed-10",
            "10 WPM, +8 dB",
            rate,
            14.0,
            |call: &str, _: usize| one(&format!("DE {call} K"), 900.0, 10.0, 8.0, rate),
            false,
            false,
        ),
        run_calls(
            "speed-50",
            "50 WPM, +8 dB",
            rate,
            8.0,
            cq(1500.0, 50.0, 8.0),
            false,
            false,
        ),
        hand_row(rate, 14.0),
        qsb_row(rate, 14.0),
        run_calls(
            "qrn",
            "+10 dB plus 8 static crashes/s",
            rate,
            seconds,
            cq(1000.0, 18.0, 10.0),
            false,
            true,
        ),
        run_calls(
            "qrm-70",
            "two calls 70 Hz apart, +6 dB",
            rate,
            seconds,
            |call: &str, k: usize| {
                let other = CALLS[(k + 1) % CALLS.len()];
                vec![
                    machine(&fmt_cq(call), 1000.0, 24.0, snr_500(6.0, rate), 11),
                    machine(&fmt_cq(other), 1070.0, 28.0, snr_500(6.0, rate), 12),
                ]
            },
            false,
            false,
        ),
        run_calls(
            "chirp",
            "45 Hz drift and key clicks, +8 dB",
            rate,
            seconds,
            |call: &str, _: usize| {
                let mut chirpy = one(&format!("CQ DE {call} K"), 1400.0, 26.0, 8.0, rate);
                chirpy[0].chirp_hz = 45.0;
                chirpy[0].clicks = true;
                chirpy
            },
            false,
            false,
        ),
        run_calls(
            "pileup",
            "six contest exchanges, -4 to +10 dB",
            rate,
            12.0,
            |_: &str, k: usize| pileup(rate, k),
            false,
            false,
        ),
    ];
    rows.extend(weak_rows(rate, seconds));
    rows.push(ghost_row());
    rows
}

/// Ten tones, one fist. Only the 750 Hz carrier is a station.
fn ghost_row() -> BenchRow {
    let mut tally = Tally::default();
    for call in CALLS {
        let mut images = key_click_images();
        let text = format!("CQ DE {call} {call} K");
        for image in &mut images {
            image.text.clone_from(&text);
        }
        let audio = render_audio(&images, 8_000, 8.0, 0.02, 99);
        let opts = AnalyzeOptions {
            time_utc: Some("1200".into()),
            dial_khz: 7_000.0,
            max_channels: 24,
            ..AnalyzeOptions::default()
        };
        let analysis = analyze_audio(&audio, 8_000, &opts);
        let plant = Plant {
            call: call.into(),
            text,
            freq_hz: 750.0,
        };
        tally.add(&[plant], &analysis, &[]);
    }
    tally.row("ghosts", "one carrier plus nine key-click images")
}

fn one(text: &str, freq: f32, wpm: f32, snr_db: f32, rate: u32) -> Vec<Station> {
    vec![machine(text, freq, wpm, snr_500(snr_db, rate), 3)]
}

fn fmt_cq(call: &str) -> String {
    format!("CQ TEST DE {call} {call}")
}

/// Six stations: three calling CQ, three answering. `turn` rotates which
/// call sits in which slot, so each call gets each level and fist in turn.
fn pileup(rate: u32, turn: usize) -> Vec<Station> {
    let calls = ["W1AMXY", "K8AXLR", "N7AXZR", "K6AXSS", "N7AMQX", "W8IXAA"];
    let call = |slot: usize| calls[(slot + turn) % calls.len()];
    let specs = [
        (
            format!("CQ TEST DE {}", call(0)),
            600.0,
            28.0,
            10.0,
            Fist::Machine,
        ),
        (
            format!("{} DE {} 599 5", call(0), call(1)),
            980.0,
            32.0,
            4.0,
            Fist::Paddle,
        ),
        (
            format!("CQ TEST DE {}", call(2)),
            1400.0,
            22.0,
            0.0,
            Fist::Straight,
        ),
        (
            format!("{} DE {} 599 10", call(2), call(3)),
            1750.0,
            36.0,
            8.0,
            Fist::Machine,
        ),
        (
            format!("CQ TEST DE {}", call(4)),
            2100.0,
            18.0,
            -4.0,
            Fist::Paddle,
        ),
        (
            format!("{} DE {} 599 15", call(4), call(5)),
            2500.0,
            30.0,
            6.0,
            Fist::Machine,
        ),
    ];
    specs
        .into_iter()
        .enumerate()
        .map(|(i, (text, freq, wpm, snr, fist))| {
            let mut station = machine(&text, freq, wpm, snr_500(snr, rate), 40 + i as u64);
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

/// One scenario run once per call in [`CALLS`]; `build` makes the stations
/// for a call and its turn. With `prior`, the call is in the prior list.
fn run_calls(
    name: &str,
    detail: &str,
    rate: u32,
    seconds: f32,
    build: impl Fn(&str, usize) -> Vec<Station>,
    prior: bool,
    qrn: bool,
) -> BenchRow {
    let mut tally = Tally::default();
    for (k, call) in CALLS.into_iter().enumerate() {
        let stations = build(call, k);
        let prior: Vec<String> = if prior { vec![call.into()] } else { Vec::new() };
        let mut audio = render_audio(&stations, rate, seconds, 0.02, 99);
        if qrn {
            add_qrn(&mut audio, rate, 8.0, 77);
        }
        let opts = AnalyzeOptions {
            time_utc: Some("1200".into()),
            dial_khz: 7_000.0,
            max_channels: 24,
            prior: prior.clone(),
            ..AnalyzeOptions::default()
        };
        let analysis = analyze_audio(&audio, rate, &opts);
        tally.add(&plants(&stations), &analysis, &prior);
    }
    tally.row(name, detail)
}

/// A straight key over four calls and four hands, so the score does not hang
/// on one slip of one hand. The clip is long enough for the whole message.
fn hand_row(rate: u32, seconds: f32) -> BenchRow {
    let mut tally = Tally::default();
    for call in CALLS {
        for hand in 0..4 {
            let text = format!("CQ DE {call} K");
            let mut station = machine(&text, 1100.0, 16.0, snr_500(8.0, rate), 3 + 17 * hand);
            station.fist = Fist::Straight;
            let stations = [station];
            let audio = render_audio(&stations, rate, seconds, 0.02, 99 + hand);
            let opts = AnalyzeOptions {
                time_utc: Some("1200".into()),
                dial_khz: 7_000.0,
                max_channels: 24,
                ..AnalyzeOptions::default()
            };
            tally.add(&plants(&stations), &analyze_audio(&audio, rate, &opts), &[]);
        }
    }
    tally.row("hand", "straight key, 16 WPM, +8 dB; 4 calls x 4 hands")
}

/// Stations near the noise, over four calls and twenty stretches of noise. One
/// stretch decides what is copied there, so a few runs say nothing.
fn weak_rows(rate: u32, seconds: f32) -> Vec<BenchRow> {
    let row = |name: &str, detail: &str, snr: f32, sendings: usize, known: bool| {
        let mut tally = Tally::default();
        for call in CALLS {
            let text = format!("CQ DE {}K", format!("{call} ").repeat(sendings));
            let prior: Vec<String> = known.then(|| call.into()).into_iter().collect();
            for noise in 0..20 {
                let stations = one(&text, 1200.0, 22.0, snr, rate);
                let seconds = seconds + 4.0 * (sendings - 1) as f32;
                let audio = render_audio(&stations, rate, seconds, 0.02, 99 + noise);
                let opts = AnalyzeOptions {
                    time_utc: Some("1200".into()),
                    dial_khz: 7_000.0,
                    max_channels: 24,
                    prior: prior.clone(),
                    ..AnalyzeOptions::default()
                };
                let analysis = analyze_audio(&audio, rate, &opts);
                tally.add(&plants(&stations), &analysis, &prior);
            }
        }
        tally.row(name, detail)
    };
    vec![
        row(
            "weak-2",
            "-2 dB, the call once; 4 calls x 20 noises",
            -2.0,
            1,
            false,
        ),
        row("weak-4", "-4 dB, the call once; 80 runs", -4.0, 1, false),
        row(
            "weak-4-twice",
            "-4 dB, the call twice; 80 runs",
            -4.0,
            2,
            false,
        ),
        row("weak-6", "-6 dB, the call once; 80 runs", -6.0, 1, false),
        row(
            "weak-6-twice",
            "-6 dB, the call twice; 80 runs",
            -6.0,
            2,
            false,
        ),
        row(
            "weak-6-master",
            "-6 dB, the call once and in the prior; 80 runs",
            -6.0,
            1,
            true,
        ),
    ]
}

/// The fading scenario over four calls and four points in the fade cycle,
/// so the score does not hang on where one call's letters fall in the fade.
/// Each call is sent twice, as a station calling CQ does, and the clip is
/// long enough for both.
fn qsb_row(rate: u32, seconds: f32) -> BenchRow {
    let mut tally = Tally::default();
    for (k, call) in ["N7AMQX", "K1ABC", "W9AXYZ", "K9DXTE"]
        .into_iter()
        .enumerate()
    {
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
    run_cers: Vec<f32>,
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
        self.run_cers.push(cer_sum / planted.len().max(1) as f32);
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
            cer_range: self
                .run_cers
                .iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &c| {
                    (lo.min(c), hi.max(c))
                }),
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
        "| Scenario | What it is | CER | CER range | Call copy | False spots | Busted spots | False before confirming | Time to first spot |\n| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n",
    );
    for row in bench_rows() {
        let first = row
            .first_spot_sec
            .map(|sec| format!("{sec:.2} s"))
            .unwrap_or_else(|| "—".into());
        out.push_str(&format!(
            "| {} | {} | {:.0}% | {:.0}–{:.0}% | {:.0}% | {:.0}% | {:.0}% | {:.0}% | {first} |\n",
            row.scenario,
            row.detail,
            row.cer * 100.0,
            row.cer_range.0 * 100.0,
            row.cer_range.1 * 100.0,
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
        let call = ["W1AMXY", "K8AXLR", "N7AXZR", "K6AXSS", "N7AMQX", "W8IXAA"][i % 6];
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
    #[ignore = "release benchmark for 8 kHz streaming copy"]
    fn live_monitor_accuracy() {
        use crate::{Monitor, MonitorConfig};
        const RATE: u32 = 8000;
        const SECONDS: f32 = 14.0;
        let message = "CQ DE W1AMXY W1AMXY K";
        let expected = message.replace(' ', "");
        for (name, snr, fist, spacing) in [
            ("clean", 18.0, Fist::Machine, 1.0),
            ("straight", 3.0, Fist::Straight, 1.0),
            ("rough10", 10.0, Fist::Straight, 1.0),
            ("rough20", 20.0, Fist::Straight, 1.0),
            ("tight10", 10.0, Fist::Straight, 0.6),
            ("tight20", 20.0, Fist::Straight, 0.6),
            ("qsb", 10.0, Fist::Machine, 1.0),
            ("deep", 10.0, Fist::Machine, 1.0),
            ("static", 10.0, Fist::Machine, 1.0),
        ] {
            let mut errors = 0;
            let mut elapsed = 0.0;
            for seed in 1..=4 {
                let mut station = Station::new(message, 750.0, 26.0, snr_500(snr, RATE));
                station.seed = seed;
                station.fist = fist;
                station.spacing = spacing;
                if name == "qsb" || name == "deep" {
                    station.qsb_depth = if name == "deep" { 0.95 } else { 0.75 };
                    station.qsb_hz = 0.6;
                    station.qsb_phase = seed as f32 * std::f32::consts::FRAC_PI_2;
                }
                let mut audio = render_audio(&[station], RATE, SECONDS, 0.02, seed + 80);
                if name == "static" {
                    add_qrn(&mut audio, RATE, 8.0, seed + 40);
                }
                let mut monitor = Monitor::new(MonitorConfig::audio(RATE));
                let mut copy = String::new();
                let start = Instant::now();
                for block in audio.chunks(800) {
                    let update = monitor.push_real(block);
                    if let Some(channel) = update
                        .channels
                        .iter()
                        .filter(|ch| (ch.frequency_hz - 750.0).abs() < 25.0)
                        .min_by(|a, b| {
                            (a.frequency_hz - 750.0)
                                .abs()
                                .total_cmp(&(b.frequency_hz - 750.0).abs())
                        })
                    {
                        copy.clone_from(&channel.text);
                    }
                }
                elapsed += start.elapsed().as_secs_f32();
                errors += levenshtein(&expected, &copy.replace(' ', ""));
                if std::env::var_os("FATHOM_BENCH_COPY").is_some() {
                    println!("  {name} seed {seed}: {copy:?}");
                }
            }
            let cer = 100.0 * errors as f32 / (4 * expected.len()) as f32;
            println!(
                "{name} CER {cer:.2}% wall/audio {:.2}%",
                elapsed * 100.0 / (4.0 * SECONDS)
            );
            if name == "clean" {
                assert!(cer < 15.0);
            }
        }
    }

    /// The copy the streaming monitor shows for the channel nearest 750 Hz
    /// once all the audio is in, and the seconds it took.
    fn monitor_copy(audio: &[f32], rate: u32) -> (String, f32) {
        use crate::{Monitor, MonitorConfig};
        let mut monitor = Monitor::new(MonitorConfig::audio(rate));
        let mut copy = String::new();
        let start = Instant::now();
        for block in audio.chunks(rate as usize / 10) {
            let update = monitor.push_real(block);
            if let Some(channel) = update
                .channels
                .iter()
                .filter(|ch| (ch.frequency_hz - 750.0).abs() < 25.0)
                .min_by(|a, b| {
                    (a.frequency_hz - 750.0)
                        .abs()
                        .total_cmp(&(b.frequency_hz - 750.0).abs())
                })
            {
                copy.clone_from(&channel.text);
            }
        }
        (copy, start.elapsed().as_secs_f32())
    }

    #[test]
    #[ignore = "release benchmark: streaming copy over more calls, fades and fists"]
    fn live_monitor_wide() {
        // Six calls at 24 to 29 WPM, each with the fade starting at two
        // phases, and 16 s of audio so several seconds of noise follow the
        // message. One letter is under 1% of a row, so a row moves only
        // when the decoder does.
        // `FATHOM_BENCH_SHIFT` gives other noise, speeds and fades, to check
        // that a change is not fitted to these.
        let shift: u64 = std::env::var("FATHOM_BENCH_SHIFT")
            .ok()
            .and_then(|shift| shift.parse().ok())
            .unwrap_or(0);
        const RATE: u32 = 8000;
        const SECONDS: f32 = 16.0;
        const WIDE_CALLS: [&str; 6] = ["W1AMXY", "K8AXLR", "N7AMQX", "K6AXSS", "W8IXAA", "K1ABC"];
        // name, SNR in 500 Hz, fist, spacing, fade Hz, fade depth
        let cases: [(&str, f32, Fist, f32, f32, f32); 10] = [
            ("fade 0.3 Hz 75% +10", 10.0, Fist::Machine, 1.0, 0.3, 0.75),
            ("fade 0.6 Hz 75% +10", 10.0, Fist::Machine, 1.0, 0.6, 0.75),
            ("fade 1.0 Hz 75% +10", 10.0, Fist::Machine, 1.0, 1.0, 0.75),
            ("fade 0.6 Hz 90% +10", 10.0, Fist::Machine, 1.0, 0.6, 0.90),
            (
                "straight fade 0.6 Hz 75% +10",
                10.0,
                Fist::Straight,
                1.0,
                0.6,
                0.75,
            ),
            ("fade 0.5 Hz 60% +6", 6.0, Fist::Machine, 1.0, 0.5, 0.60),
            (
                "straight 0.6 spacing +15",
                15.0,
                Fist::Straight,
                0.6,
                0.0,
                0.0,
            ),
            (
                "straight 0.7 spacing +8",
                8.0,
                Fist::Straight,
                0.7,
                0.0,
                0.0,
            ),
            ("straight +3", 3.0, Fist::Straight, 1.0, 0.0, 0.0),
            ("machine 0 dB", 0.0, Fist::Machine, 1.0, 0.0, 0.0),
        ];
        let row = |(name, snr, fist, spacing, qsb_hz, depth): (&str, f32, Fist, f32, f32, f32)| {
            let (mut errors, mut chars, mut seconds) = (0, 0, 0.0);
            for (i, call) in WIDE_CALLS.iter().enumerate() {
                for phase in 0..2u64 {
                    let message = format!("CQ DE {call} {call} K");
                    let expected = message.replace(' ', "");
                    let seed = 1 + i as u64 * 2 + phase + shift;
                    let step = (i as u64 + shift / 100) % 6;
                    let wpm = 24.0 + step as f32 + (shift % 7) as f32 * 0.3;
                    let mut station = Station::new(&message, 750.0, wpm, snr_500(snr, RATE));
                    station.seed = seed;
                    station.fist = fist;
                    station.spacing = spacing;
                    station.qsb_hz = qsb_hz;
                    station.qsb_depth = depth;
                    station.qsb_phase =
                        phase as f32 * std::f32::consts::PI + (shift % 5) as f32 * 0.7;
                    let audio = render_audio(&[station], RATE, SECONDS, 0.02, seed + 80);
                    let (copy, elapsed) = monitor_copy(&audio, RATE);
                    errors += levenshtein(&expected, &copy.replace(' ', ""));
                    chars += expected.len();
                    seconds += elapsed;
                    if std::env::var_os("FATHOM_BENCH_COPY").is_some() {
                        println!("  {name} {call} phase {phase}: {copy:?}");
                    }
                }
            }
            println!("{name}: CER {:.1}%", 100.0 * errors as f32 / chars as f32);
            (errors, chars, seconds)
        };
        // The rows are independent, so they share the processors. The time is
        // then only a rough guide; `live_monitor_accuracy` measures it alone.
        let next = std::sync::atomic::AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let totals: Vec<(usize, usize, f32)> = std::thread::scope(|scope| {
            let work = || {
                let mut done = Vec::new();
                loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(case) = cases.get(at) else {
                        return done;
                    };
                    done.push(row(*case));
                }
            };
            let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap())
                .collect()
        });
        let errors: usize = totals.iter().map(|total| total.0).sum();
        let chars: usize = totals.iter().map(|total| total.1).sum();
        let seconds: f32 = totals.iter().map(|total| total.2).sum();
        let audio = SECONDS * (cases.len() * WIDE_CALLS.len() * 2) as f32;
        println!(
            "all: CER {:.2}% wall/audio {:.2}%",
            100.0 * errors as f32 / chars as f32,
            100.0 * seconds / audio
        );
    }

    #[test]
    #[ignore = "release benchmark: fades that last longer than a call"]
    fn live_monitor_slow_fades() {
        const RATE: u32 = 8000;
        const SECONDS: f32 = 66.0;
        let rows = [
            (0.0, 0.0),
            (0.03, 0.75),
            (0.03, 0.9),
            (0.06, 0.75),
            (0.06, 0.9),
            (0.12, 0.75),
            (0.12, 0.9),
        ];
        crate::workers::each(rows.len(), |row| {
            let (hz, depth): (f32, f32) = rows[row];
            let (mut errors, mut chars) = (0, 0);
            for (i, call) in CALLS.iter().enumerate() {
                for phase in 0..2u64 {
                    let message =
                        format!("{} K", vec![format!("CQ DE {call} {call}"); 6].join(" "));
                    let expected = message.replace(' ', "");
                    let seed = 500 + i as u64 * 2 + phase;
                    let mut station =
                        Station::new(&message, 750.0, 24.0 + i as f32, snr_500(10.0, RATE));
                    station.seed = seed;
                    station.qsb_hz = hz;
                    station.qsb_depth = depth;
                    station.qsb_phase = phase as f32 * std::f32::consts::PI;
                    let audio = render_audio(&[station], RATE, SECONDS, 0.02, seed + 80);
                    let (copy, _) = monitor_copy(&audio, RATE);
                    errors += levenshtein(&expected, &copy.replace(' ', ""));
                    chars += expected.len();
                    if std::env::var_os("FATHOM_BENCH_COPY").is_some() {
                        println!("  {hz} {depth} {phase}: {copy:?}");
                    }
                }
            }
            println!(
                "fade {hz} Hz {:.0}%: CER {:.1}%",
                depth * 100.0,
                100.0 * errors as f32 / chars as f32
            );
        });
    }

    #[test]
    #[ignore = "release benchmark: decoding time of a busy band and of pairs"]
    fn live_load() {
        use crate::{Monitor, MonitorConfig};
        const RATE: u32 = 8000;
        const SECONDS: f32 = 30.0;
        let eight: Vec<Station> = (0..8)
            .map(|k| {
                let call = CALLS[k % 4];
                let text = vec![format!("CQ DE {call} {call} K"); 4].join(" ");
                let snr = snr_500(2.0 + (k as f32 * 6.0) / 7.0, RATE);
                machine(
                    &text,
                    500.0 + 310.0 * k as f32,
                    20.0 + k as f32,
                    snr,
                    k as u64,
                )
            })
            .collect();
        let mut pairs = eight.clone();
        for (k, st) in pairs.iter_mut().enumerate() {
            st.freq_hz = 600.0 + 500.0 * (k / 2) as f32 + 18.0 * (k % 2) as f32;
            st.snr_db = snr_500(if k % 2 == 0 { 17.0 } else { 9.0 }, RATE);
        }
        for (name, stations) in [("eight stations", eight), ("four close pairs", pairs)] {
            let audio = render_audio(&stations, RATE, SECONDS, 0.02, 5);
            let mut monitor = Monitor::new(MonitorConfig::audio(RATE));
            let start = Instant::now();
            let (mut channels, mut spots) = (0, std::collections::BTreeSet::new());
            for block in audio.chunks(800) {
                let update = monitor.push_real(block);
                channels = update.channels.len();
                spots.extend(update.spots.into_iter().map(|s| s.callsign));
            }
            let took = start.elapsed().as_secs_f32();
            println!(
                "{name}: load {:.3}, {channels} channels, spots {spots:?}",
                took / SECONDS
            );
        }
    }

    #[test]
    #[ignore = "release benchmark: two stations close in frequency"]
    fn two_stations_close_together() {
        const RATE: u32 = 8000;
        for apart in [10.0, 15.0, 20.0, 30.0, 40.0, 60.0] {
            for louder in [0.0, 6.0, 12.0] {
                let (mut first, mut second, mut wrong) = (0, 0, 0);
                for turn in 0..8usize {
                    let calls = [CALLS[turn % 4], CALLS[(turn + 1 + turn / 4) % 4]];
                    let stations = [
                        (0, 750.0, 25.0, 9.0 + louder),
                        (1, 750.0 + apart, 21.0, 9.0),
                    ]
                    .map(|(n, freq, wpm, snr)| {
                        machine(
                            &format!("CQ DE {} {} K", calls[n], calls[n]),
                            freq,
                            wpm + turn as f32 * 0.4,
                            snr_500(snr, RATE),
                            (700 + turn * 2 + n) as u64,
                        )
                    });
                    let audio = render_audio(&stations, RATE, 14.0, 0.02, 900 + turn as u64);
                    let analysis = analyze_audio(&audio, RATE, &AnalyzeOptions::default());
                    let text: Vec<&str> =
                        analysis.channels.iter().map(|c| c.text.as_str()).collect();
                    first += usize::from(text.iter().any(|t| t.contains(calls[0])));
                    second += usize::from(text.iter().any(|t| t.contains(calls[1])));
                    wrong += analysis
                        .spots
                        .iter()
                        .filter(|s| !calls.contains(&s.callsign.as_str()))
                        .count();
                    if std::env::var_os("FATHOM_BENCH_COPY").is_some() {
                        println!(
                            "  {apart} {louder} {calls:?}: {text:?} {:?}",
                            analysis
                                .spots
                                .iter()
                                .map(|s| &s.callsign)
                                .collect::<Vec<_>>()
                        );
                    }
                }
                println!("{apart} Hz, +{louder} dB: louder {first}/8, other {second}/8, wrong spots {wrong}");
            }
        }
    }

    #[test]
    fn a_hurried_fist_keeps_its_letters_apart() {
        const RATE: u32 = 8000;
        let mut copied = 0;
        for seed in 1..=12 {
            let mut station =
                Station::new("CQ DE W1AMXY W1AMXY K", 750.0, 26.0, snr_500(20.0, RATE));
            station.seed = seed;
            station.fist = Fist::Straight;
            station.spacing = 0.6;
            let audio = render_audio(&[station], RATE, 14.0, 0.02, seed + 80);
            let opts = AnalyzeOptions {
                time_utc: Some("1200".into()),
                ..AnalyzeOptions::default()
            };
            let analysis = analyze_audio(&audio, RATE, &opts);
            let text = analysis
                .channels
                .iter()
                .find(|ch| (ch.frequency_hz - 750.0).abs() < 25.0)
                .map(|ch| ch.text.clone())
                .unwrap_or_default();
            let words: Vec<&str> = text.split_whitespace().collect();
            if words.contains(&"W1AMXY") {
                copied += 1;
            }
        }
        // Without the sender's own gap splits, 4 of these 12 copy the call.
        assert!(copied >= 6, "{copied} of 12 calls copied");
    }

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
        assert_eq!(analysis.spots[0].callsign, "W1AMXY");
        let row = bench_rows()
            .into_iter()
            .find(|row| row.scenario == "ghosts")
            .unwrap();
        assert_eq!(row.call_rate, 1.0, "{row:?}");
        assert_eq!(row.false_rate, 0.0, "{row:?}");
    }
}
