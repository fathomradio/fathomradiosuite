use fathomsatellite_core::{
    downlink_hz, import_elements, split_at_antimeridian, ElementSet, Footprint, Observer, Pass,
    PassEnd, PassStart, PredictedPass, Predictor, SearchOptions, Transponder,
};
use fathomsatellite_core::{
    plan_route, Calibration, DopplerOptions, Rotator, RouteIssue, Strategy, Warning,
};
use fathomsatellite_core::{AlertKind, PassAlert, PassWatch, WatchOptions};
use std::process::ExitCode;

mod downloads;

const USAGE: &str = "Usage:
  fathomsatellite preview AOS_UNIX LOS_UNIX NOW_UNIX DOWNLINK_HZ RANGE_RATE_MPS
  fathomsatellite passes ELEMENTS_FILE LAT_DEG LON_DEG HEIGHT_M START_UNIX HOURS [MASK_DEG] [--clock-uncertainty SECONDS] [--publish [127.0.0.1:7311]]
  fathomsatellite next ELEMENTS_FILE LAT_DEG LON_DEG HEIGHT_M START_UNIX HOURS [MASK_DEG]
      [--only CATALOG,CATALOG] [--min-peak DEG] [--limit N] [--utc-offset +HH:MM]
  fathomsatellite watch ELEMENTS_FILE LAT_DEG LON_DEG HEIGHT_M [MASK_DEG] [--only CATALOG,CATALOG]
      [--min-peak DEG] [--lead MINUTES] [--utc-offset +HH:MM] [--run PROGRAM] [--test START_UNIX HOURS]
      [--publish [127.0.0.1:7311]]
  fathomsatellite track ELEMENTS_FILE START_UNIX MINUTES STEP_S [MASK_DEG]
  fathomsatellite doppler ELEMENTS_FILE LAT_DEG LON_DEG HEIGHT_M START_UNIX HOURS UPLINK_LOW-HIGH DOWNLINK_FROM-TO LISTEN_HZ [STEP_S]
      [--strategy satellite|downlink|uplink] [--down-offset HZ] [--up-offset HZ]
  fathomsatellite route ELEMENTS_FILE LAT_DEG LON_DEG HEIGHT_M START_UNIX HOURS MIN_AZ MAX_AZ MIN_EL MAX_EL
      [--step S] [--az-rate DEG_S] [--el-rate DEG_S]
  fathomsatellite fetch [NAME ...] [--data DIR]
  fathomsatellite app [--page DIR] [--data DIR] [--port N] [--station 127.0.0.1:7311] [--watch ELEMENTS_FILE] ...
      [--recordings DIR] [--stream 127.0.0.1:7312]

ELEMENTS_FILE holds TLE text, OMM JSON or OMM CSV. Times are UTC.
passes --publish sends each pass to fathom-stationd on loopback as a
predicted map observation. Nothing is tuned or pointed.
next lists the passes of every satellite in time order, one line each, with
the time left before each starts. --only keeps your favourites, by catalog
number. --utc-offset shows times at your clock's offset instead of UTC.
watch keeps running and prints a line --lead minutes (default 5) before a
pass starts and another as it ends. It reads ELEMENTS_FILE again when the
file changes. --run also starts PROGRAM for each line, with the line as its
one argument. --test prints the alerts for a past or future time at once.
--publish tells fathom-stationd on loopback every 15 seconds which
satellites are up, for the map and for a contact in the logger.
For doppler, the uplink's low end comes down on DOWNLINK_FROM: write the
downlink high to low for an inverting transponder. --strategy keeps the
frequency at the satellite fixed (default) or holds the ground downlink or
uplink still. Offsets are your radio's dial minus the true frequency.
route plans rotator positions for the first pass: MIN_AZ..MAX_AZ is the
mechanical azimuth range (-180 180 for a south stop, 0 450 for overlap),
and MAX_EL above 90 allows pointing past the zenith. A plan only.
fetch downloads orbital elements and transmitter data once, and prints
where each file is kept. NAME is celestrak, amsat, satnogs-elements or
satnogs-transmitters. No site is asked again within 2 hours.
app shows the app page at http://127.0.0.1:43121 to browsers on this
computer. It downloads only when you ask on the page or turn on daily
refresh there. --watch also reads a file of your own whenever it changes.
With fathom-stationd running, the page can follow a pass with the receiver
and rotator that you allow it to use at the station, and record what is
received from a sound input or a receive stream on this computer.";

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
        [cmd, rest @ ..] if cmd == "next" => next(rest)?,
        [cmd, rest @ ..] if cmd == "watch" => watch(rest)?,
        [cmd, rest @ ..] if cmd == "track" => track(rest)?,
        [cmd, rest @ ..] if cmd == "doppler" => doppler(rest)?,
        [cmd, rest @ ..] if cmd == "route" => route(rest)?,
        [cmd, rest @ ..] if cmd == "fetch" => downloads::fetch(rest)?,
        [cmd, rest @ ..] if cmd == "app" => downloads::app(rest)?,
        [cmd, ..] => return Err(misused(cmd)),
    }
    Ok(())
}

