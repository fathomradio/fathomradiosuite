//! What each mode costs while it listens: processor time, the longest that
//! one block of audio took, and memory.
//!
//! ```text
//! cargo run --release -p fathomdigital-server --example load -- [SECONDS] [BUSY]
//! ```
//!
//! Every mode hears its own test signals, heavy noise and silence, `SECONDS`
//! of each (20), in the blocks of 50 ms that the app uses. `BUSY` threads (0)
//! compute at the same time, as other programs would. A block that takes
//! longer than it lasts is counted as late. FT8 and FT4 read whole periods on
//! a thread of their own, so `ft_report` of `fathomdigital-modes` measures
//! those. No sound device, radio or network is used.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fathomdigital_server::receive::{test_signal, Ear, Reading};

const BLOCK: Duration = Duration::from_millis(50);

fn readings() -> Vec<(String, Reading)> {
    let one = |mode: &str| Reading::One {
        mode: mode.into(),
        center_hz: Some(1_000.0),
        shift_hz: None,
        reverse: false,
        since_ms: None,
    };
    let packet = |mode: &str| Reading::Packet {
        mode: mode.into(),
        center_hz: None,
    };
    let broadcast = |mode: &str| Reading::Broadcast {
        mode: mode.into(),
        center_hz: None,
        reverse: false,
    };
    let mut all = vec![
        ("every PSK signal".into(), Reading::FindPsk),
        ("every RTTY signal".into(), Reading::FindRtty),
        (
            "every DominoEX, THOR and MFSK signal".into(),
            Reading::FindTones { reverse: false },
        ),
    ];
    all.extend(
        [
            "psk31",
            "psk125",
            "rtty-45",
            "rtty-75",
            "dominoex-22",
            "thor-22",
            "mfsk16",
        ]
        .map(|m| (m.into(), one(m))),
    );
    all.extend(
        ["packet-300", "packet-1200", "packet-9600", "bpsk-1200"].map(|m| (m.into(), packet(m))),
    );
    all.extend(["navtex", "sitor-b"].map(|m| (m.into(), broadcast(m))));
    all.extend([
        ("pocsag".into(), Reading::Pages),
        ("ale-2g".into(), Reading::Calls),
        ("funcube".into(), Reading::Telemetry),
        ("sstv".into(), Reading::Pictures),
        (
            "hell".into(),
            Reading::Letters {
                center_hz: 1_000.0,
                mode: "hell".into(),
            },
        ),
        (
            "wefax".into(),
            Reading::Fax {
                order: 0,
                start: None,
            },
        ),
        ("wwv".into(), Reading::Time { dial_hz: None }),
        (
            "freedv".into(),
            Reading::Voice {
                speaker: None,
                radio: None,
            },
        ),
    ]);
    all
}

/// Resident memory in MB, where Linux tells it.
fn memory() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    Some(line.split_whitespace().nth(1)?.parse::<f64>().ok()? / 1_024.0)
}

fn noise(count: usize, level: f32) -> Vec<f32> {
    let mut x = 1_u32;
    (0..count)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            2.0 * level * (x as f32 / u32::MAX as f32 - 0.5)
        })
        .collect()
}

fn main() {
    let mut numbers = std::env::args()
        .skip(1)
        .map(|a| a.parse::<u64>().expect("a number"));
    let seconds = numbers.next().unwrap_or(20).max(1);
    let busy = numbers.next().unwrap_or(0);
    let done = AtomicBool::new(false);
    println!("{seconds} s of audio each, {busy} other threads busy");
    println!("| Mode | Input | Of one core | Longest block | Late blocks | Memory |");
    println!("| --- | --- | ---: | ---: | ---: | ---: |");
    std::thread::scope(|scope| {
        for _ in 0..busy {
            scope.spawn(|| {
                let mut x = 1_u64;
                while !done.load(Ordering::Relaxed) {
                    for _ in 0..10_000 {
                        x = std::hint::black_box(
                            x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1),
                        );
                    }
                }
            });
        }
        for (name, reading) in readings() {
            let (signal, rate) = test_signal(&reading).expect("a test signal");
            let block = rate.hz() as usize / 20;
            let inputs = [
                ("signals", signal),
                ("noise", noise(5 * rate.hz() as usize, 0.5)),
                ("silence", vec![0.0; block]),
            ];
            for (input, audio) in inputs {
                let mut ear = Ear::new(&reading).expect("a decoder");
                let (mut all, mut longest, mut late) = (Duration::ZERO, Duration::ZERO, 0);
                let mut from = 0;
                for _ in 0..seconds * 20 {
                    let samples: Vec<f32> = (from..from + block)
                        .map(|n| audio[n % audio.len()])
                        .collect();
                    from = (from + block) % audio.len();
                    let begun = Instant::now();
                    ear.push(&samples, rate).expect("the rate suits");
                    std::hint::black_box(ear.take());
                    let took = begun.elapsed();
                    all += took;
                    longest = longest.max(took);
                    late += u32::from(took > BLOCK);
                }
                println!(
                    "| {name} | {input} | {:.1}% | {:.1} ms | {late} | {} |",
                    100.0 * all.as_secs_f64() / seconds as f64,
                    longest.as_secs_f64() * 1_000.0,
                    memory().map_or("not told".into(), |mb| format!("{mb:.0} MB")),
                );
            }
        }
        done.store(true, Ordering::Relaxed);
    });
}
