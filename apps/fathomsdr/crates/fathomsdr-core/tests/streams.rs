//! Capture blocks and receiver audio carried over the foundation's receive
//! streams to clients on real loopback sockets.

use std::time::Duration;

use fathom_stream::{
    Continuity, Event, Payload, Step, StreamClient, StreamOffer, StreamRequest, StreamServer,
};
use fathomsdr_core::{iq_block, AudioFeed, Block, Demod, Listener, ReceiverConfig, Squelch};

const RATE: f64 = 48_000.0;
const N: usize = 4_800;
const T0: i128 = 1_767_225_600_000_000_000;
const WAIT: Duration = Duration::from_secs(5);

/// A carrier 1 kHz above `dial_hz` in a capture centred at `center_hz`.
fn block(epoch: usize, start: u64, center_hz: f64, dial_hz: f64) -> Block {
    let step = std::f64::consts::TAU * (dial_hz + 1_000.0 - center_hz) / RATE;
    Block {
        epoch,
        start_sample: start,
        center_hz: Some(center_hz),
        sample_rate: RATE,
        utc_ns: Some(T0 + (start as f64 / RATE * 1e9) as i128),
        gain_db: Some(20.0),
        discontinuity: false,
        clipped: 0,
        samples: (0..N)
            .map(|i| {
                let a = step * (start as f64 + i as f64);
                [0.5 * a.cos() as f32, 0.5 * a.sin() as f32]
            })
            .collect(),
    }
}

fn usb(dial_hz: f64) -> ReceiverConfig {
    ReceiverConfig {
        dial_hz,
        bandwidth_hz: 2_700.0,
        demod: Demod::Usb,
        audio_rate_hz: 8_000.0,
    }
}

/// Tones measured by their power in `audio`.
fn power_at(audio: &[f32], hz: f64, rate: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &x) in audio.iter().enumerate() {
        let a = std::f64::consts::TAU * hz * i as f64 / rate;
        re += f64::from(x) * a.cos();
        im += f64::from(x) * a.sin();
    }
    (re * re + im * im).sqrt() / audio.len() as f64
}

/// Ten blocks: tuned to 7.1 MHz, then retuned to 7.105 MHz from block 5.
fn capture() -> Vec<Block> {
    (0..10)
        .map(|i| {
            let (epoch, center) = if i < 5 { (0, 7.10e6) } else { (1, 7.105e6) };
            block(epoch, (i * N) as u64, center, 7.103e6)
        })
        .collect()
}

#[test]
fn audio_keeps_its_place_and_time_through_a_retune_and_a_loss() {
    let mut blocks = capture();
    // Block 8 never arrives, and the source says so.
    blocks.remove(8);
    blocks[8].discontinuity = true;
    let mut feed = AudioFeed::new(Listener::new(usb(7.103e6), None));
    let mut out = Vec::new();
    for b in &blocks {
        assert!(feed.process_block(b, &mut out).unwrap().is_empty());
    }
    let mut check = Continuity::new();
    let steps: Vec<_> = out.iter().map(|b| check.observe(b)).collect();
    assert_eq!(
        steps,
        [
            Step::First,
            Step::Continues,
            Step::Continues,
            Step::Continues,
            Step::Continues,
            Step::Retuned { epoch: 1 },
            Step::Continues,
            Step::Continues,
            Step::Discontinuity,
        ]
    );
    for b in &out {
        assert_eq!(b.payload, Payload::Audio);
        assert_eq!(b.center_hz, Some(7.103e6));
        // The sample count and the clock name the same moment.
        let expected = T0 + (b.start_sample as f64 / 8_000.0 * 1e9) as i128;
        let off = (i128::from(b.utc_ns.unwrap()) - expected).abs();
        assert!(off < 125_000, "{off} ns");
        let tone = power_at(&b.values, 1_000.0, 8_000.0);
        assert!(tone > 0.1, "{tone}");
    }
}

#[test]
fn a_closed_squelch_leaves_a_hole_in_the_count() {
    // Noise, a signal, noise, a signal.
    let mut seed = 1u32;
    let mut noise = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (f64::from(seed) / f64::from(u32::MAX) - 0.5) as f32 * 0.02
    };
    let mut feed = AudioFeed::new(Listener::new(usb(7.103e6), Some(Squelch::new(8.0, 5.0))));
    let mut out = Vec::new();
    for i in 0..60 {
        let mut b = block(0, (i * N) as u64, 7.10e6, 7.103e6);
        let on = (20..30).contains(&i) || (40..50).contains(&i);
        for s in &mut b.samples {
            let gain = if on { 1.0 } else { 0.0 };
            *s = [s[0] * gain + noise(), s[1] * gain + noise()];
        }
        feed.process_block(&b, &mut out).unwrap();
    }
    let mut check = Continuity::new();
    let steps: Vec<_> = out.iter().map(|b| check.observe(b)).collect();
    let breaks = steps.iter().filter(|s| **s == Step::Discontinuity).count();
    assert_eq!((steps[0], breaks), (Step::First, 1), "{steps:?}");
    assert!(steps.iter().all(|s| *s != Step::Stale));
    // The first run starts near 2 s and the second near 4 s.
    let second = out.iter().find(|b| b.discontinuity).unwrap();
    assert!((15_900..17_000).contains(&out[0].start_sample));
    assert!((31_900..33_000).contains(&second.start_sample));
}

