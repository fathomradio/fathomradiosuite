use fathomsatellite_core::{
    downlink_hz, import_omm_json, import_tle, Observer, Pass, PassEnd, PassStart, Predictor,
    SearchOptions,
};
use std::process::ExitCode;

const USAGE: &str = "Usage:
  fathomsatellite preview AOS_UNIX LOS_UNIX NOW_UNIX DOWNLINK_HZ RANGE_RATE_MPS
  fathomsatellite passes ELEMENTS_FILE LAT_DEG LON_DEG HEIGHT_M START_UNIX HOURS [MASK_DEG] [--clock-uncertainty SECONDS]

ELEMENTS_FILE holds TLE text or OMM JSON (.json). Times are UTC.";

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [] => println!("{USAGE}"),
        [flag] if flag == "--help" || flag == "-h" => println!("{USAGE}"),
        [cmd, aos, los, now, hz, rate] if cmd == "preview" => {
            let pass = Pass::new(
                aos.parse().map_err(|_| "invalid acquisition time")?,
                los.parse().map_err(|_| "invalid loss time")?,
            )?;
            let phase = pass.phase(now.parse().map_err(|_| "invalid observation time")?);
            let received = downlink_hz(
                hz.parse().map_err(|_| "invalid carrier")?,
                rate.parse().map_err(|_| "invalid range rate")?,
            )?;
            println!("Offline preview | {phase:?} | downlink {received} Hz");
        }
        [cmd, rest @ ..] if cmd == "passes" => passes(rest)?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn passes(args: &[String]) -> Result<(), String> {
    let mut positional = Vec::new();
    let mut clock = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--clock-uncertainty" {
            let value = iter.next().ok_or("--clock-uncertainty needs seconds")?;
            let seconds: f64 = value.parse().map_err(|_| "invalid clock uncertainty")?;
            if !seconds.is_finite() || seconds < 0.0 {
                return Err("invalid clock uncertainty".into());
            }
            clock = Some(seconds);
        } else {
            positional.push(arg.as_str());
        }
    }
    let (file, lat, lon, height, start, hours, mask) = match positional.as_slice() {
        [f, la, lo, h, s, hr] => (*f, *la, *lo, *h, *s, *hr, "0"),
        [f, la, lo, h, s, hr, m] => (*f, *la, *lo, *h, *s, *hr, *m),
        _ => return Err(USAGE.into()),
    };
    let number = |text: &str, what: &str| -> Result<f64, String> {
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid {what}"))
    };
    let observer = Observer::new(
        number(lat, "latitude")?,
        number(lon, "longitude")?,
        number(height, "height")?,
        number(mask, "mask")?,
    )?;
    let start: i64 = start.parse().map_err(|_| "invalid start time")?;
    let hours = number(hours, "hours")?;
    if !(0.0..=240.0).contains(&hours) || hours == 0.0 {
        return Err("hours must be greater than 0 and at most 240".into());
    }
    let text = std::fs::read_to_string(file).map_err(|err| format!("{file}: {err}"))?;
    let import = if file.ends_with(".json") {
        import_omm_json(&text, file, start)
    } else {
        import_tle(&text, file, start)
    };
    for rejected in &import.rejected {
        eprintln!("{file}: skipped {rejected}");
    }
    if import.sets.is_empty() {
        return Err(format!("{file}: no usable element sets"));
    }
    let options = SearchOptions {
        clock_uncertainty_s: clock,
        ..SearchOptions::default()
    };
    let start = start as f64;
    let end = start + hours * 3600.0;
    let mut lines = Vec::new();
    for set in import.sets {
        let label = format!("{} {}", set.name().unwrap_or("unnamed"), set.catalog_id());
        let predictor = Predictor::new(set).map_err(|err| format!("{label}: {err}"))?;
        let search = predictor
            .passes(&observer, start, end, &options)
            .map_err(|err| format!("{label}: {err}"))?;
        lines.push(format!("{label} | {} passes", search.passes.len()));
        for warning in &search.warnings {
            lines.push(format!("  warning: {warning}"));
        }
        for pass in &search.passes {
            let begin = match pass.start {
                PassStart::Acquired(t) => format!("AOS {}", utc(t)),
                PassStart::AlreadyVisible(t) => format!("visible at {}", utc(t)),
            };
            let finish = match pass.end {
                PassEnd::Lost(t) => format!("LOS {}", utc(t)),
                PassEnd::StillVisible(t) => format!("still visible at {}", utc(t)),
            };
            lines.push(format!(
                "  {begin} az {:03.0} | max {} el {:.1} az {:03.0} | {finish} az {:03.0}",
                pass.start_look.azimuth_deg,
                utc(pass.peak_utc),
                pass.peak.elevation_deg,
                pass.peak.azimuth_deg,
                pass.end_look.azimuth_deg,
            ));
        }
    }
    println!("{}", lines.join("\n"));
    Ok(())
}

/// ISO 8601 UTC, rounded to the second. Civil date from days since 1970
/// (H. Hinnant, "chrono-Compatible Low-Level Date Algorithms").
fn utc(t: f64) -> String {
    let secs = t.round() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn utc_formatting() {
        assert_eq!(super::utc(0.0), "1970-01-01T00:00:00Z");
        assert_eq!(super::utc(951_825_600.0), "2000-02-29T12:00:00Z");
        assert_eq!(super::utc(1_222_000_000.4), "2008-09-21T12:26:40Z");
        assert_eq!(super::utc(-1.0), "1969-12-31T23:59:59Z");
    }
}
