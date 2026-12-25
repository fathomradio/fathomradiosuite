//! 9600 baud packet through the channel of an FM receiver, with the radio off
//! tune as Doppler leaves it, and data that is not packet.

use std::f64::consts::{PI, TAU};

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::packet::audio::{PacketDemodulator, PacketEncoder, PacketSpeed};

const RATE: SampleRate = SampleRate::HZ_48K;
const HZ: f64 = 48_000.0;
/// Peak deviation of 9600 baud FSK, Hz.
const DEVIATION: f64 = 3_000.0;
const BEACON: &str = "N0CALL-9>APZ001,WIDE1-1,WIDE2-1:!4130.00N/07300.00W>mobile in FN31\n";

fn noise(mut seed: u64) -> impl FnMut() -> f64 {
    move || {
        let mut uniform = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        (-2.0 * (1.0 - uniform()).ln()).sqrt() * (TAU * uniform()).cos()
    }
}

/// `level` (peak 0.5) sent by FM and received `off` Hz off tune, with a
/// carrier of `cn` dB over the noise in 1 Hz, through a channel that passes
/// `half` Hz on each side and stops another half of that further out.
fn through_fm(level: &[f32], off: f64, cn: f64, half: f64) -> Vec<f32> {
    let sigma = (HZ / 10f64.powf(cn / 10.0) / 2.0).sqrt();
    let mut random = noise(7);
    let mut phase = 0.0_f64;
    let sent: Vec<(f64, f64)> = level
        .iter()
        .map(|s| {
            phase = (phase + (off + 2.0 * DEVIATION * f64::from(*s)) / HZ).fract();
            let (sin, cos) = (TAU * phase).sin_cos();
            (cos + sigma * random(), sin + sigma * random())
        })
        .collect();
    let (cut, count) = (1.25 * half / HZ, (4.0 * HZ / (0.5 * half)) as usize | 1);
    let taps: Vec<f64> = (0..count)
        .map(|n| {
            let t = n as f64 - (count / 2) as f64;
            let x = 2.0 * cut * t;
            let sinc = if t == 0.0 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let place = TAU * n as f64 / (count - 1) as f64;
            2.0 * cut * sinc * (0.42 - 0.5 * place.cos() + 0.08 * (2.0 * place).cos())
        })
        .collect();
    let mut last = (0.0, 0.0);
    sent.windows(count)
        .map(|w| {
            let now = (w.iter().zip(&taps)).fold((0.0, 0.0), |sum, (s, tap)| {
                (sum.0 + tap * s.0, sum.1 + tap * s.1)
            });
            let step = (now.1 * last.0 - now.0 * last.1).atan2(now.0 * last.0 + now.1 * last.1);
            last = now;
            (step * HZ / TAU / DEVIATION) as f32
        })
        .collect()
}

fn beacons(count: usize) -> Vec<f32> {
    let mut pcm = vec![0.0; 1_234];
    for _ in 0..count {
        PacketEncoder::new(PacketSpeed::Fsk9600)
            .encode(BEACON, RATE, &mut pcm)
            .unwrap();
        pcm.extend([0.0; 1_777]);
    }
    pcm
}

fn frames(pcm: &[f32]) -> usize {
    let mut packet = PacketDemodulator::new(PacketSpeed::Fsk9600);
    packet.push(pcm, RATE).unwrap().len()
}

/// How many are read through a narrow and a wide channel, for a person.
#[test]
#[ignore = "prints a table"]
fn how_wide_the_channel_has_to_be() {
    let level = beacons(50);
    for half in [5_000.0, 6_500.0, 8_000.0] {
        for off in [0.0, 500.0, 1_000.0, 1_500.0, 2_000.0, 3_000.0] {
            let read: Vec<usize> = [52.0, 53.0, 54.0, 56.0, 60.0, 80.0]
                .iter()
                .map(|cn| frames(&through_fm(&level, off, *cn, half)))
                .collect();
            println!("±{half} Hz, {off} Hz off: {read:?} of 50");
        }
    }
}

#[test]
fn doppler_is_no_trouble_in_a_wide_channel() {
    let level = beacons(10);
    for off in [-3_000.0, 1_500.0] {
        let read = frames(&through_fm(&level, off, 60.0, 6_500.0));
        assert_eq!(read, 10, "{off} Hz off");
    }
}

