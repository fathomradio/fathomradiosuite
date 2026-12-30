//! Measured detection and memory scanning on synthetic I/Q: the noise
//! floor and passband SNR are calibrated, and the scanner dwells, opens,
//! hangs, skips and follows retunes. No hardware or recording is involved.

use std::f64::consts::TAU;

use fathomsdr_core::{
    captures, Block, Demod, Iq, Memory, NoiseFloor, ReceiverConfig, ReceiverError, ScanConfig,
    ScanError, ScanEvent, Scanner, Squelch, VirtualReceiver,
};

const FS: f64 = 48_000.0;
const CENTER: f64 = 7_100_000.0;

/// Gaussian noise from a fixed seed (xorshift and Box–Muller).
struct Noise(u64);

impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }

    /// A complex sample with total power `power` (half in I, half in Q).
    fn sample(&mut self, power: f64) -> (f64, f64) {
        let r = (-2.0 * self.uniform().ln()).sqrt() * (power / 2.0).sqrt();
        let a = TAU * self.uniform();
        (r * a.cos(), r * a.sin())
    }
}

/// A carrier: offset from the capture centre, amplitude, and the seconds
/// it is keyed on.
#[derive(Clone, Copy)]
struct Carrier {
    offset: f64,
    amplitude: f64,
    on: (f64, f64),
}

fn capture(seconds: f64, noise_power: f64, carriers: &[Carrier], seed: u64) -> Vec<Iq> {
    let mut noise = Noise(seed);
    (0..(FS * seconds) as usize)
        .map(|n| {
            let t = n as f64 / FS;
            let (mut i, mut q) = noise.sample(noise_power);
            for c in carriers {
                if t >= c.on.0 && t < c.on.1 {
                    let phase = TAU * c.offset * t;
                    i += c.amplitude * phase.cos();
                    q += c.amplitude * phase.sin();
                }
            }
            [i as f32, q as f32]
        })
        .collect()
}

/// Cut samples into 4800-sample (100 ms) blocks of one capture.
fn blocks(samples: &[Iq], center: f64, first_sample: u64) -> Vec<Block> {
    samples
        .chunks(4800)
        .enumerate()
        .map(|(k, chunk)| Block {
            epoch: 0,
            start_sample: first_sample + (k * 4800) as u64,
            center_hz: Some(center),
            sample_rate: FS,
            utc_ns: None,
            gain_db: None,
            discontinuity: false,
            clipped: 0,
            samples: chunk.to_vec(),
        })
        .collect()
}

fn memory(label: &str, dial_hz: f64, demod: Demod, bandwidth_hz: f64) -> Memory {
    Memory {
        label: label.to_owned(),
        config: ReceiverConfig {
            dial_hz,
            bandwidth_hz,
            demod,
            audio_rate_hz: 8000.0,
        },
        lockout: false,
    }
}

/// Three AM memories at -15, 0 and +15 kHz.
fn three() -> Vec<Memory> {
    vec![
        memory("low", CENTER - 15_000.0, Demod::Am, 6000.0),
        memory("mid", CENTER, Demod::Am, 6000.0),
        memory("high", CENTER + 15_000.0, Demod::Am, 6000.0),
    ]
}

fn run(scanner: &mut Scanner, blocks: &[Block]) -> (Vec<ScanEvent>, Vec<f32>) {
    let mut events = Vec::new();
    let mut audio = Vec::new();
    for block in blocks {
        events.extend(scanner.process_block(block, &mut audio).unwrap());
    }
    (events, audio)
}

fn db(ratio: f64) -> f64 {
    10.0 * ratio.log10()
}

#[test]
fn noise_floor_reads_the_density_past_strong_carriers() {
    let power = 1e-4;
    let truth = power / FS;
    // Ten carriers 40 dB over the noise per Hz cover a few bins of 1024.
    let carriers: Vec<Carrier> = (0..10)
        .map(|k| Carrier {
            offset: -20_000.0 + 4100.0 * f64::from(k),
            amplitude: 0.05,
            on: (0.0, 10.0),
        })
        .collect();
    for (label, carriers) in [("noise", &[][..]), ("carriers", &carriers[..])] {
        let mut floor = NoiseFloor::new(FS);
        assert_eq!(floor.density(), None);
        floor.push(&capture(1.0, power, carriers, 7));
        let got = floor.density().expect("measured");
        let error = db(got / truth);
        assert!(error.abs() < 0.5, "{label}: {error:+.2} dB");
    }
    let mut floor = NoiseFloor::new(FS);
    floor.push(&capture(1.0, power, &[], 7));
    floor.reset();
    assert_eq!(floor.density(), None);
}

