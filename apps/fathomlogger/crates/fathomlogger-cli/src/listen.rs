//! `listen`: store contacts from the station bus, and `review`: list or
//! dismiss contacts held because a replay differed from the stored one.
//!
//! The listener only reads. After the hello it sends nothing to the station,
//! so it never tunes or keys the radio. A dropped station is retried, and a
//! replay after the reconnect leaves one contact.

use std::net::SocketAddr;
use std::thread;
use std::time::{Duration, Instant};

use fathomlogger_core::LogbookStore;
use fathomlogger_db::SqliteLogbook;
use fathomlogger_ipc::{ingest, station_at, Ingested, StationLink};

/// How long to wait before trying an absent or dropped station again.
const RETRY: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(250);

const LISTEN_USAGE: &str = "usage: fathomlogger listen DB [--seconds N] [--station 127.0.0.1:PORT]";
const REVIEW_USAGE: &str = "usage: fathomlogger review DB [--dismiss ID]";

#[derive(Default)]
struct Tally {
    stored: u64,
    replays: u64,
    filled: u64,
    held: u64,
    rejected: u64,
}

pub fn listen(args: Vec<String>) -> Result<String, String> {
    let mut args = args.into_iter();
    let path = args
        .next()
        .filter(|a| !a.starts_with("--"))
        .ok_or(LISTEN_USAGE)?;
    let mut seconds = None;
    let mut addr: SocketAddr = ([127, 0, 0, 1], 7311).into();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(LISTEN_USAGE)?;
        match flag.as_str() {
            "--seconds" => {
                seconds = Some(value.parse::<u64>().map_err(|_| LISTEN_USAGE.to_string())?)
            }
            "--station" => addr = value.parse().map_err(|_| LISTEN_USAGE.to_string())?,
            _ => return Err(LISTEN_USAGE.into()),
        }
    }
    if !addr.ip().is_loopback() {
        return Err(format!("the station must be on loopback, not {addr}"));
    }
    let mut db = SqliteLogbook::open(&path).map_err(|e| format!("{path}: {e}"))?;
    let deadline = seconds.map(|s| Instant::now() + Duration::from_secs(s));
    let left =
        |deadline: Option<Instant>| deadline.map(|d| d.saturating_duration_since(Instant::now()));
    let mut tally = Tally::default();
    let mut said_standalone = false;
    while left(deadline) != Some(Duration::ZERO) {
        match station_at(addr).map_err(|e| e.to_string())? {
            StationLink::Live(mut session) => {
                said_standalone = false;
                println!("connected to the station at {addr}");
                loop {
                    if left(deadline) == Some(Duration::ZERO) {
                        break;
                    }
                    let event = match session.recv_timeout(TICK) {
                        Ok(Some(event)) => event,
                        Ok(None) => continue,
                        Err(err) => {
                            println!("station dropped ({err}); retrying");
                            break;
                        }
                    };
                    if let Some(outcome) = ingest(&event, |k, q| db.insert_qso_once(k, q)) {
                        println!("{}", describe(&outcome, &mut tally));
                    }
                }
            }
            StationLink::Standalone { reason } => {
                if !said_standalone {
                    println!("standalone: {reason}; retrying");
                    said_standalone = true;
                }
            }
        }
        let pause = left(deadline).map_or(RETRY, |l| l.min(RETRY));
        thread::sleep(pause);
    }
    Ok(format!(
        "stored {}, completed {}, replays {}, held for review {}, rejected {}",
        tally.stored, tally.filled, tally.replays, tally.held, tally.rejected
    ))
}

fn describe(outcome: &Ingested, tally: &mut Tally) -> String {
    match outcome {
        Ingested::Stored { id, call } => {
            tally.stored += 1;
            format!("stored {call} as #{}", id.0)
        }
        Ingested::Replay { id, call } => {
            tally.replays += 1;
            format!("replay of {call} #{}; unchanged", id.0)
        }
        Ingested::Filled { id, call } => {
            tally.filled += 1;
            format!("{call} #{} completed with fields it lacked", id.0)
        }
        Ingested::HeldForReview { id, call } => {
            tally.held += 1;
            format!(
                "{call} #{} offered again with different details; held for review",
                id.0
            )
        }
        Ingested::Rejected { reason } => {
            tally.rejected += 1;
            format!("rejected a contact: {reason}")
        }
    }
}

pub fn review(args: Vec<String>) -> Result<String, String> {
    let (path, dismiss) = match args.as_slice() {
        [path] => (path, None),
        [path, flag, id] if flag == "--dismiss" => (
            path,
            Some(id.parse::<i64>().map_err(|_| REVIEW_USAGE.to_string())?),
        ),
        _ => return Err(REVIEW_USAGE.into()),
    };
    let db = SqliteLogbook::open(path).map_err(|e| format!("{path}: {e}"))?;
    if let Some(id) = dismiss {
        return if db.dismiss_review(id).map_err(|e| e.to_string())? {
            Ok(format!(
                "dismissed review {id}; the stored contact is unchanged"
            ))
        } else {
            Err(format!("no review {id}"))
        };
    }
    let held = db.reviews().map_err(|e| e.to_string())?;
    if held.is_empty() {
        return Ok("nothing held for review".into());
    }
    let mut lines = Vec::new();
    for h in held {
        let stored = db.get_qso(h.stored).map_err(|e| e.to_string())?;
        lines.push(format!("review {} ({})", h.id, h.key));
        lines.push(format!(
            "  stored  #{}: {}",
            h.stored.0,
            stored.as_ref().map_or("missing".into(), summary)
        ));
        lines.push(format!("  offered     {}", summary(&h.offered)));
    }
    Ok(lines.join("\n"))
}

fn summary(q: &fathomlogger_core::Qso) -> String {
    let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
    format!(
        "{} {} {}Z {} Hz {} sent {} rcvd {}",
        q.call.as_str(),
        q.qso_date.to_adif(),
        q.time_on.to_adif(),
        q.freq_hz.map_or("-".into(), |hz| hz.to_string()),
        q.mode
            .as_ref()
            .map_or("-", fathomlogger_core::Mode::as_adif),
        opt(&q.rst_sent),
        opt(&q.rst_rcvd),
    )
}