/// What to say when a command is unknown or its arguments do not fit: only
/// that command's lines, where the whole list would scroll the reason away.
fn misused(cmd: &str) -> String {
    let own: Vec<_> = USAGE
        .lines()
        .skip_while(|line| line.split_whitespace().nth(1) != Some(cmd))
        .enumerate()
        .take_while(|(i, line)| *i == 0 || line.starts_with("      "))
        .map(|(_, line)| line)
        .collect();
    if own.is_empty() {
        format!("there is no command {cmd:?}\n{USAGE}")
    } else {
        format!("{cmd} needs other arguments\nUsage:\n{}", own.join("\n"))
    }
}

/// The address after `--publish`, or the station's usual one. Loopback only.
fn station_address(
    rest: &mut std::iter::Peekable<std::slice::Iter<'_, String>>,
) -> Result<std::net::SocketAddr, String> {
    let given = rest.next_if(|a| a.parse::<std::net::SocketAddr>().is_ok());
    let addr = match (given, rest.peek()) {
        (Some(a), _) => a.parse().expect("checked"),
        (None, Some(a)) if !a.starts_with("--") => {
            return Err(format!("--publish: {a} is not an address"))
        }
        _ => std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, fathom_ipc::DEFAULT_PORT)),
    };
    if !addr.ip().is_loopback() {
        return Err(format!("--publish: {addr} is not loopback"));
    }
    Ok(addr)
}

fn passes(args: &[String]) -> Result<(), String> {
    let mut positional = Vec::new();
    let mut clock = None;
    let mut publish = None;
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg == "--publish" {
            publish = Some(station_address(&mut iter)?);
        } else if arg == "--clock-uncertainty" {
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
    let sets = load(file, start)?;
    let options = SearchOptions {
        clock_uncertainty_s: clock,
        ..SearchOptions::default()
    };
    let start = start as f64;
    let end = start + hours * 3600.0;
    let mut lines = Vec::new();
    let mut notices = Vec::new();
    for set in sets {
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
            if publish.is_some() {
                notices.push(pass_notice(&predictor, set_name(&label), pass)?);
            }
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
    if let Some(addr) = publish {
        println!("{}", publish_notices(addr, notices)?);
    }
    Ok(())
}

/// `+HH:MM` or `-HH:MM`, in seconds.
fn utc_offset(text: &str) -> Option<i64> {
    let (sign, rest) = match text.split_at_checked(1)? {
        ("+", rest) => (1, rest),
        ("-", rest) => (-1, rest),
        _ => return None,
    };
    let (h, m) = rest.split_once(':')?;
    let digits = |s: &str| {
        (s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<i64>().ok())?
    };
    let (h, m) = (digits(h)?, digits(m)?);
    (h <= 14 && m < 60).then_some(sign * (h * 3600 + m * 60))
}

/// Whole minutes in words, such as `1 h 05 min`.
fn minutes(seconds: f64) -> String {
    let total = (seconds / 60.0).floor() as i64;
    match (total / 60, total % 60) {
        (0, 0) => "under a minute".into(),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m:02} min"),
    }
}

/// The nearest of eight compass points.
fn compass(azimuth_deg: f64) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    POINTS[(azimuth_deg / 45.0).round() as usize % 8]
}

fn catalog_numbers(text: &str) -> Result<Vec<u64>, String> {
    text.split(',')
        .map(|id| {
            id.trim()
                .parse()
                .map_err(|_| format!("invalid catalog number {id}"))
        })
        .collect()
}

/// Keep the satellites asked for, all of which must be there.
fn keep_only(sets: &mut Vec<ElementSet>, only: Option<&[u64]>) -> Result<(), String> {
    let Some(only) = only else { return Ok(()) };
    if let Some(id) = only
        .iter()
        .find(|id| !sets.iter().any(|s| s.catalog_id() == **id))
    {
        return Err(format!("no elements for catalog number {id}"));
    }
    sets.retain(|s| only.contains(&s.catalog_id()));
    Ok(())
}

/// A time in UTC, or at a clock's offset such as `-04:00` and its seconds.
fn local(t: f64, offset: Option<&(String, i64)>) -> String {
    match offset {
        None => utc(t),
        Some((text, seconds)) => {
            let local = utc(t + *seconds as f64);
            format!("{}{text}", local.trim_end_matches('Z'))
        }
    }
}