#[test]
fn passband_snr_is_calibrated() {
    // A carrier of power A² in noise of density N reads A² / (N × noise
    // bandwidth). Check both sidebands and AM, and the noise alone.
    let power = 1e-4;
    let density = power / FS;
    for (demod, bw, offset) in [
        (Demod::Am, 6000.0, 0.0),
        (Demod::Usb, 2700.0, 1000.0),
        (Demod::Lsb, 2700.0, -1000.0),
        (Demod::Cw { pitch_hz: 600.0 }, 500.0, 0.0),
    ] {
        let dial = CENTER - 10_000.0;
        let config = ReceiverConfig {
            dial_hz: dial,
            bandwidth_hz: bw,
            demod,
            audio_rate_hz: 8000.0,
        };
        let mut rx = VirtualReceiver::new(config, CENTER, FS).unwrap();
        let enbw = rx.noise_bandwidth_hz();
        assert!(
            enbw > 0.9 * bw && enbw < 1.3 * bw,
            "{demod:?}: noise bandwidth {enbw:.0} Hz for {bw} Hz"
        );
        let settle = rx.settle_samples() as usize;
        let mut audio = Vec::new();

        let noise = capture(2.0, power, &[], 11);
        rx.process(&noise[..settle], &mut audio);
        rx.take_power();
        rx.process(&noise[settle..], &mut audio);
        let quiet = rx.take_power().unwrap();
        let error = db(quiet / (density * enbw));
        assert!(error.abs() < 0.5, "{demod:?} noise: {error:+.2} dB");

        // 0.01 amplitude is 1e-4 power: 30.8 dB over 3 kHz of this noise.
        let tone = Carrier {
            offset: dial - CENTER + offset,
            amplitude: 0.01,
            on: (0.0, 10.0),
        };
        rx.reset();
        let signal = capture(2.0, power, &[tone], 12);
        rx.process(&signal[..settle], &mut audio);
        rx.take_power();
        rx.process(&signal[settle..], &mut audio);
        let loud = rx.take_power().unwrap();
        let expected = db((1e-4 + density * enbw) / (density * enbw));
        let mut floor = NoiseFloor::new(FS);
        floor.push(&signal);
        let snr = floor.snr_db(loud, enbw).unwrap();
        assert!(
            (snr - expected).abs() < 0.7,
            "{demod:?}: SNR {snr:.1} dB, expected {expected:.1}"
        );
    }
}

#[test]
fn squelch_has_hysteresis() {
    let mut squelch = Squelch::new(8.0, 5.0);
    assert_eq!(squelch.update(None), None);
    assert_eq!(squelch.update(Some(7.9)), None);
    assert_eq!(squelch.update(Some(8.0)), Some(true));
    assert_eq!(squelch.update(Some(5.5)), None);
    assert!(squelch.is_open());
    assert_eq!(squelch.update(None), None);
    assert_eq!(squelch.update(Some(4.9)), Some(false));
    assert_eq!(squelch.update(Some(7.0)), None);
    // A close threshold above the open one is lowered to it.
    assert_eq!(Squelch::new(6.0, 9.0).close_db, 6.0);
}

