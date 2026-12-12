// SPDX-License-Identifier: GPL-2.0-or-later

use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use thalweg_rt::sim::measure_pipelined;
use thalweg_rt::{run, OverrunEvent, Paced, RuntimeConfig, Source, Stage, Threading};
use thalweg_sim::{measure, ChannelConfig, Interferer, Keying, Profile, ReferenceFsk, Trial};

/// Counts from zero to `end`.
struct Counter {
    next: u32,
    end: u32,
}

impl Source for Counter {
    type Item = u32;
    fn name(&self) -> &'static str {
        "counter"
    }
    fn next_item(&mut self) -> Option<u32> {
        (self.next < self.end).then(|| {
            self.next += 1;
            self.next - 1
        })
    }
}

/// Emits each input twice, and its count at the end.
struct Twice {
    seen: u32,
}

impl Stage for Twice {
    type In = u32;
    type Out = u32;
    fn name(&self) -> &'static str {
        "twice"
    }
    fn process(&mut self, input: u32, out: &mut Vec<u32>) {
        self.seen += 1;
        out.push(input);
        out.push(input);
    }
    fn finish(&mut self, out: &mut Vec<u32>) {
        out.push(1_000_000 + self.seen);
    }
}

/// Sums pairs of inputs, holding an odd one until the end.
struct Pairs {
    held: Option<u32>,
}

impl Stage for Pairs {
    type In = u32;
    type Out = u32;
    fn name(&self) -> &'static str {
        "pairs"
    }
    fn process(&mut self, input: u32, out: &mut Vec<u32>) {
        match self.held.take() {
            Some(first) => out.push(first + input),
            None => self.held = Some(input),
        }
    }
    fn finish(&mut self, out: &mut Vec<u32>) {
        out.extend(self.held.take());
    }
}

/// Passes items on, sleeping for the first `slow` of them.
struct Sleepy {
    slow: u32,
    delay: Duration,
    seen: u32,
}

impl Stage for Sleepy {
    type In = u32;
    type Out = u32;
    fn name(&self) -> &'static str {
        "sleepy"
    }
    fn process(&mut self, input: u32, out: &mut Vec<u32>) {
        if self.seen < self.slow {
            thread::sleep(self.delay);
        }
        self.seen += 1;
        out.push(input);
    }
}

fn config(threading: Threading) -> RuntimeConfig {
    RuntimeConfig {
        threading,
        capture_queue: 2,
        stage_queue: 1,
    }
}

fn ignore(_: OverrunEvent) {}

#[test]
fn threaded_and_single_runs_give_the_same_ordered_output() {
    let expected: Vec<u32> = (0..500).map(|n| 2 * n).chain([1_000_500]).collect();
    for threading in [Threading::Threaded, Threading::Single] {
        let (output, report) = run(
            Counter { next: 0, end: 500 },
            Twice { seen: 0 },
            Pairs { held: None },
            Sleepy {
                slow: 0,
                delay: Duration::ZERO,
                seen: 0,
            },
            &config(threading),
            &ignore,
        );
        assert_eq!(output, expected, "{threading:?}");
        let stages: Vec<_> = report.threads.iter().flat_map(|t| &t.stages).collect();
        let counts: Vec<_> = stages
            .iter()
            .map(|s| (s.name, s.items_in, s.items_out))
            .collect();
        assert_eq!(
            counts,
            [
                ("counter", 500, 500),
                ("twice", 500, 1001),
                ("pairs", 1001, 501),
                ("sleepy", 501, 501),
            ],
            "{threading:?}"
        );
        let thread_count = match threading {
            Threading::Threaded => 4,
            Threading::Single => 1,
        };
        assert_eq!(report.threads.len(), thread_count);
        assert_eq!(report.overruns.episodes, 0);
    }
}