/// One alert as a sentence that stands on its own.
fn alert_line(alert: &PassAlert, now: f64, offset: Option<&(String, i64)>) -> String {
    let pass = &alert.pass;
    let name = alert.name.as_deref().unwrap_or("unnamed");
    let toward = |azimuth: f64| format!("{azimuth:03.0} {}", compass(azimuth));
    let end = match pass.end {
        PassEnd::Lost(t) => format!("sets {}", local(t, offset)),
        PassEnd::StillVisible(_) => "stays up for hours".into(),
    };
    let what = match alert.kind {
        AlertKind::Los => {
            return format!(
                "{name} {} has set {} {}",
                pass.catalog_id,
                local(pass.end.utc(), offset),
                toward(pass.end_look.azimuth_deg)
            )
        }
        AlertKind::Aos if pass.start.utc() > now => format!(
            "rises in {}, {} {}",
            minutes(pass.start.utc() - now + 30.0),
            local(pass.start.utc(), offset),
            toward(pass.start_look.azimuth_deg)
        ),
        AlertKind::Aos => "is up".into(),
    };
    format!(
        "{name} {} {what}, peaks {:.0} degrees at {} {}, {end}",
        pass.catalog_id,
        pass.peak.elevation_deg,
        local(pass.peak_utc, offset),
        toward(pass.peak.azimuth_deg)
    )
}

/// Print alerts as passes come and go, until stopped.
fn watch(args: &[String]) -> Result<(), String> {
    let number = |text: &str, what: &str| -> Result<f64, String> {
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid {what}"))
    };
    let mut positional = Vec::new();
    let mut only: Option<Vec<u64>> = None;
    let mut publish = None;
    let mut options = WatchOptions {
        lead_s: 300.0,
        min_peak_deg: 0.0,
    };
    let (mut offset, mut program, mut test) = (None, None, None);
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg == "--publish" {
            publish = Some(station_address(&mut iter)?);
            continue;
        }
        let mut value = || {
            iter.next()
                .map(String::as_str)
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--only" => only = Some(catalog_numbers(value()?)?),
            "--min-peak" => options.min_peak_deg = number(value()?, "minimum peak")?,
            "--lead" => options.lead_s = 60.0 * number(value()?, "lead")?,
            "--utc-offset" => {
                let text = value()?;
                let seconds = utc_offset(text)
                    .ok_or_else(|| format!("invalid UTC offset {text}: expected +HH:MM"))?;
                offset = Some((text.to_owned(), seconds));
            }
            "--run" => program = Some(value()?),
            "--test" => {
                let start = number(value()?, "start time")?;
                let hours = number(value()?, "hours")?;
                if !(hours > 0.0 && hours <= 240.0) {
                    return Err("hours must be greater than 0 and at most 240".into());
                }
                test = Some((start, start + hours * 3600.0));
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option {other}\n{USAGE}"))
            }
            _ => positional.push(arg.as_str()),
        }
    }
    let (file, lat, lon, height, mask) = match positional[..] {
        [f, la, lo, h] => (f, la, lo, h, "0"),
        [f, la, lo, h, m] => (f, la, lo, h, m),
        _ => return Err(USAGE.into()),
    };
    let observer = Observer::new(
        number(lat, "latitude")?,
        number(lon, "longitude")?,
        number(height, "height")?,
        number(mask, "mask")?,
    )?;
    let clock = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |t| t.as_secs_f64())
    };
    let read = |now: f64| -> Result<Vec<ElementSet>, String> {
        let mut sets = load(file, now as i64)?;
        keep_only(&mut sets, only.as_deref())?;
        Ok(sets)
    };
    let changed = || std::fs::metadata(file).and_then(|m| m.modified()).ok();

    if test.is_some() && publish.is_some() {
        return Err("--publish reports what is up now: leave out --test".into());
    }

    let mut now = test.map_or_else(clock, |(start, _)| start);
    let mut seen = changed();
    let sets = read(now)?;
    let mut predictors = predictors(&sets);
    let mut published = f64::NEG_INFINITY;
    let mut said = String::new();
    let mut watch = PassWatch::new(observer, options, sets)?;
    let mut failed: Vec<u64> = Vec::new();
    let mut warned: Vec<(u64, std::mem::Discriminant<Warning>)> = Vec::new();
    loop {
        for alert in watch.due(now) {
            let line = alert_line(&alert, now, offset.as_ref());
            println!("{line}");
            if let Some(program) = program {
                run_program(program, &line);
            }
        }
        for (id, warning) in watch.warnings() {
            // Once each: an age that grows is the same warning.
            let key = (*id, std::mem::discriminant(warning));
            if !matches!(warning, Warning::ClockUnknown) && !warned.contains(&key) {
                eprintln!("warning: {id}: {warning}");
                warned.push(key);
            }
        }
        for (id, err) in watch.failed() {
            if !failed.contains(id) {
                eprintln!("{id} is not watched: {err}");
                failed.push(*id);
            }
        }
        // The clock may be set back, so any jump publishes again.
        if let Some(addr) = publish.filter(|_| (now - published).abs() >= PUBLISH_EVERY_S) {
            published = now;
            let up = up_now(&predictors, &observer, now);
            if !up.is_empty() {
                let note = publish_notices(addr, up).unwrap_or_else(|err| err);
                // Only a change of fortune, not a line for every report.
                let note = match note.starts_with("published") {
                    true => format!("the station at {addr} hears which satellites are up"),
                    false => note,
                };
                if note != said {
                    eprintln!("{note}");
                    said = note;
                }
            }
        }
        if let Some((_, end)) = test {
            now += 1.0;
            if now >= end {
                return Ok(());
            }
            continue;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        now = clock();
        let latest = changed();
        if latest.is_some() && latest != seen {
            seen = latest;
            match read(now).and_then(|sets| {
                let next = self::predictors(&sets);
                watch.set_elements(sets).map(|()| predictors = next)
            }) {
                Ok(()) => {
                    eprintln!("{file}: read again");
                    warned.clear();
                    failed.clear();
                }
                Err(err) => eprintln!("{err}; keeping the elements read before"),
            }
        }
    }
}

