//! Local, receive-only FathomCW cluster client.
use fathomlogger_core::{
    draft_from_spot, Activation, Band, Callsign, Draft, LogbookStore, Mode, Saved, SpotEvidence,
    UtcTime,
};
use fathomlogger_db::SqliteLogbook;
use fathomlogger_spots::{Aggregator, Hunted, Spot, SpotSource};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn event(line: &str, now: i64) -> Option<(bool, Spot)> {
    if !line.bytes().all(|b| (32..=126).contains(&b)) {
        return None;
    }
    let (click, who, khz, call, comment, stamp) = if let Some(dx) = line.strip_prefix("DX de ") {
        let (who, rest) = dx.split_once(':')?;
        let (body, stamp) = rest.trim().rsplit_once(' ')?;
        let mut fields = body.split_ascii_whitespace();
        let khz = fields.next()?;
        let call = fields.next()?;
        (
            false,
            who,
            khz,
            call,
            fields.collect::<Vec<_>>().join(" "),
            stamp,
        )
    } else {
        let (stamp, body) = line
            .strip_prefix("To ALL de SKIMMER <")?
            .split_once("> : Clicked on \"")?;
        let (call, khz) = body.split_once("\" at ")?;
        (true, "SKIMMER", khz, call, String::new(), stamp)
    };
    let (whole, tenth) = khz.split_once('.')?;
    if tenth.len() != 1 || !khz.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let hz = whole
        .parse::<u64>()
        .ok()?
        .checked_mul(1000)?
        .checked_add(tenth.parse::<u64>().ok()? * 100)?;
    Band::from_hz(hz)?;
    let hhmm = stamp.strip_suffix('Z')?;
    if hhmm.len() != 4 || !hhmm.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let time = UtcTime::parse_adif(hhmm).ok()?;
    let minute = i64::from(time.hour()) * 60 + i64::from(time.minute());
    let mut at = now.div_euclid(86400000) * 86400000 + minute * 60000;
    if at > now + 43200000 {
        at -= 86400000
    }
    if at < now - 43200000 {
        at += 86400000
    }
    Some((
        click,
        Spot {
            source: SpotSource::TelnetDxCluster,
            spotter: who.into(),
            call: Callsign::parse(call).ok()?,
            freq_hz: hz,
            mode: Some(Mode::Cw),
            activations: Activation::in_comment(&comment),
            comment,
            spotted_at_ms: at,
            dxcc: None,
            entity: None,
            continent: None,
            state: None,
            home: None,
            grid: None,
            cqz: None,
            ituz: None,
            cq_country: None,
            iota: None,
        },
    ))
}

/// A reviewable draft for a clicked spot. The CLI has no rig reading, so the
/// frequency comes from the spot and the draft says so.
fn draft(s: &Spot, now: i64) -> Result<Draft, Box<dyn std::error::Error>> {
    let evidence = SpotEvidence {
        call: s.call.clone(),
        freq_hz: s.freq_hz,
        mode: s.mode.clone(),
        grid: s.grid.clone(),
        heard_at_ms: s.spotted_at_ms,
        reporter: s.spotter.clone(),
        event_id: None,
    };
    Ok(draft_from_spot(&evidence, None, now)?)
}

/// Save the draft twice in a throwaway log, as a retry would, and check that
/// one contact matching the draft is stored.
fn practice(d: &Draft) -> Result<(), Box<dyn std::error::Error>> {
    let mut db = SqliteLogbook::open_in_memory()?;
    let id = match db.insert_qso_once(&d.key, &d.qso)? {
        Saved::Inserted(id) => id,
        other => return Err(format!("practice save was not new: {other:?}").into()),
    };
    let again = db.insert_qso_once(&d.key, &d.qso)?;
    if again != (Saved::AlreadyStored { id, differs: false }) {
        return Err("a retried practice save was not recognised".into());
    }
    let saved = db.get_qso(id)?.ok_or("missing practice contact")?;
    if !fathomlogger_core::same_contact(&saved, &d.qso) || db.search("", 10)?.len() != 1 {
        return Err("practice record mismatch".into());
    }
    Ok(())
}