#[test]
fn a_live_source_holds_blocks_instead_of_dropping_them() {
    let events = Mutex::new(Vec::new());
    let log = |event: OverrunEvent| events.lock().expect("lock").push(event);
    let source = Paced::new(Counter { next: 0, end: 400 }, Duration::from_micros(500));
    let slow = Sleepy {
        slow: 20,
        delay: Duration::from_millis(5),
        seen: 0,
    };
    let pass = Sleepy {
        slow: 0,
        delay: Duration::ZERO,
        seen: 0,
    };
    let (output, report) = run(
        source,
        slow,
        Pairs { held: None },
        pass,
        &config(Threading::Threaded),
        &log,
    );
    let expected: Vec<u32> = (0..200).map(|n| 4 * n + 1).collect();
    assert_eq!(output, expected);
    let stats = report.overruns;
    assert!(stats.episodes >= 1, "{stats:?}");
    assert!(stats.held > 0 && stats.peak > 0, "{stats:?}");
    assert!(stats.max_delay > Duration::ZERO, "{stats:?}");
    let events = events.into_inner().expect("lock");
    let started = events
        .iter()
        .filter(|e| matches!(e, OverrunEvent::Started { .. }))
        .count();
    let ended: u64 = events
        .iter()
        .filter_map(|e| match e {
            OverrunEvent::Ended { held, .. } => Some(*held),
            OverrunEvent::Started { .. } => None,
        })
        .sum();
    assert_eq!(started as u64, stats.episodes);
    assert_eq!(ended, stats.held);
}

#[test]
fn a_source_that_is_not_live_waits_for_room() {
    let slow = Sleepy {
        slow: 10,
        delay: Duration::from_millis(2),
        seen: 0,
    };
    let (output, report) = run(
        Counter { next: 0, end: 40 },
        slow,
        Pairs { held: None },
        Pairs { held: None },
        &config(Threading::Threaded),
        &ignore,
    );
    assert_eq!(output.len(), 10);
    assert_eq!(report.overruns.episodes, 0);
    assert!(report.threads[0].stages[0].blocked > Duration::ZERO);
}

#[test]
#[should_panic(expected = "stage failed")]
fn a_panic_in_a_stage_reaches_the_caller() {
    struct Fails;
    impl Stage for Fails {
        type In = u32;
        type Out = u32;
        fn name(&self) -> &'static str {
            "fails"
        }
        fn process(&mut self, input: u32, _out: &mut Vec<u32>) {
            assert!(input < 10, "stage failed");
        }
    }
    let _ = run(
        Counter { next: 0, end: 100 },
        Twice { seen: 0 },
        Fails,
        Pairs { held: None },
        &config(Threading::Threaded),
        &ignore,
    );
}

#[test]
fn the_pipeline_measures_the_same_as_the_batch_harness() {
    let fsk = ReferenceFsk::new(8000).expect("modem");
    let mut faded = ChannelConfig::clean(8000);
    faded.fading = Some(Profile::Poor.params());
    faded.offset_hz = 2.5;
    faded.drift_hz_per_s = 0.1;
    faded.interferers = vec![Interferer {
        freq_hz: 1550.0,
        level_db: -12.0,
        keying: Keying::Random { element_s: 0.06 },
    }];
    faded.snr_db = Some(-2.0);
    let mut plain = ChannelConfig::clean(8000);
    plain.snr_db = Some(-9.0);
    let trial = Trial {
        bit_count: 3000,
        frame_bits: 128,
        seed: 41,
    };
    for channel in [plain, faded] {
        let expected = measure(&mut fsk.clone(), &channel, trial).expect("measure");
        assert!(expected.bit_errors > 0);
        for threading in [Threading::Threaded, Threading::Single] {
            let runtime = RuntimeConfig {
                threading,
                ..RuntimeConfig::default()
            };
            let (m, report) =
                measure_pipelined(&mut fsk.clone(), &channel, trial, &runtime, None, &ignore)
                    .expect("pipelined");
            assert_eq!(m, expected, "{threading:?}");
            // 30 s of audio in 20 ms blocks, and one more for the
            // channel's start-up delay when it has one.
            let audio_blocks = report.threads[0].stages[0].items_out;
            assert!((1500..=1501).contains(&audio_blocks), "{threading:?}");
        }
    }
}
