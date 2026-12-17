// SPDX-License-Identifier: MIT

//! CPU cost of the host-side modem paths, per second of audio.
//!
//! Run with `cargo run --release -p fathommodem-hostif --example hostif_cost`.
//!
//! - broadcast transmit: building packets, LDPC encoding and OFDM
//!   modulation of a 50 kB broadcast;
//! - broadcast receive: OFDM demodulation, LDPC decoding and fountain
//!   decoding of the same audio, clean and with noise;
//! - simulated session: two stations on the simulated channel, all of
//!   it on one thread, with and without the channel simulator's share.

use std::time::{Duration, Instant};

use fathommodem_hostif::broadcast::{
    BroadcastFormat, BroadcastReceiver, BroadcastRequest, FrameCodes, OutgoingBroadcast,
};
use fathommodem_hostif::{Engine, EngineConfig, SimNet};
use fathommodem_link::{Callsign, LocalDecoder};
use fathommodem_phy::{PaprControl, Profile, Receiver, Transmitter, AUDIO_RATE};
use fathommodem_rt::cpu::thread_cpu_time;
use fathommodem_sim::{Channel, ChannelConfig};

fn cpu_now() -> Duration {
    thread_cpu_time().unwrap_or_default()
}

fn contents(len: usize) -> Vec<u8> {
    let mut x = 12_345u32;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

fn main() {
    let profile = Profile::WIDE_2300;
    let file = contents(50_000);
    for format in BroadcastFormat::ALL {
        let start = cpu_now();
        let mut out = OutgoingBroadcast::new(&BroadcastRequest {
            contents: &file,
            name: "cost.bin",
            station: "N0CALL",
            type_hint: "",
            compress: false,
            signing_key: None,
            format,
            repair_percent: 30,
        })
        .unwrap();
        let mut codes = FrameCodes::new();
        let mut tx = Transmitter::new(profile, PaprControl::default());
        let mut audio = vec![0.0f32; 2000];
        while !out.is_done() {
            for frame in out.next_over(&profile, &mut codes) {
                tx.modulate(&frame.header, &frame.bits, &mut audio).unwrap();
            }
            audio.resize(audio.len() + 2000, 0.0);
        }
        let tx_cpu = cpu_now() - start;
        let audio_s = audio.len() as f64 / f64::from(AUDIO_RATE);
        println!(
            "{format:?}: 50000 bytes in {audio_s:.1} s of audio; transmit {:.2} ms CPU per audio second",
            tx_cpu.as_secs_f64() * 1000.0 / audio_s
        );
        for snr in [None, Some(10.0)] {
            let mut config = ChannelConfig::clean(AUDIO_RATE);
            config.snr_db = snr;
            let mut channel = Channel::new(&config, 0.0625, 7).unwrap();
            let input: Vec<f64> = audio.iter().map(|&x| f64::from(x)).collect();
            let heard: Vec<f32> = channel.process(&input).iter().map(|&x| x as f32).collect();
            let start = cpu_now();
            let mut rx = Receiver::new(profile);
            let mut broadcast = BroadcastReceiver::new();
            let mut decoder = LocalDecoder::new(20);
            let mut frames = Vec::new();
            let mut done = Vec::new();
            for chunk in heard.chunks(4096) {
                rx.push(chunk, &mut frames);
                for f in frames.drain(..) {
                    broadcast.push(&f, &mut decoder, &mut done);
                }
            }
            rx.push(&[0.0; 4000], &mut frames);
            for f in frames.drain(..) {
                broadcast.push(&f, &mut decoder, &mut done);
            }
            let rx_cpu = cpu_now() - start;
            let ok = done
                .first()
                .is_some_and(|d| d.result.as_ref().is_ok_and(|f| f.contents == file));
            println!(
                "  receive, SNR {}: {:.2} ms CPU per audio second, file {}",
                snr.map_or("clean".to_string(), |s| format!("{s} dB")),
                rx_cpu.as_secs_f64() * 1000.0 / audio_s,
                if ok { "recovered" } else { "LOST" }
            );
        }
    }

    let mut channel = ChannelConfig::clean(AUDIO_RATE);
    channel.snr_db = Some(15.0);
    channel.fading = Some(fathommodem_sim::Profile::Moderate.params());
    let mut net = SimNet::new(channel, 9, 0).unwrap();
    for call in ["N0CALL", "K1AMXT"] {
        net.add(Engine::new(EngineConfig::new(Callsign::new(call).unwrap())).unwrap());
    }
    let data = contents(20_000);
    net.engine_mut(0)
        .send(Callsign::new("K1AMXT").unwrap(), data.clone(), None)
        .unwrap();
    let start = cpu_now();
    let wall = Instant::now();
    let mut delivered = false;
    while let Some(t) = net.next_due() {
        net.advance(t);
        for i in 0..2 {
            for e in net.engine_mut(i).take_events() {
                if matches!(e, fathommodem_hostif::HostEvent::Received { data: ref d, .. } if *d == data)
                {
                    delivered = true;
                }
            }
        }
    }
    let cpu = cpu_now() - start;
    println!(
        "session, 20000 bytes, moderate fading, 15 dB: {} overs, {:.1} s of audio, {:.1} s simulated, {}",
        net.log().len(),
        net.airtime_s(),
        net.now() as f64 / 1000.0,
        if delivered { "delivered" } else { "NOT DELIVERED" }
    );
    println!(
        "  {:.2} ms CPU per audio second on one thread, channel simulator included ({:.0} ms wall)",
        cpu.as_secs_f64() * 1000.0 / net.airtime_s(),
        wall.elapsed().as_secs_f64() * 1000.0
    );
}
