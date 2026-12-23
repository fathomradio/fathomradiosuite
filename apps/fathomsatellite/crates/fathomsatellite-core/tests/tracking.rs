//! Armed receive tracking, all offline. The station is simulated by the
//! conditions passed on each tick; nothing here talks to equipment. Times
//! are fixed Unix seconds; the observer is the centre of the suite's
//! fictional grid FN31.

use fathomsatellite_core::{
    heard_hz, import_tle, Approval, ArmError, Conditions, FreshnessPolicy, Lease, Limits, Observer,
    Predictor, ReceiveTracker, Request, SearchOptions, StopReason, TrackPhase, TrackerConfig,
};

const ISS_2008: &str = "ISS (ZARYA)
1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  2927
2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.72125391563537";

const DOWNLINK: f64 = 435_850_000.0;

fn predictor() -> Predictor {
    Predictor::new(import_tle(ISS_2008, "fixture", 0).sets.remove(0)).unwrap()
}

fn fn31() -> Observer {
    Observer::new(41.5, -73.0, 0.0, 0.0).unwrap()
}

/// The evening pass over FN31: AOS and LOS, UTC Unix seconds.
fn pass() -> (f64, f64) {
    let start = 1_222_038_000.0;
    let search = predictor()
        .passes(&fn31(), start, start + 3600.0, &SearchOptions::default())
        .unwrap();
    let pass = search.passes[0];
    (pass.start.utc(), pass.end.utc())
}

fn approval(id: u64) -> Approval {
    let (aos, los) = pass();
    Approval {
        id,
        catalog_id: 25544,
        aos_utc: aos,
        los_utc: los,
        lease: Lease {
            id: 70 + id,
            expires_utc: los as i64 + 60,
        },
    }
}

/// A healthy station at `utc`, with the monotonic clock in step.
fn good(utc: f64) -> Conditions {
    Conditions {
        utc,
        monotonic_s: utc - 1_222_000_000.0,
        clock_uncertainty_s: Some(0.2),
        owner_connected: true,
        telemetry_utc: Some(utc - 1.0),
    }
}

fn tracker() -> ReceiveTracker {
    ReceiveTracker::new(predictor(), TrackerConfig::new(fn31(), DOWNLINK))
}

/// Tick once a second from `from` to `to` inclusive, changing the
/// conditions with `adjust`, and collect what was asked for.
fn run(
    tracker: &mut ReceiveTracker,
    from: f64,
    to: f64,
    adjust: impl Fn(Conditions) -> Conditions,
) -> Vec<(f64, Request)> {
    let mut out = Vec::new();
    let mut t = from;
    while t <= to {
        for request in tracker.tick(&adjust(good(t))) {
            out.push((t, request));
        }
        t += 1.0;
    }
    out
}