#[test]
fn scanner_stops_on_a_signal_and_moves_on_after_the_hang() {
    // The high memory's carrier is keyed from 1.0 s to 2.0 s, 20 dB over
    // the noise in its passband. The scan visits all three until then,
    // stops, hangs 0.5 s after the carrier ends, and resumes.
    let power = 1e-4;
    let keyed = Carrier {
        // Power 1.25e-3 over 2.08e-9 per Hz times about 6 kHz of noise
        // bandwidth.
        offset: 15_000.0,
        amplitude: 0.0354,
        on: (1.0, 2.0),
    };
    let samples = capture(4.0, power, &[keyed], 21);
    let config = ScanConfig {
        hang_s: 0.5,
        ..ScanConfig::default()
    };
    let mut scanner = Scanner::new(three(), config).unwrap();
    let (events, audio) = run(&mut scanner, &blocks(&samples, CENTER, 0));

    let tuned: Vec<(usize, f64)> = events
        .iter()
        .filter_map(|e| match e {
            ScanEvent::Tuned {
                memory, at_sample, ..
            } => Some((*memory, *at_sample as f64 / FS)),
            _ => None,
        })
        .collect();
    // Before the carrier the scan cycles in order.
    let before: Vec<usize> = tuned.iter().filter(|t| t.1 < 1.0).map(|t| t.0).collect();
    assert!(before.len() >= 6, "{tuned:?}");
    for (k, memory) in before.iter().enumerate() {
        assert_eq!(*memory, k % 3, "{tuned:?}");
    }

    let opened: Vec<&ScanEvent> = events
        .iter()
        .filter(|e| matches!(e, ScanEvent::Opened { .. }))
        .collect();
    assert_eq!(opened.len(), 1, "{events:?}");
    let ScanEvent::Opened {
        memory,
        at_sample,
        snr_db,
    } = opened[0]
    else {
        unreachable!()
    };
    assert_eq!(*memory, 2);
    let open_at = *at_sample as f64 / FS;
    // Within one full cycle of the carrier starting.
    assert!(open_at > 1.0 && open_at < 1.8, "opened at {open_at:.2} s");
    assert!(
        (snr_db - 20.0).abs() < 2.0,
        "SNR {snr_db:.1} dB, expected about 20"
    );

    let close_at = events
        .iter()
        .find_map(|e| match e {
            ScanEvent::Closed {
                memory: 2,
                at_sample,
            } => Some(*at_sample as f64 / FS),
            _ => None,
        })
        .expect("closed");
    assert!(
        close_at > 2.0 && close_at < 2.1,
        "closed at {close_at:.2} s"
    );
    // Nothing else is tuned while the carrier is up or during the hang.
    assert!(
        !tuned.iter().any(|t| t.1 > open_at && t.1 < close_at + 0.49),
        "{tuned:?}"
    );
    let resumed = tuned.iter().find(|t| t.1 > close_at).expect("scan resumed");
    assert_eq!(resumed.0, 0);
    assert!((resumed.1 - close_at - 0.5).abs() < 0.03, "{resumed:?}");

    // Audio only while open: about the second the carrier was up, at the
    // 12 kHz audio rate a 6 kHz AM passband needs.
    let open_s = audio.len() as f64 / 12_000.0;
    assert!(
        (open_s - (close_at - open_at)).abs() < 0.03,
        "{open_s:.2} s of audio"
    );
}

