//! A report as one line of text.

use std::fmt::Write as _;

use super::aprs::maidenhead;
use super::{Aprs, Message, Position, Report};

/// One line for a report: monitor header, then what the frame says.
#[must_use]
pub fn describe(r: &Report) -> String {
    let mut line = format!("{} ", r.frame);
    match &r.aprs {
        None => {
            let _ = write!(
                line,
                "{:?} frame, {} bytes",
                r.frame.kind(),
                r.frame.info.len()
            );
        }
        Some(Err(e)) => {
            let _ = write!(line, "APRS not readable: {e}");
        }
        Some(Ok(Aprs::Position(p))) => write_position(&mut line, p),
        Some(Ok(Aprs::MicE {
            position,
            status,
            speed_knots,
            course_deg,
        })) => {
            let mut position = position.clone();
            let comment = std::mem::take(&mut position.comment);
            let _ = write!(line, "Mic-E {status} ");
            write_position(&mut line, &position);
            let _ = write!(line, " {speed_knots} kn");
            if let Some(c) = course_deg {
                let _ = write!(line, " course {c}");
            }
            if !comment.is_empty() {
                let _ = write!(line, " {comment:?}");
            }
        }
        Some(Ok(Aprs::Status { text, .. })) => {
            let _ = write!(line, "status {text:?}");
        }
        Some(Ok(Aprs::Message(m))) => {
            let _ = match m {
                Message::Text { to, text, id } => match id {
                    Some(id) => write!(line, "message to {to} {text:?} (id {id})"),
                    None => write!(line, "message to {to} {text:?}"),
                },
                Message::Ack { to, id } => write!(line, "ack to {to} for {id}"),
                Message::Rej { to, id } => write!(line, "rej to {to} for {id}"),
            };
        }
        Some(Ok(Aprs::NotDecoded { kind })) => {
            let _ = write!(line, "{kind} report, not decoded yet");
        }
        Some(Ok(Aprs::Other { data_type })) => {
            let _ = write!(line, "APRS data type {data_type:?}, not decoded");
        }
    }
    if r.duplicate {
        line.push_str(" (duplicate)");
    }
    line
}

fn write_position(line: &mut String, p: &Position) {
    let _ = write!(
        line,
        "position {:.5} {:.5} {} ±{} m symbol {}{}",
        p.lat,
        p.lon,
        maidenhead(p.lat, p.lon),
        if p.precision_m < 1.0 {
            format!("{:.1}", p.precision_m)
        } else {
            format!("{:.0}", p.precision_m)
        },
        p.symbol.0,
        p.symbol.1
    );
    if let Some(t) = &p.timestamp {
        let _ = write!(line, " at {t}");
    }
    if !p.comment.is_empty() {
        let _ = write!(line, " {:?}", p.comment);
    }
}
