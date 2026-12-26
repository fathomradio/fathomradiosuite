//! Stable identity for spots and contacts on the bus (station API 1.2).
//!
//! A publisher gives each spot or contact an `event_id` once and sends the
//! same ID on every retry or replay. A receiver that has already stored that
//! ID ignores the copy, so a reconnect never duplicates a contact.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A fresh event ID: 32 lowercase hex digits.
///
/// It mixes the time, the process id and a per-process counter through two
/// independently seeded hashers, so IDs differ across processes, restarts
/// and calls. It is an identifier, not a secret.
#[must_use]
pub fn new_event_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let half = |salt: u64| {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u64(count);
        h.write_u32(pid);
        h.write_u64(salt);
        h.finish()
    };
    format!("{:016x}{:016x}", half(1), half(2))
}

/// A deterministic event ID for a source that assigns none, built from the
/// fields that identify the event. The same parts always give the same ID,
/// across processes and versions (64-bit FNV-1a over the parts, each
/// followed by a 0x1f separator).
#[must_use]
pub fn derived_event_id(namespace: &str, parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.bytes().chain(std::iter::once(0x1f)) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{namespace}-{hash:016x}")
}

/// UTC now, milliseconds since 1970.
#[must_use]
pub fn utc_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn fresh_ids_are_hex_and_distinct() {
        let ids: HashSet<String> = (0..10_000).map(|_| new_event_id()).collect();
        assert_eq!(ids.len(), 10_000);
        for id in ids.iter().take(10) {
            assert_eq!(id.len(), 32);
            assert!(id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        }
    }

    #[test]
    fn notices_from_older_peers_have_no_identity() {
        // A 1.1 spot: no event_id, no utc_ms.
        let json = r#"{"type":"spot","spot":{"call":"K1ABC","freq_hz":7030000,"mode":"CW",
            "snr":12,"grid":"","comment":"","peer":"fathom_cw"}}"#;
        let event: crate::SuiteEvent = serde_json::from_str(json).unwrap();
        let crate::SuiteEvent::Spot { spot } = event else {
            panic!("not a spot");
        };
        assert_eq!(spot.event_id, "");
        assert_eq!(spot.utc_ms, None);
        // Written back, the empty fields stay out, so a 1.1 reader sees what it expects.
        let back = serde_json::to_string(&crate::SuiteEvent::Spot { spot }).unwrap();
        assert!(
            !back.contains("event_id") && !back.contains("utc_ms"),
            "{back}"
        );
    }

    #[test]
    fn derived_ids_are_stable_and_separate_parts() {
        let a = derived_event_id("wsjtx", &["K1ABC", "20261217", "1944", "FT8"]);
        assert_eq!(
            a,
            derived_event_id("wsjtx", &["K1ABC", "20261217", "1944", "FT8"])
        );
        assert!(a.starts_with("wsjtx-") && a.len() == "wsjtx-".len() + 16);
        assert_ne!(
            a,
            derived_event_id("wsjtx", &["K1ABC", "20261217", "1945", "FT8"])
        );
        // The separator keeps "AB"+"C" apart from "A"+"BC".
        assert_ne!(
            derived_event_id("x", &["AB", "C"]),
            derived_event_id("x", &["A", "BC"])
        );
        // FNV-1a of the empty input is the offset basis: pins the algorithm.
        assert_eq!(derived_event_id("x", &[]), "x-cbf29ce484222325");
    }

    #[test]
    fn map_notice_json_and_problems() {
        let json = r#"{"type":"map_observation","observation":{"event_id":"sat-1",
            "layer":"satellite","label":"AO-91 pass","utc_ms":1797782400000,
            "locator":"FN31","predicted":true,"source":"fathomsatellite"}}"#;
        let event: crate::SuiteEvent = serde_json::from_str(json).unwrap();
        let crate::SuiteEvent::MapObservation { observation } = event else {
            panic!("not a map observation");
        };
        assert_eq!(observation.lat, None);
        assert!(observation.predicted);
        assert_eq!(observation.problem(), None);
        // Absent options stay absent when written back.
        let back = serde_json::to_string(&crate::SuiteEvent::MapObservation {
            observation: observation.clone(),
        })
        .unwrap();
        assert!(!back.contains("lat") && !back.contains("freq_hz"), "{back}");

        let mut bad = observation.clone();
        bad.lat = Some(91.0);
        bad.lon = Some(0.0);
        assert_eq!(
            bad.problem(),
            Some("map observation coordinate is out of range")
        );
        bad.lat = Some(f64::NAN);
        assert_eq!(
            bad.problem(),
            Some("map observation coordinate is out of range")
        );
        let mut bad = observation.clone();
        bad.event_id = " ".into();
        assert_eq!(bad.problem(), Some("map observation needs an event_id"));
        let mut bad = observation;
        bad.label = String::new();
        assert_eq!(
            bad.problem(),
            Some("map observation needs a layer, a label and a source")
        );
    }

    #[test]
    fn point_request_json_and_problems() {
        let json = r#"{"type":"point_request","request":{"request_id":"p1",
            "target":"K1ABC","azimuth_deg":49.6}}"#;
        let event: crate::SuiteEvent = serde_json::from_str(json).unwrap();
        let crate::SuiteEvent::PointRequest { request } = event else {
            panic!("not a point request");
        };
        assert_eq!(request.problem(), None);
        assert_eq!(request.elevation_deg, None);
        let text = serde_json::to_string(&request).unwrap();
        assert!(
            !text.contains("client") && !text.contains("long_path"),
            "{text}"
        );
        for (bad, why) in [
            (
                f64::NAN,
                "point request azimuth must be at least 0 and under 360",
            ),
            (
                -0.5,
                "point request azimuth must be at least 0 and under 360",
            ),
        ] {
            let r = crate::PointRequest {
                azimuth_deg: bad,
                ..request.clone()
            };
            assert_eq!(r.problem(), Some(why));
        }
        let r = crate::PointRequest {
            elevation_deg: Some(f64::NAN),
            ..request.clone()
        };
        assert_eq!(
            r.problem(),
            Some("point request elevation must be between -90 and 90")
        );
        let r = crate::PointRequest {
            lat: Some(0.0),
            lon: Some(181.0),
            ..request
        };
        assert_eq!(
            r.problem(),
            Some("point request coordinate is out of range")
        );
        // A 1.5 reader sees an event it does not know.
        assert!(crate::ApiVersion::SHAPES < crate::ApiVersion::POINTING);
    }

    #[test]
    fn draft_request_json_and_problems() {
        let json = r#"{"type":"draft_request","request":{"request_id":"d1",
            "call":"K1ABC","freq_hz":7030100,"mode":"CW"}}"#;
        let event: crate::SuiteEvent = serde_json::from_str(json).unwrap();
        let crate::SuiteEvent::DraftRequest { request } = event else {
            panic!("not a draft request");
        };
        assert_eq!(request.problem(), None);
        let text = serde_json::to_string(&request).unwrap();
        for absent in ["client", "utc_ms", "grid", "note", "exchange"] {
            assert!(!text.contains(absent), "{text}");
        }
        type Change = fn(&mut crate::DraftRequest);
        let bad: [(Change, &str); 8] = [
            (|r| r.exchange_rcvd = "x".repeat(41), "longer than 40"),
            (|r| r.exchange_sent = "2A\tCT".into(), "control character"),
            (|r| r.request_id.clear(), "a request_id, a call and a mode"),
            (|r| r.mode = " ".into(), "a request_id, a call and a mode"),
            (|r| r.call = "K1 ABC".into(), "letters, digits and slashes"),
            (|r| r.freq_hz = 0, "needs a frequency"),
            (|r| r.note = "x".repeat(201), "longer than 200"),
            (|r| r.note = "a\nb".into(), "control character"),
        ];
        for (change, why) in bad {
            let mut r = request.clone();
            change(&mut r);
            assert!(r.problem().is_some_and(|p| p.contains(why)), "{r:?}");
        }
        assert!(crate::ApiVersion::MESSAGES < crate::ApiVersion::DRAFTS);
    }

    #[test]
    fn contest_state_json_and_problems() {
        let json = r#"{"type":"contest_state","state":{"contest":"ARRL-FIELD-DAY","exchange":"1D EMA","unassisted":true}}"#;
        let event: crate::SuiteEvent = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&event).unwrap(), json);
        let none: crate::SuiteEvent =
            serde_json::from_str(r#"{"type":"contest_state","state":{}}"#).unwrap();
        let crate::SuiteEvent::ContestState { state } = none else {
            panic!("not a contest state");
        };
        assert_eq!(state.problem(), None);
        let long = crate::ContestState {
            exchange: "x".repeat(41),
            ..state
        };
        assert!(long.problem().is_some());
    }

    #[test]
    fn message_request_json_and_problems() {
        let json = r#"{"type":"message_request","request":{"request_id":"m1",
            "kind":"cw","text":"K1ABC 5NN MA","label":"F2"}}"#;
        let event: crate::SuiteEvent = serde_json::from_str(json).unwrap();
        let crate::SuiteEvent::MessageRequest { request } = event else {
            panic!("not a message request");
        };
        assert_eq!(request.problem(), None);
        assert_eq!(request.kind, crate::MessageKind::Cw);
        let text = serde_json::to_string(&request).unwrap();
        assert!(!text.contains("client") && !text.contains("wpm"), "{text}");
        let with = |text: &str| crate::MessageRequest {
            text: text.into(),
            ..request.clone()
        };
        assert_eq!(with("CQ TEST <AR>").problem(), None);
        assert_eq!(
            with(" ").problem(),
            Some("message request needs a request_id and text")
        );
        assert_eq!(
            with("CQ\u{7}").problem(),
            Some("message request text has a control character")
        );
        assert_eq!(
            with("73 ☺").problem(),
            Some("message request text has a character CW cannot send")
        );
        assert_eq!(
            with(&"E".repeat(201)).problem(),
            Some("message request text is longer than 200 characters")
        );
        // A voice request names a recording, so CW's alphabet does not apply.
        let voice = crate::MessageRequest {
            kind: crate::MessageKind::Voice,
            text: "cq_ssb ☺".into(),
            ..request.clone()
        };
        assert_eq!(voice.problem(), None);
        let fast = crate::MessageRequest {
            wpm: Some(61),
            ..request
        };
        assert_eq!(
            fast.problem(),
            Some("message request speed must be 5 to 60 wpm")
        );
        let stop: crate::SuiteEvent =
            serde_json::from_str(r#"{"type":"message_stop","stop":{}}"#).unwrap();
        assert_eq!(
            stop,
            crate::SuiteEvent::MessageStop {
                stop: crate::MessageStop::default()
            }
        );
        assert!(crate::ApiVersion::POINTING < crate::ApiVersion::MESSAGES);
    }

    #[test]
    fn message_change_json_and_problems() {
        let json = r#"{"type":"message_change","change":{"request_id":"m1","text":"K1ABC 5NN"}}"#;
        let event: crate::SuiteEvent = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&event).unwrap(), json);
        let crate::SuiteEvent::MessageChange { change } = event else {
            panic!("not a message change");
        };
        assert_eq!(change.problem(), None);
        for text in ["", " ", "K1ABC\n", "K1ABC%", &"E".repeat(201)] {
            let text = text.to_string();
            let wrong = crate::MessageChange {
                text,
                ..change.clone()
            };
            assert!(wrong.problem().is_some(), "{wrong:?}");
        }
    }

    #[test]
    fn message_state_json_and_problems() {
        let json = r#"{"type":"message_state","state":{"request_id":"m1","phase":"refused","note":"not armed"}}"#;
        let event: crate::SuiteEvent = serde_json::from_str(json).unwrap();
        assert_eq!(serde_json::to_string(&event).unwrap(), json);
        let crate::SuiteEvent::MessageState { state } = event else {
            panic!("not a message state");
        };
        assert_eq!(state.problem(), None);
        let nameless = crate::MessageState::default();
        assert!(nameless.problem().is_some_and(|p| p.contains("request_id")));
        let long = crate::MessageState {
            note: "x".repeat(301),
            ..state
        };
        assert!(long.problem().is_some_and(|p| p.contains("too long")));
        assert!(crate::ApiVersion::VOICE < crate::ApiVersion::MESSAGE_STATE);
    }

    #[test]
    fn map_notice_shapes() {
        let json = r#"{"event_id":"pass:25544:1","layer":"satellite","label":"ISS",
            "lat":51.0,"lon":179.0,"footprint_km":2200.0,
            "path":[[50.0,178.0],[51.0,179.0],[52.0,-179.5]],"source":"fathomsatellite"}"#;
        let notice: crate::MapNotice = serde_json::from_str(json).unwrap();
        assert_eq!(notice.path.len(), 3);
        assert_eq!(notice.problem(), None);
        // A 1.4 notice has neither, and neither is written when absent.
        let plain = crate::MapNotice {
            path: Vec::new(),
            footprint_km: None,
            ..notice.clone()
        };
        let text = serde_json::to_string(&plain).unwrap();
        assert!(
            !text.contains("path") && !text.contains("footprint"),
            "{text}"
        );

        let mut bad = notice.clone();
        bad.path.push([0.0, 181.0]);
        assert_eq!(
            bad.problem(),
            Some("map observation path point is out of range")
        );
        bad.path = vec![[0.0, 0.0]; crate::MapNotice::MAX_PATH + 1];
        assert_eq!(
            bad.problem(),
            Some("map observation path has too many points")
        );
        let mut bad = notice.clone();
        bad.lat = None;
        bad.lon = None;
        assert_eq!(
            bad.problem(),
            Some("map observation footprint needs a position")
        );
        for km in [0.0, -1.0, f64::INFINITY, 30_000.0] {
            let mut bad = notice.clone();
            bad.footprint_km = Some(km);
            assert_eq!(
                bad.problem(),
                Some("map observation footprint is out of range")
            );
        }
    }

    #[test]
    fn new_peer_names_are_unreadable_before_1_4() {
        use crate::{ApiVersion, SuiteEvent, SuitePeer};
        let claim = |peer| SuiteEvent::Claim {
            peer,
            client: "c".into(),
        };
        let old = ApiVersion::new(1, 3);
        assert!(claim(SuitePeer::FathomCw).readable_by(old));
        assert!(!claim(SuitePeer::FathomSatellite).readable_by(old));
        assert!(!claim(SuitePeer::FathomSdr).readable_by(old));
        assert!(claim(SuitePeer::FathomSdr).readable_by(ApiVersion::CURRENT));
        assert!(SuiteEvent::Fault { text: "x".into() }.readable_by(ApiVersion::ORIGINAL));
        assert_eq!(SuitePeer::FathomSdr.as_str(), "fathomsdr");
        assert_eq!(
            serde_json::to_string(&SuitePeer::FathomSatellite).unwrap(),
            "\"fathom_satellite\""
        );
    }
}
