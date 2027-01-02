//! A report as one line of text.

use std::fmt::{self, Write as _};

use super::aprs::maidenhead;
use super::{Aprs, Message, Position, Report, Telemetry, Weather};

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
        Some(Ok(aprs)) => write_aprs(&mut line, aprs),
    }
    if r.duplicate {
        line.push_str(" (duplicate)");
    }
    line
}

fn write_aprs(line: &mut String, aprs: &Aprs) {
    let _ = match aprs {
        Aprs::Position(p) => {
            write_position(line, p);
            Ok(())
        }
        Aprs::MicE { position, status } => {
            let _ = write!(line, "Mic-E {status} ");
            write_position(line, position);
            Ok(())
        }
        Aprs::Object(o) | Aprs::Item(o) => {
            let kind = if matches!(aprs, Aprs::Object(_)) {
                "object"
            } else {
                "item"
            };
            let gone = if o.live { "" } else { " removed," };
            let _ = write!(line, "{kind} {:?}{gone} ", o.name);
            write_position(line, &o.position);
            Ok(())
        }
        Aprs::Status { text, .. } => write!(line, "status {text:?}"),
        Aprs::Message(m) => match m {
            Message::Text { to, text, id } => match id {
                Some(id) => write!(line, "message to {to} {text:?} (id {id})"),
                None => write!(line, "message to {to} {text:?}"),
            },
            Message::Ack { to, id } => write!(line, "ack to {to} for {id}"),
            Message::Rej { to, id } => write!(line, "rej to {to} for {id}"),
        },
        Aprs::Weather { time, weather } => write!(line, "weather at {time}{weather}"),
        Aprs::Telemetry(t) => write!(line, "telemetry {t}"),
        Aprs::ThirdParty { source, report } => {
            let _ = write!(line, "passed on from {source}: ");
            write_aprs(line, report);
            Ok(())
        }
        Aprs::NotDecoded { kind } => write!(line, "{kind} report, not decoded"),
        Aprs::Other { data_type } => write!(line, "APRS data type {data_type:?}, not decoded"),
    };
}

fn write_position(line: &mut String, p: &Position) {
    if !p.is_known() {
        line.push_str("position not known");
    } else {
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
    }
    if let Some(t) = &p.timestamp {
        let _ = write!(line, " at {t}");
    }
    let extra = &p.extra;
    if let Some(speed) = extra.speed_knots {
        let _ = write!(line, " {speed:.0} kn");
    }
    if let Some(course) = extra.course_deg {
        let _ = write!(line, " course {course}");
    }
    if let Some(altitude) = extra.altitude_m {
        let _ = write!(line, " altitude {altitude:.0} m");
    }
    if let Some(range) = extra.range_km {
        let _ = write!(line, " range {range:.0} km");
    }
    if let Some(weather) = &extra.weather {
        let _ = write!(line, " weather{weather}");
    }
    if let Some(telemetry) = &extra.telemetry {
        let _ = write!(line, " telemetry {telemetry}");
    }
    if !p.comment.is_empty() {
        let _ = write!(line, " {:?}", p.comment);
    }
}

/// Each value with a space before it.
impl fmt::Display for Weather {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.wind_ms, self.wind_from_deg) {
            (Some(wind), Some(from)) => write!(f, " wind {wind:.1} m/s from {from}")?,
            (Some(wind), None) => write!(f, " wind {wind:.1} m/s")?,
            (None, Some(from)) => write!(f, " wind from {from}")?,
            (None, None) => {}
        }
        for (name, value, unit, places) in [
            ("gust", self.gust_ms, " m/s", 1),
            ("", self.temperature_c, " °C", 1),
            ("humidity", self.humidity_percent.map(f64::from), "%", 0),
            ("pressure", self.pressure_hpa, " hPa", 1),
            ("rain in an hour", self.rain_hour_mm, " mm", 1),
            ("rain in a day", self.rain_day_mm, " mm", 1),
            ("rain since midnight", self.rain_since_midnight_mm, " mm", 1),
            ("snow in a day", self.snow_day_mm, " mm", 0),
            ("sunlight", self.sunlight_wm2.map(f64::from), " W/m²", 0),
        ] {
            if let Some(value) = value {
                let gap = if name.is_empty() { "" } else { " " };
                write!(f, "{gap}{name} {value:.places$}{unit}")?;
            }
        }
        Ok(())
    }
}

/// The values as sent. Names and scale come from the station's messages.
impl fmt::Display for Telemetry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.sequence)?;
        for value in &self.analog {
            write!(f, " {value}")?;
        }
        if let Some(bits) = self.digital {
            f.write_str(" ")?;
            for on in bits {
                f.write_str(if on { "1" } else { "0" })?;
            }
        }
        Ok(())
    }
}
