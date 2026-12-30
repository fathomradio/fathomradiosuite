// SPDX-License-Identifier: GPL-2.0-or-later

//! The transmit lease against a running station. Tests key a fake PTT only.

use std::thread;
use std::time::{Duration, Instant};

use fathom_client::{connect, Identity, LeasePtt, StationLink, SuitePeer};
use fathom_rig::ptt::FakePtt;
use fathom_rig::{Ptt, PttSwitch};
use fathom_stationd::{start_with, Config, Running};

fn transmitting(fake: &FakePtt) -> Running {
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        passive_rx: false,
        max_key: Duration::from_secs(30),
        max_lease: Duration::from_secs(30),
        ..Config::default()
    };
    start_with(config, Some(Box::new(fake.clone()) as Box<dyn Ptt>)).unwrap()
}

fn who(peer: SuitePeer, client: &str) -> Identity {
    Identity::new(peer, client, "0.1.0")
}

fn wait_until(mut pred: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if pred() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("condition was not met");
}

fn free_port() -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap()
}

#[test]
fn a_missing_station_is_standalone_and_grants_nothing() {
    let addr = free_port();
    let me = who(SuitePeer::FathomDigital, "digital");
    match connect(addr, &me).unwrap() {
        StationLink::Standalone { .. } => {}
        StationLink::Live(_) => panic!("nothing is listening"),
    }
    let err = LeasePtt::request(addr, &me, Duration::from_secs(5)).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotConnected);
}

#[test]
fn a_public_address_is_refused() {
    let me = who(SuitePeer::FathomDigital, "digital");
    let public: std::net::SocketAddr = "192.0.2.1:7311".parse().unwrap();
    assert!(connect(public, &me).is_err());
    assert!(LeasePtt::request(public, &me, Duration::from_secs(5)).is_err());
}

#[test]
fn passive_receive_denies_the_lease() {
    let fake = FakePtt::new();
    let station = start_with(
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..Config::default()
        },
        Some(Box::new(fake.clone()) as Box<dyn Ptt>),
    )
    .unwrap();
    let me = who(SuitePeer::FathomModem, "modem");
    let err = LeasePtt::request(station.addr(), &me, Duration::from_secs(5)).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(fake.log().iter().all(|&(on, _)| !on));
}

#[test]
fn the_lease_keys_through_a_switch_and_a_second_app_is_denied() {
    let fake = FakePtt::new();
    let station = transmitting(&fake);
    let digital = who(SuitePeer::FathomDigital, "digital");
    let lease = LeasePtt::request(station.addr(), &digital, Duration::from_secs(10)).unwrap();
    assert_eq!(lease.client(), "digital-tx");
    assert!(lease.hold() <= Duration::from_secs(10));

    let cw = who(SuitePeer::FathomCw, "cw");
    let err = LeasePtt::request(station.addr(), &cw, Duration::from_secs(10)).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

    let switch = PttSwitch::new(Box::new(lease), Duration::from_secs(10)).unwrap();
    {
        let guard = switch.key().unwrap();
        assert!(guard.holds());
        wait_until(|| fake.is_keyed() && station.is_keyed());
    }
    wait_until(|| !fake.is_keyed() && !station.is_keyed());
    assert!(!switch.is_keyed());
}

#[test]
fn dropping_the_lease_unkeys_and_frees_it() {
    let fake = FakePtt::new();
    let station = transmitting(&fake);
    let digital = who(SuitePeer::FathomDigital, "digital");
    let mut lease = LeasePtt::request(station.addr(), &digital, Duration::from_secs(10)).unwrap();
    lease.set(true).unwrap();
    wait_until(|| fake.is_keyed());
    drop(lease);
    wait_until(|| !fake.is_keyed() && !station.is_keyed());

    let cw = who(SuitePeer::FathomCw, "cw");
    let next = LeasePtt::request(station.addr(), &cw, Duration::from_secs(10)).unwrap();
    assert_eq!(next.client(), "cw-tx");
}

