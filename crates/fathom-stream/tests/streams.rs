// SPDX-License-Identifier: GPL-2.0-or-later

//! Real loopback sockets, no hardware.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use fathom_stream::{
    negotiate, Block, Continuity, Event, NegotiationError, Payload, Step, StreamClient,
    StreamError, StreamOffer, StreamRequest, StreamServer, MAX_CLIENTS, MAX_QUEUE_BLOCKS,
};

const WAIT: Duration = Duration::from_secs(5);

fn any_port() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
}

fn server() -> StreamServer {
    StreamServer::bind(
        any_port(),
        vec![
            StreamOffer::new(Payload::Iq, 48_000),
            StreamOffer::new(Payload::Audio, 8_000),
        ],
    )
    .unwrap()
}

fn iq(epoch: u64, start_sample: u64, samples: usize) -> Block {
    Block {
        epoch,
        start_sample,
        center_hz: Some(7_030_000.0 + epoch as f64 * 1_000.0),
        utc_ns: None,
        gain_db: None,
        clipped: 0,
        discontinuity: false,
        payload: Payload::Iq,
        values: (0..samples * 2).map(|n| (n % 100) as f32 / 100.0).collect(),
    }
}

fn open(server: &StreamServer, name: &str, payload: Payload, queue_blocks: usize) -> StreamClient {
    let request = StreamRequest {
        queue_blocks,
        ..StreamRequest::new(name, payload)
    };
    StreamClient::connect(server.local_addr(), &request, WAIT).unwrap()
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let until = Instant::now() + WAIT;
    while !check() {
        assert!(Instant::now() < until, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn blocks_arrive_whole_with_their_tuning() {
    let server = server();
    let mut client = open(&server, "a", Payload::Iq, 8);
    assert_eq!(client.agreement().sample_rate, 48_000);
    let sent = [iq(0, 0, 100), iq(0, 100, 50), iq(1, 150, 100)];
    for block in &sent {
        server.publish(block.clone()).unwrap();
    }
    server.end("recording ended");
    let mut follow = Continuity::new();
    let mut steps = Vec::new();
    for want in &sent {
        match client.next_event().unwrap() {
            Some(Event::Block(got)) => {
                assert_eq!(&got, want);
                steps.push(follow.observe(&got));
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        steps,
        [Step::First, Step::Continues, Step::Retuned { epoch: 1 }]
    );
    assert_eq!(
        client.next_event().unwrap(),
        Some(Event::Ended("recording ended".into()))
    );
    assert_eq!(client.next_event().unwrap(), None);
    assert!(server.drain(WAIT));
}

/// Each client gets only the payload it asked for.
#[test]
fn two_payloads_stay_apart() {
    let server = server();
    let mut wide = open(&server, "wide", Payload::Iq, 8);
    let mut audio = open(&server, "audio", Payload::Audio, 8);
    assert_eq!(audio.agreement().sample_rate, 8_000);
    assert!(server.wanted(Payload::Iq) && server.wanted(Payload::Audio));
    let heard = Block {
        payload: Payload::Audio,
        values: vec![0.25; 80],
        ..iq(0, 0, 0)
    };
    server.publish(iq(0, 0, 10)).unwrap();
    server.publish(heard.clone()).unwrap();
    server.end("done");
    assert_eq!(wide.next_event().unwrap(), Some(Event::Block(iq(0, 0, 10))));
    assert!(matches!(wide.next_event().unwrap(), Some(Event::Ended(_))));
    assert_eq!(audio.next_event().unwrap(), Some(Event::Block(heard)));
    assert!(matches!(audio.next_event().unwrap(), Some(Event::Ended(_))));
}

/// A client that stops reading loses its own oldest blocks and learns how
/// many. The source and the other client carry on.
#[test]
fn a_stalled_client_holds_up_nobody() {
    let server = server();
    let mut stalled = open(&server, "stalled", Payload::Iq, 4);
    let mut live = open(&server, "live", Payload::Iq, 4);
    const BLOCKS: u64 = 200;
    const SAMPLES: usize = 32_768;
    let mut follow = Continuity::new();
    let mut slowest = Duration::ZERO;
    for n in 0..BLOCKS {
        let block = iq(0, n * SAMPLES as u64, SAMPLES);
        let began = Instant::now();
        server.publish(block).unwrap();
        slowest = slowest.max(began.elapsed());
        let Some(Event::Block(got)) = live.next_event().unwrap() else {
            panic!("the live client missed block {n}");
        };
        assert!(matches!(
            follow.observe(&got),
            Step::First | Step::Continues
        ));
    }
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
    let status = server.clients();
    let behind = status
        .iter()
        .find(|c| c.agreement.client == "stalled")
        .unwrap();
    assert!(
        behind.dropped_blocks > 0 && behind.queued <= 4,
        "{behind:?}"
    );

    // It wakes up: every sample is either delivered or counted as lost.
    server.end("done");
    let (mut got, mut lost) = (0, 0);
    let mut follow = Continuity::new();
    let mut gap = 0;
    loop {
        match stalled.next_event().unwrap().expect("an end") {
            Event::Block(block) => {
                got += block.samples() as u64;
                match follow.observe(&block) {
                    Step::Missing { samples } => assert_eq!(samples, gap),
                    Step::First | Step::Continues => assert_eq!(gap, 0),
                    other => panic!("{other:?}"),
                }
                gap = 0;
            }
            Event::Gap { samples, .. } => {
                gap = samples;
                lost += samples;
            }
            Event::Ended(_) => break,
        }
    }
    assert!(lost > 0);
    assert_eq!(got + lost, BLOCKS * SAMPLES as u64);
}

#[test]
fn a_refusal_says_why() {
    let server =
        StreamServer::bind(any_port(), vec![StreamOffer::new(Payload::Iq, 48_000)]).unwrap();
    let refused =
        |request: StreamRequest| match StreamClient::connect(server.local_addr(), &request, WAIT) {
            Err(StreamError::Refused(why)) => why,
            other => panic!("{other:?}"),
        };
    assert_eq!(
        refused(StreamRequest::new("a", Payload::Audio)),
        "audio is not offered"
    );
    assert!(refused(StreamRequest {
        versions: (7, 9),
        ..StreamRequest::new("a", Payload::Iq)
    })
    .starts_with("no common version"));
    assert!(refused(StreamRequest {
        sample_rate: Some(96_000),
        ..StreamRequest::new("a", Payload::Iq)
    })
    .contains("48000"));
    eventually("refused clients are gone", || server.clients().is_empty());
}

/// The one thing a client may send is its request.
#[test]
fn a_client_that_keeps_talking_is_dropped() {
    let server = server();
    let mut raw = TcpStream::connect(server.local_addr()).unwrap();
    raw.set_read_timeout(Some(WAIT)).unwrap();
    raw.write_all(
        b"{\"client\":\"raw\",\"versions\":[1,1],\"payload\":\"iq\",\"queue_blocks\":4}\n",
    )
    .unwrap();
    let mut from = BufReader::new(raw.try_clone().unwrap());
    let mut line = String::new();
    from.read_line(&mut line).unwrap();
    assert!(line.contains("\"agreed\""), "{line}");
    assert!(server.wait_for_clients(1, WAIT));
    raw.write_all(b"{\"set_dial\":7030000}\n").unwrap();
    eventually("the talker is dropped", || server.clients().is_empty());
    assert_eq!(from.read(&mut [0; 16]).unwrap_or(0), 0);
}

#[test]
fn strangers_are_turned_away() {
    let server = server();
    let mut http = TcpStream::connect(server.local_addr()).unwrap();
    http.set_read_timeout(Some(WAIT)).unwrap();
    http.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let mut answer = String::new();
    let _ = http.read_to_string(&mut answer);
    assert!(answer.contains("refused"), "{answer}");

    // A first line without an end, and one that never comes.
    let mut long = TcpStream::connect(server.local_addr()).unwrap();
    let _ = long.write_all(&[b'a'; 10_000]);
    let silent = TcpStream::connect(server.local_addr()).unwrap();
    silent.set_read_timeout(Some(WAIT)).unwrap();
    assert_eq!((&silent).read(&mut [0; 16]).unwrap(), 0);
    assert!(server.clients().is_empty());
}

#[test]
fn there_is_a_limit_on_clients() {
    let server = server();
    let mut held: Vec<_> = (0..MAX_CLIENTS)
        .map(|n| open(&server, &format!("c{n}"), Payload::Iq, 1))
        .collect();
    let extra = StreamClient::connect(
        server.local_addr(),
        &StreamRequest::new("extra", Payload::Iq),
        WAIT,
    );
    assert!(extra.is_err());
    // A place opens when one leaves.
    held.pop();
    eventually("a place is free", || server.clients().len() < MAX_CLIENTS);
    open(&server, "extra", Payload::Iq, 1);
}

#[test]
fn stopping_ends_every_client_at_once() {
    let server = server();
    let mut waiting = open(&server, "waiting", Payload::Iq, 4);
    let _stalled = open(&server, "stalled", Payload::Iq, 256);
    for n in 0..200 {
        server.publish(iq(0, n * 32_768, 32_768)).unwrap();
        if n < 4 {
            waiting.next_event().unwrap();
        }
    }
    let began = Instant::now();
    drop(server);
    assert!(began.elapsed() < Duration::from_secs(2));
    while let Ok(Some(_)) = waiting.next_event() {}
}

#[test]
fn a_blocked_read_can_be_closed_from_another_thread() {
    let server = server();
    let mut client = open(&server, "a", Payload::Iq, 4);
    let close = client.closer().unwrap();
    let thread = std::thread::spawn(move || client.next_event());
    std::thread::sleep(Duration::from_millis(50));
    close();
    assert!(!matches!(thread.join().unwrap(), Ok(Some(_))));
}

#[test]
fn only_loopback() {
    let wide = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    assert!(StreamServer::bind(wide, vec![StreamOffer::new(Payload::Iq, 1)]).is_err());
    let away = SocketAddr::from(([192, 0, 2, 1], 7312));
    let request = StreamRequest::new("a", Payload::Iq);
    assert!(matches!(
        StreamClient::connect(away, &request, WAIT),
        Err(StreamError::Io(_))
    ));
}

#[test]
fn offers_must_make_sense() {
    let one = StreamOffer::new(Payload::Iq, 48_000);
    for offers in [
        vec![],
        vec![one.clone(), one],
        vec![StreamOffer::new(Payload::Iq, 0)],
    ] {
        assert!(StreamServer::bind(any_port(), offers).is_err());
    }
}

#[test]
fn negotiation_takes_the_highest_common_version() {
    let offer = StreamOffer {
        versions: (1, 3),
        payload: Payload::Iq,
        sample_rate: 48_000,
    };
    let ask = StreamRequest {
        versions: (2, 9),
        ..StreamRequest::new(" a\n ", Payload::Iq)
    };
    let agreed = negotiate(std::slice::from_ref(&offer), &ask).unwrap();
    assert_eq!((agreed.version, agreed.client.as_str()), (3, "a"));
    let fails = |request| negotiate(std::slice::from_ref(&offer), &request).unwrap_err();
    assert_eq!(
        fails(StreamRequest {
            client: " ".into(),
            ..ask.clone()
        }),
        NegotiationError::MissingClient
    );
    assert_eq!(
        fails(StreamRequest {
            versions: (3, 2),
            ..ask.clone()
        }),
        NegotiationError::InvalidRange { min: 3, max: 2 }
    );
    for queue_blocks in [0, MAX_QUEUE_BLOCKS + 1] {
        assert_eq!(
            fails(StreamRequest {
                queue_blocks,
                ..ask.clone()
            }),
            NegotiationError::QueueSize(queue_blocks)
        );
    }
}

#[test]
fn continuity_tells_a_retune_from_a_loss() {
    let mut follow = Continuity::new();
    assert_eq!(follow.observe_span(0, 0, 10, false), Step::First);
    assert_eq!(follow.observe_span(0, 10, 10, false), Step::Continues);
    assert_eq!(
        follow.observe_span(0, 25, 10, false),
        Step::Missing { samples: 5 }
    );
    assert_eq!(follow.observe_span(0, 30, 10, false), Step::Stale);
    assert_eq!(follow.observe_span(0, 35, 5, true), Step::Discontinuity);
    assert_eq!(
        follow.observe_span(2, 40, 5, false),
        Step::Retuned { epoch: 2 }
    );
    assert_eq!(follow.observe_span(1, 45, 5, false), Step::Stale);
    assert_eq!(follow.observe_span(2, 45, 5, false), Step::Continues);
}

/// A squelch can stay closed, and a source can wait for its other clients.
#[test]
fn a_quiet_source_does_not_end_the_stream() {
    let server = server();
    let patience = Duration::from_millis(100);
    let request = StreamRequest::new("patient", Payload::Iq);
    let mut client = StreamClient::connect(server.local_addr(), &request, patience).unwrap();
    std::thread::scope(|scope| {
        let next = scope.spawn(move || client.next_event());
        std::thread::sleep(patience * 5);
        server.publish(iq(0, 0, 10)).unwrap();
        assert!(matches!(next.join().unwrap(), Ok(Some(Event::Block(_)))));
    });
}
