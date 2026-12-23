//! POCSAG against its golden recording and against synthetic impairments.
//!
//! Write the golden recording again after a deliberate change with
//! `cargo test -p fathomdigital-modes --test pocsag -- --ignored`.

use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::pocsag::{
    Format, Page, PocsagEncoder, PocsagReceiver, PocsagSpeed, Sent, LOST,
};

const RATE: SampleRate = SampleRate::HZ_12K;
const LONG: &str = "TEST ONLY. N0CALL DE K1ABC: a message that is longer than one batch, \
to see that it goes on past the synchronization codeword in the middle of it. 73";

const PAGES: [Sent; 4] = [
    Sent {
        address: 1_234_567,
        function: 3,
        text: LONG,
    },
    Sent {
        address: 1_000,
        function: 0,
        text: "0123456789-U[5]",
    },
    Sent {
        address: 2_097_142,
        function: 1,
        text: "",
    },
    Sent {
        address: 5,
        function: 2,
        text: "K1ABD",
    },
];

fn vector(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/vectors")
        .join(name)
}

fn encode(speed: PocsagSpeed, rate: SampleRate) -> Vec<f32> {
    let mut pcm = Vec::new();
    PocsagEncoder { speed }
        .pages(&PAGES, rate, &mut pcm)
        .unwrap();
    pcm
}

fn hear(pcm: &[f32], rate: SampleRate) -> Vec<Page> {
    let mut receiver = PocsagReceiver::new();
    let mut out = Vec::new();
    for block in pcm.chunks(777) {
        receiver.push(block, rate, &mut out).unwrap();
    }
    // The end of a batch needs a little of what follows it.
    let quiet = vec![0.0; 2 * rate.hz() as usize];
    receiver.push(&quiet, rate, &mut out).unwrap();
    assert!(!receiver.is_reading());
    out
}

fn assert_all(pages: &[Page], speed: PocsagSpeed) {
    assert_eq!(pages.len(), PAGES.len(), "{pages:?}");
    for (page, sent) in pages.iter().zip(&PAGES) {
        assert_eq!(page.address, Some(sent.address));
        assert_eq!(page.function, Some(sent.function));
        assert_eq!(page.text(), sent.text);
        assert_eq!(page.speed, speed);
        assert_eq!(page.is_tone_only(), sent.text.is_empty());
        assert!(page.is_complete());
    }
}

/// Gaussian noise from a fixed seed, unit variance.
struct Noise(u64);

impl Noise {
    fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn next(&mut self) -> f32 {
        let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        (radius * (std::f64::consts::TAU * self.uniform()).cos()) as f32
    }

    fn seconds(&mut self, seconds: usize, level: f32) -> Vec<f32> {
        let count = seconds * RATE.hz() as usize;
        (0..count).map(|_| level * self.next()).collect()
    }
}

#[test]
fn the_golden_recording_reads_as_written() {
    let mut reader = hound::WavReader::open(vector("pocsag.wav")).unwrap();
    let rate = SampleRate::new(reader.spec().sample_rate).unwrap();
    let pcm: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| f32::from(s.unwrap()) / 32_768.0)
        .collect();
    let pages = hear(&pcm, rate);
    let text: String = pages
        .iter()
        .map(|p| {
            format!(
                "{} {} {}\n",
                p.address.unwrap(),
                p.function.unwrap(),
                p.text()
            )
        })
        .collect();
    let written = std::fs::read_to_string(vector("pocsag.txt")).unwrap();
    assert_eq!(text, written);
    let sent: Vec<f32> = encode(PocsagSpeed::Baud1200, rate);
    let same = |(a, b): (&f32, &f32)| (a - b).abs() < 1e-3;
    assert!(sent.len() == pcm.len() && sent.iter().zip(&pcm).all(same));
}