#[test]
fn the_local_watchdog_unkeys_a_station_lease() {
    let fake = FakePtt::new();
    let station = transmitting(&fake);
    let modem = who(SuitePeer::FathomModem, "modem");
    let lease = LeasePtt::request(station.addr(), &modem, Duration::from_secs(10)).unwrap();
    let switch = PttSwitch::new(Box::new(lease), Duration::from_millis(150)).unwrap();
    let guard = switch.key().unwrap();
    wait_until(|| fake.is_keyed());
    thread::sleep(Duration::from_millis(800));
    assert!(!fake.is_keyed(), "the watchdog left the radio keyed");
    assert!(!station.is_keyed());
    assert!(switch.watchdog_trips() >= 1);
    assert!(!guard.holds());
}

#[test]
fn an_unkey_keeps_the_lease_for_the_next_key() {
    let fake = FakePtt::new();
    let station = transmitting(&fake);
    let digital = who(SuitePeer::FathomDigital, "digital");
    let mut lease = LeasePtt::request(station.addr(), &digital, Duration::from_secs(10)).unwrap();
    for _ in 0..3 {
        lease.set(true).unwrap();
        wait_until(|| fake.is_keyed() && station.is_keyed());
        lease.set(false).unwrap();
        wait_until(|| !fake.is_keyed() && !station.is_keyed());
        // Let the station loop see the unkey before keying again.
        thread::sleep(Duration::from_millis(50));
    }
    let started = Instant::now();
    lease.set(false).unwrap();
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(station.watchdog_trips(), 0);
}

#[test]
fn keying_renews_a_lease_that_ran_out() {
    let fake = FakePtt::new();
    let station = start_with(
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            passive_rx: false,
            max_key: Duration::from_secs(30),
            max_lease: Duration::from_millis(200),
            ..Config::default()
        },
        Some(Box::new(fake.clone()) as Box<dyn Ptt>),
    )
    .unwrap();
    let modem = who(SuitePeer::FathomModem, "modem");
    let mut lease = LeasePtt::request(station.addr(), &modem, Duration::from_secs(10)).unwrap();
    assert_eq!(lease.hold(), Duration::from_millis(200));
    let first = lease.lease();
    thread::sleep(Duration::from_millis(400));
    lease.set(true).unwrap();
    wait_until(|| fake.is_keyed());
    assert_ne!(
        lease.lease(),
        first,
        "an expired lease is granted again under a new number"
    );
    lease.set(false).unwrap();
    wait_until(|| !fake.is_keyed());

    // While the lease is held, another app cannot renew its way in.
    lease.set(true).unwrap();
    let mut cw = LeasePtt::request(
        station.addr(),
        &who(SuitePeer::FathomCw, "cw"),
        Duration::from_secs(1),
    );
    assert!(cw.is_err());
    lease.set(false).unwrap();
    drop(lease);
    cw = LeasePtt::request(
        station.addr(),
        &who(SuitePeer::FathomCw, "cw"),
        Duration::from_secs(1),
    );
    assert!(cw.is_ok());
}

/// Long enough that only the station can have ended the key.
const LONG: Duration = Duration::from_secs(60);

#[test]
fn a_key_the_station_ends_is_noticed() {
    let fake = FakePtt::new();
    let running = fathom_stationd::start_with(
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            passive_rx: false,
            max_key: Duration::from_millis(400),
            ..Config::default()
        },
        Some(Box::new(fake.clone())),
    )
    .unwrap();
    let me = who(SuitePeer::FathomModem, "modem");
    let lease = LeasePtt::request(running.addr(), &me, LONG).unwrap();
    let switch = PttSwitch::new(Box::new(lease), LONG).unwrap();

    // The station's own watchdog.
    let guard = switch.key().unwrap();
    assert!(guard.holds());
    wait_until(|| !guard.holds());
    drop(guard);
    assert_eq!((switch.ended_by_others(), switch.watchdog_trips()), (1, 0));

    // The next key takes a new lease, and an ordinary unkey is not counted.
    let guard = switch.key().unwrap();
    std::thread::sleep(Duration::from_millis(250));
    assert!(guard.holds());
    guard.release().unwrap();
    assert_eq!(switch.ended_by_others(), 1);

    // The station goes away while the radio is keyed.
    let guard = switch.key().unwrap();
    drop(running);
    wait_until(|| !guard.holds());
    assert_eq!(switch.ended_by_others(), 2);
    assert!(!fake.is_keyed());
}