fn listen(call: Callsign, check: bool) -> Result<String, Box<dyn std::error::Error>> {
    let mut socket = TcpStream::connect("127.0.0.1:7300")?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    // CW accepts a queued login. Its callsign prompt has no line ending.
    write!(socket, "{call}\r\n")?;
    let mut reader = BufReader::new(socket);
    let mut logged_in = false;
    let mut list = Aggregator::default();
    let hunted = Hunted::default();
    loop {
        let mut line = String::new();
        let n = reader.by_ref().take(2049).read_line(&mut line)?;
        if n == 0 || !line.ends_with('\n') || n > 2048 {
            return Err("CW disconnected or sent an incomplete or oversized line".into());
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if !logged_in {
            if line.contains("Callsign not recognized") {
                return Err("CW rejected the callsign".into());
            }
            if line.contains(&format!("{call} de FATHOM ")) && line.ends_with("Fathom >") {
                logged_in = true;
                reader
                    .get_ref()
                    .set_read_timeout(check.then_some(Duration::from_secs(60)))?;
                println!("Connected to FathomCW on 127.0.0.1:7300");
            }
            continue;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
        if let Some((clicked, s)) = event(line, now) {
            let utc = UtcTime::from_millis(s.spotted_at_ms.rem_euclid(86400000) as u32)?;
            if clicked {
                let d = draft(&s, now)?;
                let notes: Vec<String> = d.notes.iter().map(ToString::to_string).collect();
                println!(
                    "Draft {} {} Hz CW {}Z ({})",
                    d.qso.call,
                    s.freq_hz,
                    d.qso.time_on.to_adif(),
                    notes.join("; ")
                );
                if check {
                    practice(&d)?;
                    return Ok("Practice contact verified in memory and discarded".into());
                }
            } else {
                if list.spots().len() >= 4096 {
                    list = Aggregator::default();
                }
                let index = list.ingest(s, &hunted);
                let row = &list.spots()[index];
                let target = row.qsy();
                println!(
                    "Spot {} {} Hz CW {}Z via {} (copies {})",
                    target.call,
                    target.freq_hz,
                    utc.to_adif(),
                    row.spot.spotter,
                    row.count
                );
            }
        }
    }
}

pub fn run(args: Vec<String>) -> Result<String, String> {
    let check = match args.as_slice() {
        [_] => false,
        [_, option] if option == "--practice" => true,
        _ => return Err("usage: fathomlogger telnet CALL [--practice]".into()),
    };
    let call = Callsign::parse(&args[0]).map_err(|e| e.to_string())?;
    listen(call, check)
        .map_err(|e| format!("CW 127.0.0.1:7300 (only passwordless loopback supported): {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_before_midnight_and_click_after_midnight() {
        let now = 1704067200000;
        let (clicked, s) = event(
            "DX de N0CALL-#:   7000.4  W1AMXY          24 dB  18 WPM CQ        VALID 2359Z",
            now,
        )
        .unwrap();
        assert!(!clicked);
        assert_eq!(s.spotted_at_ms, now - 60000);
        assert_eq!(s.freq_hz, 7000400);
        let (clicked, draft) = event(
            "To ALL de SKIMMER <0001Z> : Clicked on \"W1AMXY/P\" at 7000.4",
            now,
        )
        .unwrap();
        assert!(clicked);
        assert_eq!(draft.spotted_at_ms, now + 60000);
        let d = super::draft(&draft, now + 90_000).unwrap();
        assert_eq!(d.qso.time_on.to_adif(), "000130");
        assert_eq!(d.qso.qso_date.to_adif(), "20240101");
        assert_eq!(d.qso.freq_hz, Some(7_000_400));
        assert_eq!(
            d.notes.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["no rig reading; frequency from the spot", "heard 30 s ago"]
        );
        practice(&d).unwrap();
    }
    #[test]
    fn ignores_unusable_input() {
        for line in [
            "DX de N0CALL-#: 7000.4 W1AMXY CQ 2560Z",
            "DX de N0CALL-#: NaN W1AMXY CQ 1230Z",
            "To ALL de SKIMMER <0001Z> : Clicked on \"\" at 7000.4",
            "SKIMMER/QSY 7000.4",
        ] {
            assert!(event(line, 0).is_none());
        }
    }
}