#[test]
fn data_that_is_no_packet_is_told_once() {
    let told = |speed, pcm: &[f32]| {
        let mut packet = PacketDemodulator::new(speed);
        let parts = pcm.chunks(4_800);
        parts
            .filter(|part| {
                packet.push(part, RATE).unwrap();
                packet.take_foreign()
            })
            .count()
    };
    for speed in [
        PacketSpeed::Fsk4800,
        PacketSpeed::Fsk9600,
        PacketSpeed::Fsk19200,
        PacketSpeed::Bpsk2400,
    ] {
        assert_eq!(told(speed, &data(speed, 15)), 1, "{speed:?}");
        let mut packets = data(speed, 15);
        packets.reverse();
        assert_eq!(told(speed, &packets), 0, "{speed:?} packets");
        // Noise without a signal, much louder than the data.
        let hiss = through_fm(&[0.0; 960_000], 0.0, -20.0, 20_000.0);
        assert_eq!(told(speed, &hiss), 0, "{speed:?} noise");
    }
    let other = data(PacketSpeed::Fsk4800, 15);
    assert_eq!(told(PacketSpeed::Fsk9600, &other), 0, "another speed");
    // Again when the next signal comes.
    let mut two = data(PacketSpeed::Fsk9600, 5);
    two.extend(through_fm(&[0.0; 240_000], 0.0, -20.0, 6_500.0));
    two.extend(data(PacketSpeed::Fsk9600, 5));
    assert_eq!(told(PacketSpeed::Fsk9600, &two), 2);
}

/// What the rhythm of a signal is, for a person.
#[test]
#[ignore = "prints a table"]
fn how_clear_the_rhythm_is() {
    let mut random = noise(3);
    let seen = |name: &str, pcm: &[f32]| {
        let mut packet = PacketDemodulator::new(PacketSpeed::Fsk9600);
        let mut all: Vec<f64> = Vec::new();
        for part in pcm.chunks(4_800) {
            packet.push(part, RATE).unwrap();
            all.push(packet.rhythm());
        }
        let late = &all[10.min(all.len() / 2)..];
        let most = late.iter().copied().fold(0.0, f64::max);
        println!(
            "{name}: {most:.3} at most, {:.3} at last",
            late[late.len() - 1]
        );
    };
    let level = data(PacketSpeed::Fsk9600, 5);
    for cn in [48.0, 50.0, 52.0, 53.0, 54.0, 56.0, 60.0, 80.0] {
        seen(
            &format!("data at {cn} dB"),
            &through_fm(&level, 0.0, cn, 6_500.0),
        );
    }
    seen("4800 baud", &data(PacketSpeed::Fsk4800, 5));
    seen("19200 baud", &data(PacketSpeed::Fsk19200, 5));
    seen("silence", &through_fm(&[0.0; 480_000], 0.0, 80.0, 6_500.0));
    seen("noise", &through_fm(&[0.0; 480_000], 0.0, -20.0, 6_500.0));
    let hum: Vec<f32> = (0..480_000)
        .map(|n| (0.3 * (TAU * 700.0 * n as f64 / HZ).sin() + 0.05 * random()) as f32)
        .collect();
    seen("a tone", &hum);
    for speed in PacketSpeed::ALL {
        let mut packet = PacketDemodulator::new(speed);
        let mut most = 0.0_f64;
        for part in through_fm(&[0.0; 2_880_000], 0.0, -20.0, 20_000.0).chunks(4_800) {
            packet.push(part, RATE).unwrap();
            most = most.max(packet.rhythm());
        }
        let mut packet = PacketDemodulator::new(speed);
        packet.push(&data(speed, 20), RATE).unwrap();
        println!(
            "{speed:?}: noise {most:.3} at most, data {:.3} at last",
            packet.rhythm()
        );
    }
}

/// Seconds of data that is no packet: packets backwards.
fn data(speed: PacketSpeed, seconds: usize) -> Vec<f32> {
    let mut pcm = Vec::new();
    while pcm.len() < seconds * RATE.hz() as usize {
        PacketEncoder::new(speed)
            .encode(BEACON, RATE, &mut pcm)
            .unwrap();
    }
    pcm.reverse();
    pcm
}