/// An I/Q client and an audio client read one source over loopback while a
/// third stalls. The first two get everything, through a retune. A client
/// that comes back later picks the stream up again.
#[test]
fn two_clients_a_stalled_one_and_a_reconnect() {
    let server = StreamServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        vec![
            StreamOffer::new(Payload::Iq, RATE as u32),
            StreamOffer::new(Payload::Audio, 8_000),
        ],
    )
    .unwrap();
    let addr = server.local_addr();
    let open = |name: &str, payload| {
        StreamClient::connect(addr, &StreamRequest::new(name, payload), WAIT).unwrap()
    };
    let follow = |mut client: StreamClient| {
        std::thread::spawn(move || {
            let mut check = Continuity::new();
            let mut steps = Vec::new();
            let mut blocks = Vec::new();
            loop {
                match client.next_event().unwrap() {
                    Some(Event::Block(b)) => {
                        steps.push(check.observe(&b));
                        blocks.push(b);
                    }
                    Some(Event::Gap { .. }) => panic!("a reading client lost blocks"),
                    Some(Event::Ended(reason)) => return (steps, blocks, reason),
                    None => panic!("cut off"),
                }
            }
        })
    };
    let cw = follow(open("fathomcw", Payload::Iq));
    let digital = follow(open("fathomdigital", Payload::Audio));
    let mut slow = StreamRequest::new("stalled", Payload::Iq);
    slow.queue_blocks = 1;
    let mut stalled = StreamClient::connect(addr, &slow, WAIT).unwrap();
    assert!(server.wait_for_clients(3, WAIT));

    // The stalled client's socket fills first, then its queue. Long enough
    // that both must overflow.
    let mut feed = AudioFeed::new(Listener::new(usb(7.103e6), None));
    let sent: Vec<Block> = (0..400)
        .map(|i| {
            let (epoch, center) = if i < 200 { (0, 7.10e6) } else { (1, 7.105e6) };
            block(epoch, (i * N) as u64, center, 7.103e6)
        })
        .collect();
    let mut late = None;
    for (i, b) in sent.iter().enumerate() {
        if i == 300 {
            late = Some(follow(open("fathomcw again", Payload::Iq)));
            assert!(server.wait_for_clients(4, WAIT));
        }
        server.publish(iq_block(b)).unwrap();
        let mut audio = Vec::new();
        feed.process_block(b, &mut audio).unwrap();
        for a in audio {
            server.publish(a).unwrap();
        }
        // About ten times real time.
        std::thread::sleep(Duration::from_millis(5));
    }
    server.end("recording ended");

    let (steps, blocks, reason) = cw.join().unwrap();
    assert_eq!(reason, "recording ended");
    assert_eq!(blocks.len(), sent.len());
    assert_eq!(steps[200], Step::Retuned { epoch: 1 });
    assert!(steps
        .iter()
        .enumerate()
        .all(|(i, s)| [0, 200].contains(&i) || *s == Step::Continues));
    for (got, sent) in blocks.iter().zip(&sent) {
        assert_eq!(got, &iq_block(sent));
    }

    let (steps, blocks, _) = digital.join().unwrap();
    assert_eq!(
        blocks.iter().map(|b| b.values.len() as u64).sum::<u64>(),
        feed.listener().audio_written()
    );
    assert_eq!(
        steps.iter().filter(|s| **s != Step::Continues).count(),
        2,
        "first, then the retune"
    );

    let (steps, blocks, _) = late.unwrap().join().unwrap();
    assert_eq!(steps[0], Step::First);
    assert!(steps[1..].iter().all(|s| *s == Step::Continues));
    assert_eq!(blocks[0].start_sample, (300 * N) as u64);

    // The stalled client wakes, is told what it lost, and the count adds up.
    let (mut got, mut lost) = (0, 0);
    loop {
        match stalled.next_event().unwrap() {
            Some(Event::Block(b)) => got += b.samples() as u64,
            Some(Event::Gap { samples, .. }) => lost += samples,
            Some(Event::Ended(_)) => break,
            None => panic!("cut off"),
        }
    }
    assert!(lost > 0);
    assert_eq!(got + lost, (sent.len() * N) as u64);
}