#[test]
#[ignore = "writes the golden recording"]
fn write_the_golden_recording() {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(vector("pocsag.wav"), spec).unwrap();
    for sample in encode(PocsagSpeed::Baud1200, RATE) {
        writer
            .write_sample((sample * 32_767.0).round() as i16)
            .unwrap();
    }
    writer.finalize().unwrap();
    let line = |p: &Sent| format!("{} {} {}\n", p.address, p.function, p.text);
    let text: String = PAGES.iter().map(line).collect();
    std::fs::write(vector("pocsag.txt"), text).unwrap();
}

#[test]
fn speed_and_polarity_are_found_at_every_rate() {
    for speed in PocsagSpeed::ALL {
        for hz in [8_000, 11_025, 12_000, 22_050, 24_000, 48_000] {
            let rate = SampleRate::new(hz).unwrap();
            for sign in [0.6, -0.02] {
                let pcm: Vec<f32> = encode(speed, rate).iter().map(|s| s * sign).collect();
                assert_all(&hear(&pcm, rate), speed);
            }
        }
    }
}

#[test]
fn an_offset_a_wrong_clock_and_a_sound_input_do_no_harm() {
    for speed in PocsagSpeed::ALL {
        // Read as if the sound card ran 300 parts in a million fast.
        let sent = encode(speed, SampleRate::new(48_000).unwrap());
        let count = (sent.len() as f64 / 1.0003) as usize;
        let drifted: Vec<f32> = (0..count)
            .map(|n| sent[(n as f64 * 1.0003) as usize] + 0.3)
            .collect();
        assert_all(&hear(&drifted, SampleRate::new(48_000).unwrap()), speed);

        // What a sound input leaves of the lowest frequencies.
        for corner in [5.0, 10.0] {
            let keep = (-std::f32::consts::TAU * corner / RATE.hz() as f32).exp();
            let (mut before, mut now) = (0.0, 0.0);
            let passed: Vec<f32> = encode(speed, RATE)
                .into_iter()
                .map(|s| {
                    now = keep * (now + s - before);
                    before = s;
                    now
                })
                .collect();
            assert_all(&hear(&passed, RATE), speed);
        }
    }
}

#[test]
fn pages_are_read_out_of_open_squelch_noise() {
    let mut noise = Noise(3);
    for speed in PocsagSpeed::ALL {
        let mut pcm = noise.seconds(3, 0.4);
        // Noise of the same energy in a bit at each speed.
        let level = 0.5 * (f32::from(RATE.hz() as u16) / speed.baud() as f32 / 14.0).sqrt();
        pcm.extend(encode(speed, RATE).iter().map(|s| s + level * noise.next()));
        pcm.extend(noise.seconds(3, 0.4));
        let pages = hear(&pcm, RATE);
        let right = |page: &&Page| {
            let sent = PAGES.iter().find(|s| Some(s.address) == page.address);
            sent.is_some_and(|s| page.is_complete() && page.text() == s.text)
        };
        assert!(pages.iter().filter(right).count() >= 3, "{pages:?}");
        for page in pages {
            let known = PAGES.iter().any(|s| Some(s.address) == page.address);
            assert!(known || page.address.is_none(), "{page:?}");
        }
    }
}

#[test]
fn noise_and_tones_are_no_pages() {
    let mut noise = Noise(9);
    let mut pcm = noise.seconds(300, 0.4);
    pcm.extend((0..120_000).map(|n| (n as f32 * 0.31).sin() * 0.5));
    pcm.extend((0..120_000).map(|n| if n / 5 % 2 == 0 { 0.5 } else { -0.5 }));
    assert_eq!(hear(&pcm, RATE), []);
}