/// How often `watch --publish` reports the satellites that are up.
const PUBLISH_EVERY_S: f64 = 15.0;

/// A predictor for each set that has one. The watch names the others.
fn predictors(sets: &[ElementSet]) -> Vec<Predictor> {
    sets.iter()
        .filter_map(|set| Predictor::new(set.clone()).ok())
        .collect()
}

/// Where each satellite above the mask is at `utc`. The label is the plain
/// name, and there is no path, which tells it from a predicted whole pass.
fn up_now(predictors: &[Predictor], observer: &Observer, utc: f64) -> Vec<fathom_ipc::MapNotice> {
    let up = |p: &&Predictor| {
        p.look(observer, utc)
            .is_ok_and(|look| look.elevation_deg >= observer.mask_deg)
    };
    predictors
        .iter()
        .filter(up)
        .filter_map(|p| {
            let sub = p.ground_track(utc, utc, 1.0).ok()?.into_iter().next()?;
            let id = p.set().catalog_id();
            let name = p.set().name().map(str::trim).filter(|n| !n.is_empty());
            let radius = Footprint::new(&sub, 0.0, 8).radius_km;
            Some(fathom_ipc::MapNotice {
                event_id: format!("now:{id}"),
                layer: "satellite".into(),
                label: name.map_or_else(|| id.to_string(), str::to_owned),
                utc_ms: Some((utc * 1000.0).round() as i64),
                lat: Some(sub.ground.latitude_deg),
                lon: Some(sub.ground.longitude_deg),
                predicted: true,
                footprint_km: (radius > 0.0).then_some(radius),
                source: "fathomsatellite".into(),
                ..fathom_ipc::MapNotice::default()
            })
        })
        .collect()
}

/// Start `program` with `line` as its only argument. No shell is involved,
/// and a failure never stops the watch.
fn run_program(program: &str, line: &str) {
    match std::process::Command::new(program).arg(line).spawn() {
        // Collected in the background, so a slow program delays nothing.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(err) => eprintln!("--run {program}: {err}"),
    }
}

