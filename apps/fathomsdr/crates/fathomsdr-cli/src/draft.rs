//! Offer the logger a contact for what is heard in a recording.
//!
//! The logger opens it for review and saves nothing by itself. The frequency
//! is the one listened on, never the centre of the capture.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use fathom_ipc::{
    ApiVersion, ConnectOptions, DraftRequest, Session, StationLink, SuiteEvent, SuitePeer,
};
use fathomsdr_core::{format_utc, Recording};

use crate::open_recording;

const ANSWER: Duration = Duration::from_secs(2);

pub fn draft(meta: &str, rest: &[String]) -> Result<(), String> {
    let mut words = Vec::new();
    let mut at_s = 0.0_f64;
    let mut note = String::new();
    let mut station = SocketAddr::from((Ipv4Addr::LOCALHOST, fathom_ipc::DEFAULT_PORT));
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        let mut value = || iter.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--at" => {
                at_s = value()?
                    .parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s >= 0.0)
                    .ok_or("--at takes seconds into the recording")?;
            }
            "--note" => note.clone_from(value()?),
            "--station" => {
                station = value()?
                    .parse()
                    .map_err(|_| "--station takes an address such as 127.0.0.1:7311")?;
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            word => words.push(word),
        }
    }
    let [tuned, call] = words[..] else {
        return Err("draft takes FREQ_HZ:MODE and a CALL".into());
    };
    if !station.ip().is_loopback() {
        return Err(format!("--station: {station} is not loopback"));
    }
    let (hz, mode) = tuned
        .split_once(':')
        .and_then(|(hz, mode)| {
            Some((
                hz.parse::<u64>().ok()?,
                adif_mode(&mode.to_ascii_lowercase())?,
            ))
        })
        .ok_or("draft takes FREQ_HZ:MODE, with am, fm, usb, lsb or cw")?;
    let (recording, _) = open_recording(meta, None)?;
    let utc_ms = place(&recording, at_s, hz)?;
    let request = DraftRequest {
        request_id: format!("sdr:{hz}:{call}:{}", utc_ms.unwrap_or(at_s as i64)),
        call: call.to_ascii_uppercase(),
        freq_hz: hz,
        mode: mode.into(),
        utc_ms,
        note,
        ..DraftRequest::default()
    };
    if let Some(problem) = request.problem() {
        return Err(problem.into());
    }
    offer(station, request.clone())?;
    let when = utc_ms
        .and_then(|ms| format_utc(i128::from(ms) * 1_000_000))
        .unwrap_or_else(|| "time unknown".to_owned());
    println!(
        "offered to the logger | {} | {hz} Hz | {mode} | {when}",
        request.call
    );
    Ok(())
}

fn adif_mode(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "am" => "AM",
        "fm" => "FM",
        "usb" | "lsb" => "SSB",
        "cw" => "CW",
        _ => return None,
    })
}

/// When that was, or why nothing could be heard there.
fn place(recording: &Recording, at_s: f64, hz: u64) -> Result<Option<i64>, String> {
    let sample = (at_s * recording.sample_rate) as u64;
    let segment = recording
        .segments
        .iter()
        .rev()
        .find(|s| s.sample_start <= sample)
        .ok_or("the recording is empty")?;
    let center = segment
        .frequency_hz
        .ok_or("the recording does not say what frequency it was made on")?;
    if (hz as f64 - center).abs() > recording.sample_rate / 2.0 {
        return Err(format!(
            "{hz} Hz is outside the recording, which is {} Hz wide around {center} Hz there",
            recording.sample_rate
        ));
    }
    let into_ms = (sample - segment.sample_start) as f64 / recording.sample_rate * 1_000.0;
    Ok(segment
        .utc_ns
        .and_then(|ns| i64::try_from(ns / 1_000_000).ok())
        .map(|ms| ms + into_ms as i64))
}

/// Hand it to the station when a logger that takes drafts is there. The
/// station keeps nothing for later.
fn offer(addr: SocketAddr, request: DraftRequest) -> Result<(), String> {
    let link = fathom_ipc::open(&ConnectOptions {
        addr,
        peer: SuitePeer::FathomSdr,
        version: env!("CARGO_PKG_VERSION").into(),
        client: "fathomsdr".into(),
        timeout: ANSWER,
    })
    .map_err(|e| e.to_string())?;
    let mut session = match link {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => {
            return Err(format!(
                "no draft was sent: no Fathom Station answers ({reason})"
            ))
        }
    };
    if !has_logger(&mut session)? {
        return Err("no draft was sent: FathomLogger is not connected to the station".into());
    }
    session
        .send(&SuiteEvent::DraftRequest { request })
        .map_err(|e| format!("station at {addr}: {e}"))
}

fn has_logger(session: &mut Session) -> Result<bool, String> {
    session
        .send(&SuiteEvent::DiagnosticsRequest {
            client: "fathomsdr".into(),
        })
        .map_err(|e| e.to_string())?;
    let until = Instant::now() + ANSWER;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match session.recv_timeout(left).map_err(|e| e.to_string())? {
            Some(SuiteEvent::Diagnostics { report }) => {
                return Ok(report.clients.iter().any(|c| {
                    c.peer == SuitePeer::FathomLogger && c.api.supports(ApiVersion::DRAFTS)
                }));
            }
            Some(_) => {}
            None => break,
        }
    }
    Err("the station did not say which programs are connected".into())
}