fn stops(requests: &[(f64, Request)]) -> Vec<(f64, StopReason)> {
    requests
        .iter()
        .filter_map(|(t, r)| match r {
            Request::Stop { reason } => Some((*t, *reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn an_armed_pass_is_tracked_and_released_at_los() {
    let (aos, los) = pass();
    let mut tracker = tracker();
    assert_eq!(tracker.phase(), TrackPhase::Idle);
    tracker.arm(approval(1), &good(aos - 600.0)).unwrap();
    assert_eq!(tracker.phase(), TrackPhase::Armed);

    let requests = run(&mut tracker, aos - 599.0, los + 30.0, |c| c);
    // Nothing before acquisition.
    assert!(
        requests.iter().all(|(t, _)| *t >= aos),
        "{:?}",
        &requests[..3]
    );

    let predictor = predictor();
    let mut points = 0;
    let mut tunes: Vec<f64> = Vec::new();
    for (t, request) in &requests {
        match request {
            Request::Point {
                azimuth_deg,
                elevation_deg,
            } => {
                points += 1;
                let look = predictor.look(&fn31(), *t).unwrap();
                assert!((look.azimuth_deg - azimuth_deg).abs() < 1e-9);
                assert!((look.elevation_deg - elevation_deg).abs() < 1e-9);
                assert!(*elevation_deg >= 0.0 && *elevation_deg <= 90.0);
            }
            Request::TuneReceiver { downlink_hz } => {
                let look = predictor.look(&fn31(), *t).unwrap();
                let expected = heard_hz(DOWNLINK, look.range_rate_km_s).unwrap();
                assert!((downlink_hz - expected).abs() < 1e-6);
                tunes.push(*downlink_hz);
            }
            Request::Stop { .. } | Request::Release { .. } => {}
        }
    }
    // A 1° pointing step and a 10 Hz tuning step: enough requests to follow
    // the pass, not one a second.
    assert!((30..300).contains(&points), "{points} pointing requests");
    assert!(
        tunes.len() > 100 && tunes.len() < 600,
        "{} tunes",
        tunes.len()
    );
    assert!(tunes.windows(2).all(|w| (w[1] - w[0]).abs() >= 10.0));
    // The heard downlink starts above the satellite's and ends below it.
    assert!(tunes[0] > DOWNLINK && *tunes.last().unwrap() < DOWNLINK);

    // At LOS: stop and release, and then silence.
    let end: Vec<&Request> = requests
        .iter()
        .filter(|(t, _)| *t >= los)
        .map(|(_, r)| r)
        .collect();
    assert_eq!(
        end,
        vec![
            &Request::Stop {
                reason: StopReason::PassEnded
            },
            &Request::Release {
                lease: approval(1).lease
            }
        ]
    );
    assert_eq!(tracker.phase(), TrackPhase::Stopped(StopReason::PassEnded));
    assert!(tracker.tick(&good(los + 60.0)).is_empty());
}

#[test]
fn each_loss_stops_and_releases_once() {
    let (aos, los) = pass();
    let mid = aos + 200.0;
    type Adjust = Box<dyn Fn(Conditions) -> Conditions>;
    let cases: Vec<(StopReason, Adjust)> = vec![
        (
            StopReason::OwnerLost,
            Box::new(move |c| Conditions {
                owner_connected: c.utc < mid,
                ..c
            }),
        ),
        (
            StopReason::ClockJump,
            // UTC leaps 5 s ahead of the monotonic clock.
            Box::new(move |c| Conditions {
                utc: if c.utc >= mid { c.utc + 5.0 } else { c.utc },
                ..c
            }),
        ),
        (
            StopReason::ClockUncertain,
            Box::new(move |c| Conditions {
                clock_uncertainty_s: if c.utc >= mid { Some(3.0) } else { Some(0.2) },
                ..c
            }),
        ),
        (
            StopReason::ClockUncertain,
            Box::new(move |c| Conditions {
                clock_uncertainty_s: if c.utc >= mid { None } else { Some(0.2) },
                ..c
            }),
        ),
        (
            StopReason::TelemetryLost,
            // The rotator's last report is from `mid`; 10 s later it is stale.
            Box::new(move |c| Conditions {
                telemetry_utc: Some(c.utc.min(mid) - 1.0),
                ..c
            }),
        ),
    ];
    for (reason, adjust) in cases {
        let mut tracker = tracker();
        tracker.arm(approval(1), &good(aos - 60.0)).unwrap();
        let requests = run(&mut tracker, aos - 59.0, los + 30.0, adjust);
        let stopped = stops(&requests);
        assert_eq!(stopped.len(), 1, "{reason:?}: {stopped:?}");
        let (at, got) = stopped[0];
        assert_eq!(got, reason);
        let expected_at = if reason == StopReason::TelemetryLost {
            mid + 10.0
        } else {
            mid
        };
        assert!((at - expected_at).abs() <= 1.0, "{reason:?} at {at}");
        let releases = requests
            .iter()
            .filter(|(_, r)| matches!(r, Request::Release { .. }))
            .count();
        assert_eq!(releases, 1, "{reason:?}");
        // Nothing after the stop, even once conditions are good again.
        assert!(requests.iter().all(|(t, _)| *t <= at), "{reason:?}");
        assert!(tracker.tick(&good(at + 2.0)).is_empty());
        assert_eq!(tracker.phase(), TrackPhase::Stopped(reason));
    }
}

#[test]
fn nothing_resumes_and_an_approval_arms_once() {
    let (aos, los) = pass();
    let mut tracker = tracker();
    tracker.arm(approval(1), &good(aos - 60.0)).unwrap();
    let lost = Conditions {
        owner_connected: false,
        ..good(aos + 30.0)
    };
    assert!(tracker
        .tick(&good(aos + 29.0))
        .iter()
        .any(|r| matches!(r, Request::Point { .. })));
    assert_eq!(
        tracker.tick(&lost),
        vec![
            Request::Stop {
                reason: StopReason::OwnerLost
            },
            Request::Release {
                lease: approval(1).lease
            }
        ]
    );
    // The owner comes back: still stopped.
    assert!(tracker.tick(&good(aos + 31.0)).is_empty());
    assert_eq!(tracker.phase(), TrackPhase::Stopped(StopReason::OwnerLost));
    // The same approval cannot arm again; a new one can.
    assert_eq!(
        tracker.arm(approval(1), &good(aos + 40.0)),
        Err(ArmError::ApprovalUsed)
    );
    tracker.arm(approval(2), &good(aos + 40.0)).unwrap();
    assert_eq!(
        tracker.arm(approval(3), &good(aos + 41.0)),
        Err(ArmError::Busy)
    );
    let requests = run(&mut tracker, aos + 41.0, los + 5.0, |c| c);
    let stopped = stops(&requests);
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].1, StopReason::PassEnded);
    assert!(stopped[0].0 >= los && stopped[0].0 < los + 1.0);
}

#[test]
fn arming_checks_everything_first() {
    let (aos, los) = pass();
    let now = good(aos - 60.0);
    let refused = |approval: Approval, now: Conditions, config: Option<TrackerConfig>| {
        let mut tracker = match config {
            Some(c) => ReceiveTracker::new(predictor(), c),
            None => tracker(),
        };
        let result = tracker.arm(approval, &now);
        if result.is_err() {
            assert_eq!(
                tracker.phase(),
                TrackPhase::Idle,
                "a refusal changes nothing"
            );
        }
        result.err()
    };
    assert_eq!(refused(approval(1), now, None), None);
    assert_eq!(
        refused(
            Approval {
                catalog_id: 5,
                ..approval(1)
            },
            now,
            None
        ),
        Some(ArmError::WrongSatellite)
    );
    assert_eq!(
        refused(approval(1), good(los), None),
        Some(ArmError::PassOver)
    );
    assert_eq!(
        refused(
            Approval {
                lease: Lease {
                    id: 9,
                    expires_utc: los as i64 - 30
                },
                ..approval(1)
            },
            now,
            None
        ),
        Some(ArmError::LeaseTooShort)
    );
    for uncertainty in [None, Some(1.5), Some(f64::NAN)] {
        assert_eq!(
            refused(
                approval(1),
                Conditions {
                    clock_uncertainty_s: uncertainty,
                    ..now
                },
                None
            ),
            Some(ArmError::ClockUntrusted)
        );
    }
    assert_eq!(
        refused(
            approval(1),
            Conditions {
                owner_connected: false,
                ..now
            },
            None
        ),
        Some(ArmError::OwnerAbsent)
    );
    // The elements are about 1.4 days old at this pass.
    let strict = TrackerConfig {
        freshness: FreshnessPolicy {
            fresh_days: 0.5,
            stale_days: 1.0,
            future_days: 1.0,
        },
        ..TrackerConfig::new(fn31(), DOWNLINK)
    };
    assert_eq!(
        refused(approval(1), now, Some(strict)),
        Some(ArmError::ElementsStale)
    );
}

#[test]
fn elements_going_stale_mid_pass_stop_tracking() {
    let (aos, los) = pass();
    let epoch = predictor().set().epoch_unix();
    // The stale limit falls 200 s into the pass.
    let stale_days = (aos + 200.0 - epoch) / 86_400.0;
    let config = TrackerConfig {
        freshness: FreshnessPolicy {
            fresh_days: 0.5,
            stale_days,
            future_days: 1.0,
        },
        ..TrackerConfig::new(fn31(), DOWNLINK)
    };
    let mut tracker = ReceiveTracker::new(predictor(), config);
    tracker.arm(approval(1), &good(aos - 10.0)).unwrap();
    let requests = run(&mut tracker, aos - 9.0, los, |c| c);
    let stopped = stops(&requests);
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].1, StopReason::ElementsStale);
    assert!((stopped[0].0 - (aos + 200.0)).abs() <= 1.0);
}

#[test]
fn local_stop_and_lease_revocation() {
    let (aos, _) = pass();
    let mut tracker = tracker();
    assert!(tracker.local_stop().is_empty(), "nothing to stop");
    tracker.arm(approval(1), &good(aos - 60.0)).unwrap();
    assert_eq!(
        tracker.local_stop(),
        vec![
            Request::Stop {
                reason: StopReason::LocalStop
            },
            Request::Release {
                lease: approval(1).lease
            }
        ]
    );
    assert!(tracker.local_stop().is_empty());
    tracker.arm(approval(2), &good(aos - 30.0)).unwrap();
    assert_eq!(
        tracker.lease_revoked().first(),
        Some(&Request::Stop {
            reason: StopReason::LeaseRevoked
        })
    );
    assert!(tracker.lease_revoked().is_empty());
}

#[test]
fn pointing_stays_inside_the_limits_while_tuning_goes_on() {
    // The pass peaks near 49°; this antenna stops at 30°.
    let (aos, los) = pass();
    let config = TrackerConfig {
        limits: Limits {
            max_elevation_deg: 30.0,
            ..Limits::default()
        },
        ..TrackerConfig::new(fn31(), DOWNLINK)
    };
    let mut tracker = ReceiveTracker::new(predictor(), config);
    tracker.arm(approval(1), &good(aos - 5.0)).unwrap();
    let requests = run(&mut tracker, aos - 4.0, los, |c| c);
    let predictor = predictor();
    let mut tuned_while_high = 0;
    for (t, request) in &requests {
        let high = predictor.look(&fn31(), *t).unwrap().elevation_deg > 30.0;
        match request {
            Request::Point { elevation_deg, .. } => assert!(*elevation_deg <= 30.0),
            Request::TuneReceiver { .. } if high => tuned_while_high += 1,
            _ => {}
        }
    }
    assert!(tuned_while_high > 10);
    // Pointing resumes on the way down.
    let (peak_t, _) = requests
        .iter()
        .filter(|(_, r)| matches!(r, Request::TuneReceiver { .. }))
        .map(|(t, _)| (*t, predictor.look(&fn31(), *t).unwrap().elevation_deg))
        .fold((0.0, 0.0), |a, b| if b.1 > a.1 { b } else { a });
    assert!(requests
        .iter()
        .any(|(t, r)| *t > peak_t && matches!(r, Request::Point { .. })));
}

#[test]
fn tuning_can_look_ahead_and_keep_to_whole_steps() {
    let (aos, los) = pass();
    let mid = (aos + los) / 2.0;
    let tuned = |lead_s: f64, grid: f64| {
        let config = TrackerConfig {
            lead_s,
            limits: Limits {
                tuning_grid_hz: grid,
                ..Limits::default()
            },
            ..TrackerConfig::new(fn31(), DOWNLINK)
        };
        let mut tracker = ReceiveTracker::new(predictor(), config);
        tracker.arm(approval(1), &good(aos - 60.0)).unwrap();
        run(&mut tracker, aos - 59.0, mid + 1.0, |c| c)
            .into_iter()
            .filter_map(|(_, r)| match r {
                Request::TuneReceiver { downlink_hz } => Some(downlink_hz),
                _ => None,
            })
            .next_back()
            .unwrap()
    };
    // The satellite goes from coming to leaving, so later is lower.
    let ahead = tuned(0.0, 0.0) - tuned(2.0, 0.0);
    assert!((50.0..1_000.0).contains(&ahead), "{ahead}");
    let whole = tuned(0.0, 1_000.0);
    assert!((whole / 1_000.0).fract().abs() < 1e-6);
    assert!((whole - tuned(0.0, 0.0)).abs() <= 600.0);
}