/// Passes of all satellites in the order they start. Each line reads on its
/// own, so it works with a screen reader.
fn next(args: &[String]) -> Result<(), String> {
    let number = |text: &str, what: &str| -> Result<f64, String> {
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid {what}"))
    };
    let mut positional = Vec::new();
    let mut only: Option<Vec<u64>> = None;
    let (mut min_peak, mut limit, mut offset) = (0.0, usize::MAX, None);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || {
            iter.next()
                .map(String::as_str)
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--only" => only = Some(catalog_numbers(value()?)?),
            "--min-peak" => {
                min_peak = number(value()?, "minimum peak")?;
                if !(0.0..=90.0).contains(&min_peak) {
                    return Err("minimum peak must be 0 to 90 degrees".into());
                }
            }
            "--limit" => {
                limit = value()?
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or("invalid limit")?;
            }
            "--utc-offset" => {
                let text = value()?;
                let seconds = utc_offset(text)
                    .ok_or_else(|| format!("invalid UTC offset {text}: expected +HH:MM"))?;
                offset = Some((text.to_owned(), seconds));
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option {other}\n{USAGE}"))
            }
            _ => positional.push(arg.as_str()),
        }
    }
    let (file, lat, lon, height, start, hours, mask) = match positional[..] {
        [f, la, lo, h, s, hr] => (f, la, lo, h, s, hr, "0"),
        [f, la, lo, h, s, hr, m] => (f, la, lo, h, s, hr, m),
        _ => return Err(USAGE.into()),
    };
    let observer = Observer::new(
        number(lat, "latitude")?,
        number(lon, "longitude")?,
        number(height, "height")?,
        number(mask, "mask")?,
    )?;
    let from: i64 = start.parse().map_err(|_| "invalid start time")?;
    let hours = number(hours, "hours")?;
    if !(hours > 0.0 && hours <= 240.0) {
        return Err("hours must be greater than 0 and at most 240".into());
    }
    let mut sets = load(file, from)?;
    keep_only(&mut sets, only.as_deref())?;
    let start = from as f64;
    let mut warnings = Vec::new();
    let mut found = Vec::new();
    for set in sets {
        let name = set.name().unwrap_or("unnamed").to_owned();
        let label = format!("{name} {}", set.catalog_id());
        let search = Predictor::new(set)
            .map_err(|err| format!("{label}: {err}"))?
            .passes(
                &observer,
                start,
                start + hours * 3600.0,
                &SearchOptions::default(),
            )
            .map_err(|err| format!("{label}: {err}"))?;
        for w in &search.warnings {
            // The clock is the same for every satellite, so say it once.
            let text = match w {
                Warning::ClockUnknown | Warning::ClockPoor { .. } => format!("warning: {w}"),
                _ => format!("warning: {label}: {w}"),
            };
            if !warnings.contains(&text) {
                warnings.push(text);
            }
        }
        found.extend(
            search
                .passes
                .into_iter()
                .filter(|p| p.peak.elevation_deg >= min_peak)
                .map(|p| (label.clone(), p)),
        );
    }
    let begins = |p: &PredictedPass| match p.start {
        PassStart::Acquired(t) | PassStart::AlreadyVisible(t) => t,
    };
    found.sort_by(|a, b| {
        begins(&a.1)
            .total_cmp(&begins(&b.1))
            .then(a.1.catalog_id.cmp(&b.1.catalog_id))
    });
    let shown = |t: f64| local(t, offset.as_ref());
    let total = found.len();
    let mut lines = vec![format!(
        "{total} {} in {hours} h from {}",
        if total == 1 { "pass" } else { "passes" },
        shown(start)
    )];
    lines.extend(warnings);
    for (label, pass) in found.into_iter().take(limit) {
        let when = match pass.start {
            PassStart::Acquired(t) => format!(
                "in {}, rises {} {:03.0} {}",
                minutes(t - start),
                shown(t),
                pass.start_look.azimuth_deg,
                compass(pass.start_look.azimuth_deg)
            ),
            PassStart::AlreadyVisible(_) => "up now".into(),
        };
        let set = match pass.end {
            PassEnd::Lost(t) => format!(
                "sets {} {:03.0} {}, up {}",
                shown(t),
                pass.end_look.azimuth_deg,
                compass(pass.end_look.azimuth_deg),
                minutes(t - begins(&pass))
            ),
            PassEnd::StillVisible(_) => "still up at the end of the search".into(),
        };
        lines.push(format!(
            "{label}: {when}, peaks {:.0} degrees at {} {:03.0} {}, {set}",
            pass.peak.elevation_deg,
            shown(pass.peak_utc),
            pass.peak.azimuth_deg,
            compass(pass.peak.azimuth_deg),
        ));
    }
    println!("{}", lines.join("\n"));
    Ok(())
}

/// The name part of `NAME CATALOG`.
fn set_name(label: &str) -> &str {
    label.rsplit_once(' ').map_or(label, |(name, _)| name)
}

/// A predicted pass for FathomMap: the point below the satellite at the
/// highest elevation, at that time. The ID names the satellite and the
/// acquisition second, so publishing the same search again replaces it.
fn pass_notice(
    predictor: &Predictor,
    name: &str,
    pass: &PredictedPass,
) -> Result<fathom_ipc::MapNotice, String> {
    let begin = match pass.start {
        PassStart::Acquired(t) | PassStart::AlreadyVisible(t) => t,
    };
    let end = match pass.end {
        PassEnd::Lost(t) | PassEnd::StillVisible(t) => t,
    };
    let fail = |e| format!("{name}: {e:?}");
    // The track from AOS to LOS in about 120 steps, never under a second.
    let step = ((end - begin) / 120.0).max(1.0);
    let mut track = predictor.ground_track(begin, end, step).map_err(fail)?;
    if track.last().is_some_and(|p| p.utc < end) {
        track.extend(predictor.ground_track(end, end, 1.0).map_err(fail)?);
    }
    let sub = predictor
        .ground_track(pass.peak_utc, pass.peak_utc, 1.0)
        .map_err(fail)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("{name}: no point at the peak"))?;
    // Everywhere the satellite is above the horizon at the peak.
    let footprint = Footprint::new(&sub, 0.0, 8);
    Ok(fathom_ipc::MapNotice {
        event_id: format!("pass:{}:{}", pass.catalog_id, begin.round() as i64),
        layer: "satellite".into(),
        label: format!("{name} max {:.0}°", pass.peak.elevation_deg),
        utc_ms: Some((pass.peak_utc * 1000.0).round() as i64),
        lat: Some(sub.ground.latitude_deg),
        lon: Some(sub.ground.longitude_deg),
        predicted: true,
        path: track
            .iter()
            .take(fathom_ipc::MapNotice::MAX_PATH)
            .map(|p| [p.ground.latitude_deg, p.ground.longitude_deg])
            .collect(),
        footprint_km: (footprint.radius_km > 0.0).then_some(footprint.radius_km),
        source: "fathomsatellite".into(),
        ..fathom_ipc::MapNotice::default()
    })
}