#[test]
fn quiet_memories_each_get_the_dwell() {
    let samples = capture(2.0, 1e-4, &[], 31);
    let config = ScanConfig::default();
    let mut scanner = Scanner::new(three(), config).unwrap();
    let (events, audio) = run(&mut scanner, &blocks(&samples, CENTER, 0));
    assert!(audio.is_empty());
    let times: Vec<f64> = events
        .iter()
        .map(|e| match e {
            ScanEvent::Tuned { at_sample, .. } => *at_sample as f64 / FS,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    // Each stop is the dwell plus the filters' settling time (6 kHz AM
    // settles in a few ms at 48 kS/s), measured in whole windows.
    let rx = VirtualReceiver::new(three()[0].config, CENTER, FS).unwrap();
    let settle = rx.settle_samples() as f64 / FS;
    for pair in times.windows(2) {
        let stop = pair[1] - pair[0];
        assert!(
            stop >= config.dwell_s + settle - 1e-9 && stop < config.dwell_s + settle + 0.03,
            "stop {stop:.3} s"
        );
    }
}

#[test]
fn locked_out_and_unavailable_memories_are_skipped() {
    let mut memories = three();
    memories[1].lockout = true;
    // 30 kHz up does not fit a 48 kS/s capture.
    memories.push(memory("far", CENTER + 30_000.0, Demod::Am, 6000.0));
    let samples = capture(2.0, 1e-4, &[], 41);
    let mut scanner = Scanner::new(memories, ScanConfig::default()).unwrap();
    let (events, _) = run(&mut scanner, &blocks(&samples, CENTER, 0));
    let tuned: Vec<usize> = events
        .iter()
        .filter_map(|e| match e {
            ScanEvent::Tuned { memory, .. } => Some(*memory),
            _ => None,
        })
        .collect();
    assert!(tuned.len() >= 6);
    assert!(tuned.iter().all(|&m| m == 0 || m == 2), "{tuned:?}");
    let unavailable: Vec<&ScanEvent> = events
        .iter()
        .filter(|e| matches!(e, ScanEvent::Unavailable { .. }))
        .collect();
    assert_eq!(unavailable.len(), 1, "reported once: {events:?}");
    assert!(matches!(
        unavailable[0],
        ScanEvent::Unavailable {
            memory: 3,
            error: ReceiverError::OutsideCapture { .. },
            ..
        }
    ));

    // Locking out the rest is refused; unlocking brings a memory back.
    assert_eq!(scanner.set_lockout(0, true), Ok(()));
    assert_eq!(scanner.set_lockout(3, true), Ok(()));
    assert_eq!(scanner.set_lockout(2, true), Err(ScanError::NoMemories));
    assert_eq!(scanner.set_lockout(1, false), Ok(()));
    assert_eq!(scanner.set_lockout(9, false), Err(ScanError::NoMemories));
}

#[test]
fn a_retune_restarts_the_floor_and_rechecks_memories() {
    let samples = capture(1.0, 1e-4, &[], 51);
    let mut memories = three();
    memories.push(memory("far", CENTER + 30_000.0, Demod::Am, 6000.0));
    let mut scanner = Scanner::new(memories, ScanConfig::default()).unwrap();
    let (first, _) = run(&mut scanner, &blocks(&samples, CENTER, 0));
    assert!(scanner.noise_density().is_some());
    assert_eq!(
        first
            .iter()
            .filter(|e| matches!(e, ScanEvent::Unavailable { memory: 3, .. }))
            .count(),
        1
    );

    // Retuned 20 kHz up: "far" now fits and "low" (35 kHz down) does not.
    let mut moved = blocks(&samples, CENTER + 20_000.0, 48_000);
    moved.truncate(1);
    let mut audio = Vec::new();
    let events = scanner.process_block(&moved[0], &mut audio).unwrap();
    assert_eq!(scanner.noise_density(), None, "floor restarts");
    let (rest, _) = run(
        &mut scanner,
        &blocks(&samples[4800..], CENTER + 20_000.0, 52_800),
    );
    let all: Vec<&ScanEvent> = events.iter().chain(&rest).collect();
    assert!(all
        .iter()
        .any(|e| matches!(e, ScanEvent::Tuned { memory: 3, .. })));
    assert!(all
        .iter()
        .any(|e| matches!(e, ScanEvent::Unavailable { memory: 0, .. })));
    assert!(!all
        .iter()
        .any(|e| matches!(e, ScanEvent::Tuned { memory: 0, .. })));
}

#[test]
fn bad_settings_are_refused() {
    let bad = |config: ScanConfig| Scanner::new(three(), config).err();
    let ok = ScanConfig::default();
    assert_eq!(bad(ok), None);
    assert_eq!(
        bad(ScanConfig {
            window_s: 0.0,
            ..ok
        }),
        Some(ScanError::Settings)
    );
    assert_eq!(
        bad(ScanConfig {
            dwell_s: f64::NAN,
            ..ok
        }),
        Some(ScanError::Settings)
    );
    assert_eq!(
        bad(ScanConfig {
            close_db: 9.0,
            ..ok
        }),
        Some(ScanError::Settings)
    );
    assert_eq!(
        Scanner::new(Vec::new(), ok).err(),
        Some(ScanError::NoMemories)
    );
    let mut locked = three();
    for m in &mut locked {
        m.lockout = true;
    }
    assert_eq!(Scanner::new(locked, ok).err(), Some(ScanError::NoMemories));

    let mut scanner = Scanner::new(three(), ok).unwrap();
    let mut block = blocks(&capture(0.1, 1e-4, &[], 1), CENTER, 0).remove(0);
    block.center_hz = None;
    assert_eq!(
        scanner.process_block(&block, &mut Vec::new()),
        Err(ScanError::UnknownCenter)
    );
}

fn wanted(dial_hz: f64, bandwidth_hz: f64, demod: Demod) -> Memory {
    Memory {
        label: format!("{dial_hz}"),
        config: ReceiverConfig {
            dial_hz,
            bandwidth_hz,
            demod,
            audio_rate_hz: 8_000.0,
        },
        lockout: false,
    }
}

#[test]
fn memories_far_apart_are_put_into_as_few_captures_as_hold_them() {
    let mut memories = vec![
        wanted(14_074_000.0, 3_000.0, Demod::Usb),
        wanted(7_030_000.0, 500.0, Demod::Cw { pitch_hz: 600.0 }),
        wanted(7_200_000.0, 2_700.0, Demod::Lsb),
        wanted(7_900_000.0, 6_000.0, Demod::Am),
        wanted(21_000_000.0, 500.0, Demod::Cw { pitch_hz: 600.0 }),
    ];
    memories[4].lockout = true;
    let rate = 250_000.0;
    let found = captures(&memories, rate).unwrap();
    let held: Vec<_> = found.iter().map(|(_, held)| held.clone()).collect();
    assert_eq!(held, [vec![1, 2], vec![3], vec![0]]);
    for (center, held) in &found {
        for &m in held {
            let c = memories[m].config;
            let off = (c.dial_hz - center).abs();
            assert!(off + c.bandwidth_hz <= 0.45 * rate, "{center}: {c:?}");
            // Not on the center either.
            assert!(off > c.bandwidth_hz, "{center}: {c:?}");
            assert!(VirtualReceiver::new(c, *center, rate).is_ok());
        }
    }
    memories.push(wanted(1e8, 230_000.0, Demod::Fm { deviation_hz: 75e3 }));
    assert_eq!(captures(&memories, rate), Err(5));
}

#[test]
fn a_scan_can_wait_until_the_noise_is_known() {
    // Shorter than the noise takes to measure, so it is passed over unheard.
    let quick = ScanConfig {
        dwell_s: 0.02,
        ..ScanConfig::default()
    };
    let waits = ScanConfig {
        wait_for_floor: true,
        ..quick
    };
    let rate = 1_024_000.0;
    let step = std::f64::consts::TAU * 100_000.0 / rate;
    let samples: Vec<Iq> = (0..400_000)
        .map(|n| {
            let (q, i) = (step * f64::from(n)).sin_cos();
            // Something like noise, the same each time.
            let hiss = f64::from(n).mul_add(12.989_8, 78.233).sin() * 43_758.545_3;
            let other = f64::from(n).mul_add(39.346, 11.135).sin() * 43_758.545_3;
            [
                (0.3 * i + 0.02 * (hiss.fract())) as f32,
                (0.3 * q + 0.02 * (other.fract())) as f32,
            ]
        })
        .collect();
    // As they come from a receiver, a little at a time.
    let blocks: Vec<Block> = samples
        .chunks(4_096)
        .enumerate()
        .map(|(n, samples)| Block {
            epoch: 0,
            start_sample: n as u64 * 4_096,
            center_hz: Some(7_000_000.0),
            sample_rate: rate,
            utc_ns: None,
            gain_db: None,
            discontinuity: n == 0,
            clipped: 0,
            samples: samples.to_vec(),
        })
        .collect();
    let first = |config| {
        let memories = vec![
            wanted(7_100_000.0, 500.0, Demod::Cw { pitch_hz: 600.0 }),
            wanted(7_200_000.0, 500.0, Demod::Cw { pitch_hz: 600.0 }),
        ];
        let mut scanner = Scanner::new(memories, config).unwrap();
        let mut events = Vec::new();
        for block in &blocks {
            events.extend(scanner.process_block(block, &mut Vec::new()).unwrap());
        }
        events.into_iter().find_map(|event| match event {
            ScanEvent::Tuned { memory: 1, .. } => Some(false),
            ScanEvent::Opened { memory, .. } => Some(memory == 0),
            _ => None,
        })
    };
    assert_eq!(first(quick), Some(false));
    assert_eq!(first(waits), Some(true));
}
