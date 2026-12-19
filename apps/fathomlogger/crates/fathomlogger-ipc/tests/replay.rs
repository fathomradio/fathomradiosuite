//! A `qso_logged` event read off the wire twice, as a reconnect replays it,
//! leaves one contact in the SQLite log.

use fathom_ipc::{Decoder, FRAME_HEADER};
use fathomlogger_core::{LogbookStore, Saved};
use fathomlogger_db::SqliteLogbook;
use fathomlogger_ipc::{contact, SuiteEvent};

fn frame(json: &str) -> Vec<u8> {
    let mut bytes = b"FIPC".to_vec();
    bytes.extend([1, 0]);
    bytes.extend((json.len() as u32).to_be_bytes());
    bytes.extend(json.as_bytes());
    assert_eq!(bytes.len(), FRAME_HEADER + json.len());
    bytes
}

fn store_twice(json: &str) -> (SqliteLogbook, Saved, Saved) {
    let mut wire = frame(json);
    wire.extend(frame(json));
    let events = Decoder::new().push(&wire).unwrap();
    assert_eq!(events.len(), 2);
    let mut db = SqliteLogbook::open_in_memory().unwrap();
    let mut saved = events.iter().map(|event| match event {
        SuiteEvent::QsoLogged { qso } => {
            let (qso, key) = contact(qso).unwrap();
            db.insert_qso_once(&key, &qso).unwrap()
        }
        other => panic!("unexpected {other:?}"),
    });
    let (first, second) = (saved.next().unwrap(), saved.next().unwrap());
    drop(saved);
    (db, first, second)
}

const BODY: &str = r#""call":"K1ABC","freq_hz":14074000,"mode":"FT8","grid":"FN31","time_on":"20261217 194415","rst_sent":"-10","rst_rcvd":"-12","adif":"""#;

#[test]
fn an_api_1_2_notice_is_stored_once_by_its_event_id() {
    let json = format!(
        r#"{{"type":"qso_logged","qso":{{{BODY},"event_id":"wsjtx-qso-00c0ffee00c0ffee","utc_ms":1797536655000}}}}"#
    );
    let (db, first, second) = store_twice(&json);
    assert!(first.inserted());
    assert_eq!(
        second,
        Saved::AlreadyStored {
            id: first.id(),
            differs: false
        }
    );
    assert_eq!(db.search("", 10).unwrap().len(), 1);
}

#[test]
fn an_api_1_1_notice_without_an_id_is_stored_once_by_its_fingerprint() {
    let json = format!(r#"{{"type":"qso_logged","qso":{{{BODY}}}}}"#);
    let (db, first, second) = store_twice(&json);
    assert!(first.inserted());
    assert!(!second.inserted());
    assert_eq!(db.search("", 10).unwrap().len(), 1);
}