/// Send the notices to the station. A station that is not running is not
/// an error: the predictions are already printed.
fn publish_notices(
    addr: std::net::SocketAddr,
    notices: Vec<fathom_ipc::MapNotice>,
) -> Result<String, String> {
    let options = fathom_ipc::ConnectOptions {
        addr,
        peer: fathom_ipc::SuitePeer::FathomSatellite,
        version: env!("CARGO_PKG_VERSION").into(),
        client: "fathomsatellite".into(),
        timeout: std::time::Duration::from_secs(2),
    };
    let mut session = match fathom_ipc::open(&options).map_err(|e| e.to_string())? {
        fathom_ipc::StationLink::Live(session) => session,
        fathom_ipc::StationLink::Standalone { reason } => {
            return Ok(format!("not published: {reason}"))
        }
    };
    let count = notices.len();
    for observation in notices {
        if let Some(problem) = observation.problem() {
            return Err(problem.into());
        }
        session
            .send(&fathom_ipc::SuiteEvent::MapObservation { observation })
            .map_err(|e| format!("station at {addr}: {e}"))?;
    }
    Ok(format!("published {count} passes to the station at {addr}"))
}

/// Ground frequencies through the first pass in the window, holding
/// LISTEN_HZ fixed at the satellite. A preview: nothing is tuned.
fn doppler(args: &[String]) -> Result<(), String> {
    let number = |text: &str, what: &str| -> Result<f64, String> {
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid {what}"))
    };
    let mut positional = Vec::new();
    let mut options = DopplerOptions::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || {
            iter.next()
                .map(String::as_str)
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--strategy" => {
                options.strategy = match value()? {
                    "satellite" => Strategy::Satellite,
                    "downlink" => Strategy::HoldDownlink,
                    "uplink" => Strategy::HoldUplink,
                    other => {
                        return Err(format!(
                            "unknown strategy {other}: use satellite, downlink or uplink"
                        ))
                    }
                }
            }
            "--down-offset" => {
                options.calibration.downlink_hz = number(value()?, "downlink offset")?;
            }
            "--up-offset" => options.calibration.uplink_hz = number(value()?, "uplink offset")?,
            other if other.starts_with("--") => {
                return Err(format!("unknown option {other}\n{USAGE}"))
            }
            _ => positional.push(arg),
        }
    }
    let (file, lat, lon, height, start, hours, up, down, listen, step) = match positional[..] {
        [f, la, lo, h, s, hr, u, d, l] => (f, la, lo, h, s, hr, u, d, l, "60"),
        [f, la, lo, h, s, hr, u, d, l, st] => (f, la, lo, h, s, hr, u, d, l, st.as_str()),
        _ => return Err(USAGE.into()),
    };
    let band = |text: &str, what: &str| -> Result<(u64, u64), String> {
        let (a, b) = text
            .split_once('-')
            .ok_or_else(|| format!("{what} must be written FROM-TO in Hz"))?;
        let parse = |v: &str| v.parse::<u64>().map_err(|_| format!("invalid {what}"));
        Ok((parse(a)?, parse(b)?))
    };
    let observer = Observer::new(
        number(lat, "latitude")?,
        number(lon, "longitude")?,
        number(height, "height")?,
        0.0,
    )?;
    let start: i64 = start.parse().map_err(|_| "invalid start time")?;
    let hours = number(hours, "hours")?;
    if !(hours > 0.0 && hours <= 240.0) {
        return Err("hours must be greater than 0 and at most 240".into());
    }
    let transponder = Transponder::new(band(up, "uplink")?, band(down, "downlink")?)
        .map_err(|err| err.to_string())?;
    let listen = number(listen, "listening frequency")?;
    let uplink = transponder
        .uplink_for(listen)
        .ok_or("the listening frequency is outside the downlink passband")?;
    let step = number(step, "step")?;
    let sets = load(file, start)?;
    let start = start as f64;
    let end = start + hours * 3600.0;
    let kind = if transponder.inverting() {
        "inverting"
    } else {
        "non-inverting"
    };
    let mut lines = Vec::new();
    for set in sets {
        let label = format!("{} {}", set.name().unwrap_or("unnamed"), set.catalog_id());
        let predictor = Predictor::new(set).map_err(|err| format!("{label}: {err}"))?;
        let search = predictor
            .passes(&observer, start, end, &SearchOptions::default())
            .map_err(|err| format!("{label}: {err}"))?;
        let Some(pass) = search.passes.first() else {
            lines.push(format!("{label} | no pass in the window"));
            continue;
        };
        let points = predictor
            .doppler_preview_with(
                &observer,
                &transponder,
                listen,
                pass.start.utc(),
                pass.end.utc(),
                step,
                &options,
            )
            .map_err(|err| format!("{label}: {err}"))?;
        lines.push(format!(
            "{label} | {} to {} | {kind} transponder | {}",
            utc(pass.start.utc()),
            utc(pass.end.utc()),
            options.strategy.label()
        ));
        lines.push(match options.strategy {
            Strategy::Satellite => {
                format!("  at the satellite: down {listen:.0} Hz, up {uplink:.0} Hz")
            }
            Strategy::HoldDownlink => format!("  held on the ground: down {listen:.0} Hz"),
            Strategy::HoldUplink => format!("  held on the ground: up {uplink:.0} Hz"),
        });
        let cal = options.calibration;
        if cal != Calibration::default() {
            lines.push(format!(
                "  dial offsets: down {:+.0} Hz, up {:+.0} Hz (frequencies below are dial readings; shifts are true Doppler)",
                cal.downlink_hz, cal.uplink_hz
            ));
        }
        for p in &points {
            let at_sat = match options.strategy {
                Strategy::Satellite => String::new(),
                Strategy::HoldDownlink => {
                    format!(" | at satellite down {:.0} Hz", p.downlink_at_satellite_hz)
                }
                Strategy::HoldUplink => {
                    format!(" | at satellite up {:.0} Hz", p.uplink_at_satellite_hz)
                }
            };
            lines.push(format!(
                "  {} el {:.1} rate {:+.2} km/s | down {:.0} Hz ({:+.0}) | up {:.0} Hz ({:+.0}){at_sat}",
                utc(p.utc),
                // A hair below the horizon at LOS prints as 0.0, not -0.0.
                (p.elevation_deg * 10.0).round() / 10.0 + 0.0,
                p.range_rate_km_s,
                p.downlink_dial_hz,
                p.downlink_hz - listen,
                p.uplink_dial_hz,
                p.uplink_hz - uplink,
            ));
        }
    }
    lines.push("Preview only: nothing tunes or keys a radio.".into());
    println!("{}", lines.join("\n"));
    Ok(())
}