#[test]
fn a_fade_costs_only_what_it_covers() {
    let speed = PocsagSpeed::Baud1200;
    let bit = RATE.hz() as usize / 1_200;
    let mut pcm = encode(speed, RATE);
    // The third to fifth codewords after the first long address.
    let from = (576 + 32 + 16 * 32 + 32 + 5) * bit;
    pcm[from..from + 20 * bit].fill(0.0);
    let pages = hear(&pcm, RATE);
    assert_eq!(pages.len(), 4);
    let text = pages[0].text();
    assert_eq!(pages[0].lost(), 1);
    assert!(!pages[0].is_complete());
    assert_eq!(text.len(), LONG.len());
    let marked = text.chars().filter(|c| *c == LOST).count();
    assert!((3..=4).contains(&marked), "{text}");
    let same = |(a, b): (char, char)| a == b || a == LOST;
    assert!(text.chars().zip(LONG.chars()).all(same), "{text}");

    // The second synchronization codeword is gone, and nothing else.
    let mut pcm = encode(speed, RATE);
    let from = (576 + 32 + 16 * 32) * bit;
    pcm[from..from + 32 * bit].fill(0.0);
    assert_all(&hear(&pcm, RATE), speed);

    // The transmitter goes off in the middle of a message.
    let pcm = encode(speed, RATE);
    let pages = hear(&pcm[..(576 + 3 * 17 * 32) * bit], RATE);
    assert_eq!(pages.len(), 1);
    assert!(pages[0].cut && LONG.starts_with(&pages[0].text()));
}

#[test]
fn a_late_start_reads_from_the_next_batch_without_an_address() {
    let speed = PocsagSpeed::Baud512;
    let pcm = encode(speed, RATE);
    let bit = RATE.hz() as usize as f64 / 512.0;
    let from = (f64::from(576 + 17 * 32 + 40) * bit) as usize;
    let pages = hear(&pcm[from..], RATE);
    assert_eq!(pages.len(), 4);
    assert_eq!(pages[0].address, None);
    assert_eq!(pages[1].text(), PAGES[1].text);
}

#[test]
fn a_network_that_ignores_the_function_bits_can_be_read() {
    let mut pcm = Vec::new();
    let page = Sent {
        address: 8,
        function: 0,
        text: "1200",
    };
    let speed = PocsagSpeed::Baud1200;
    let bad = Sent {
        text: "é",
        function: 3,
        ..page
    };
    let encoder = PocsagEncoder { speed };
    assert!(encoder.pages(&[bad], RATE, &mut pcm).is_err());
    encoder.pages(&[page], RATE, &mut pcm).unwrap();
    let pages = hear(&pcm, RATE);
    assert_eq!(pages[0].format(), Format::Numeric);
    assert_ne!(pages[0].text_as(Format::Alphanumeric), "1200");
}

#[test]
#[ignore = "a measurement; run it with --release"]
fn measure_noise_and_speed() {
    for speed in PocsagSpeed::ALL {
        // Energy of a bit over noise density.
        for db in [3.0f32, 4.0, 5.0, 6.0, 8.0] {
            let per_bit = RATE.hz() as f32 / speed.baud() as f32;
            let level = 0.5 * (per_bit / 2.0 / 10f32.powf(db / 10.0)).sqrt();
            let mut noise = Noise(7);
            let (mut whole, mut wrong) = (0, 0);
            for _ in 0..100 {
                let sent = encode(speed, RATE);
                let pcm: Vec<f32> = sent.iter().map(|s| s + level * noise.next()).collect();
                for page in hear(&pcm, RATE) {
                    let known = PAGES.iter().find(|s| Some(s.address) == page.address);
                    let right = known.is_some_and(|s| s.text == page.text());
                    whole += usize::from(right && page.is_complete());
                    wrong += usize::from(!right && page.is_complete());
                }
            }
            println!("{speed:?} {db} dB: {whole} of 400 whole, {wrong} wrong");
        }
    }
    let rate = SampleRate::new(48_000).unwrap();
    let pcm = vec![0.1f32; 48_000 * 60];
    let begun = std::time::Instant::now();
    hear(&pcm, rate);
    let share = begun.elapsed().as_secs_f64() / 62.0 * 100.0;
    println!("{share:.2} % of one core at 48000 samples a second");
}