/// Read element sets from `file`, reporting skipped records on stderr.
fn route(args: &[String]) -> Result<(), String> {
    let number = |text: &str, what: &str| -> Result<f64, String> {
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid {what}"))
    };
    let mut positional = Vec::new();
    let (mut step, mut az_rate, mut el_rate) = (60.0, None, None);
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || {
            iter.next()
                .map(String::as_str)
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--step" => step = number(value()?, "step")?,
            "--az-rate" => az_rate = Some(number(value()?, "azimuth rate")?),
            "--el-rate" => el_rate = Some(number(value()?, "elevation rate")?),
            other if other.starts_with("--") => {
                return Err(format!("unknown option {other}\n{USAGE}"))
            }
            _ => positional.push(arg.as_str()),
        }
    }
    let [file, lat, lon, height, start, hours, min_az, max_az, min_el, max_el] = positional[..]
    else {
        return Err(USAGE.into());
    };
    let observer = Observer::new(
        number(lat, "latitude")?,
        number(lon, "longitude")?,
        number(height, "height")?,
        0.0,
    )?;
    let start: i64 = start.parse().map_err(|_| "invalid start time")?;
    let hours = number(hours, "hours")?;
    if !(hours > 0.0 && hours <= 240.0) {
        return Err("hours must be greater than 0 and at most 240".into());
    }
    let rotator = Rotator {
        min_azimuth_deg: number(min_az, "minimum azimuth")?,
        max_azimuth_deg: number(max_az, "maximum azimuth")?,
        min_elevation_deg: number(min_el, "minimum elevation")?,
        max_elevation_deg: number(max_el, "maximum elevation")?,
        azimuth_rate_deg_s: az_rate,
        elevation_rate_deg_s: el_rate,
    }
    .check()
    .map_err(|err| err.to_string())?;
    let sets = load(file, start)?;
    let start = start as f64;
    let end = start + hours * 3600.0;
    let mut lines = Vec::new();
    for set in sets {
        let label = format!("{} {}", set.name().unwrap_or("unnamed"), set.catalog_id());
        let predictor = Predictor::new(set).map_err(|err| format!("{label}: {err}"))?;
        let search = predictor
            .passes(&observer, start, end, &SearchOptions::default())
            .map_err(|err| format!("{label}: {err}"))?;
        let Some(pass) = search.passes.first() else {
            lines.push(format!("{label} | no pass in the window"));
            continue;
        };
        let sky = predictor
            .sky_track(&observer, pass.start.utc(), pass.end.utc(), step)
            .map_err(|err| format!("{label}: {err}"))?;
        let route = plan_route(&sky, &rotator).map_err(|err| format!("{label}: {err}"))?;
        lines.push(format!(
            "{label} | {} to {} | route {} | {}",
            utc(pass.start.utc()),
            utc(pass.end.utc()),
            route.mode.label(),
            if route.issues.is_empty() {
                "pointing held throughout".to_owned()
            } else {
                format!("pointing lost about {:.0} s", route.lost_s)
            }
        ));
        for p in &route.points {
            let command = p.command.map_or_else(
                || "no pointing".to_owned(),
                |(az, el)| format!("rotator az {az:.1} el {el:.1}"),
            );
            lines.push(format!(
                "  {} sky az {:.1} el {:.1} | {command}",
                utc(p.sky.utc),
                p.sky.azimuth_deg,
                p.sky.elevation_deg
            ));
        }
        for issue in &route.issues {
            let when = match issue {
                RouteIssue::Unwind { utc: t, .. } | RouteIssue::TooFast { utc: t, .. } => utc(*t),
                RouteIssue::AzimuthUnreachable { from_utc, to_utc }
                | RouteIssue::ElevationLimit { from_utc, to_utc } => {
                    format!("{} to {}", utc(*from_utc), utc(*to_utc))
                }
            };
            lines.push(format!("  issue {when}: {issue}"));
        }
    }
    lines.push("Plan only: nothing is sent to a rotator.".into());
    println!("{}", lines.join("\n"));
    Ok(())
}

fn load(file: &str, imported_at: i64) -> Result<Vec<ElementSet>, String> {
    let text = std::fs::read_to_string(file).map_err(|err| format!("{file}: {err}"))?;
    let import = import_elements(&text, file, imported_at);
    for rejected in &import.rejected {
        eprintln!("{file}: skipped {rejected}");
    }
    if import.sets.is_empty() {
        return Err(format!("{file}: no usable element sets"));
    }
    Ok(import.sets)
}

fn track(args: &[String]) -> Result<(), String> {
    let (file, start, minutes, step, mask) = match args {
        [f, s, m, st] => (f, s, m, st, "0"),
        [f, s, m, st, mask] => (f, s, m, st, mask.as_str()),
        _ => return Err(USAGE.into()),
    };
    let number = |text: &str, what: &str| -> Result<f64, String> {
        text.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid {what}"))
    };
    let start: i64 = start.parse().map_err(|_| "invalid start time")?;
    let minutes = number(minutes, "minutes")?;
    if !(minutes > 0.0 && minutes <= 1440.0) {
        return Err("minutes must be greater than 0 and at most 1440".into());
    }
    let step = number(step, "step")?;
    let mask = number(mask, "mask")?;
    if !(0.0..=60.0).contains(&mask) {
        return Err("mask must be between 0 and 60 degrees".into());
    }
    let sets = load(file, start)?;
    let start = start as f64;
    let mut lines = Vec::new();
    for set in sets {
        let label = format!("{} {}", set.name().unwrap_or("unnamed"), set.catalog_id());
        let predictor = Predictor::new(set).map_err(|err| format!("{label}: {err}"))?;
        let points = predictor
            .ground_track(start, start + minutes * 60.0, step)
            .map_err(|err| format!("{label}: {err}"))?;
        let grounds: Vec<_> = points.iter().map(|p| p.ground).collect();
        let pieces = split_at_antimeridian(&grounds);
        lines.push(format!(
            "{label} | {} points | {} pieces",
            points.len(),
            pieces.len()
        ));
        let mut next = points.iter();
        for (i, piece) in pieces.iter().enumerate() {
            if i > 0 {
                lines.push(format!(
                    "  crosses 180° at lat {:.2}",
                    piece[0].latitude_deg
                ));
            }
            // Pieces after the first start with an interpolated crossing.
            let real = if i == 0 { piece.len() } else { piece.len() - 1 };
            let real = if i + 1 < pieces.len() { real - 1 } else { real };
            for sub in next.by_ref().take(real) {
                let footprint = Footprint::new(sub, mask, 8);
                lines.push(format!(
                    "  {} lat {:.2} lon {:.2} alt {:.0} km | footprint {:.0} km",
                    utc(sub.utc),
                    sub.ground.latitude_deg,
                    sub.ground.longitude_deg,
                    sub.altitude_km,
                    footprint.radius_km,
                ));
            }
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

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[test]
    fn a_misused_command_shows_its_own_lines() {
        let bogus = run(&["bogus".into()]).unwrap_err();
        assert!(bogus.starts_with("there is no command \"bogus\"\nUsage:"));
        let own = misused("next");
        assert!(own.contains("  fathomsatellite next ELEMENTS_FILE"));
        assert!(own.contains("--only"));
        assert_eq!(own.matches("  fathomsatellite ").count(), 1);
    }
}
