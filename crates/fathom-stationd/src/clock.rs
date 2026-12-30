// SPDX-License-Identifier: GPL-2.0-or-later

//! The station's clock against a reference: GPS time sentences, the time code
//! of WWV and WWVH, or an offset the operator entered.
//!
//! A GPS receiver sends NMEA 0183 lines. Only time and fix quality are read:
//! `RMC` and `ZDA` for the UTC time, `GGA` for the fix and the satellite
//! count. The newest position stays here for [`ClockState::exact`], which only
//! the station panel asks. It becomes a grid square for the apps only after
//! [`ClockState::with_place`]. A line with a bad checksum is ignored.
//!
//! Without a pulse-per-second line, an NMEA time is the start of a second
//! and the sentence arrives some time after it, so the offset is good to
//! about half a second. The offset reported is the median of the last few,
//! which drops a late sentence.

use std::io::BufRead;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fathom_audio::SpscRing;
use fathom_ipc::{ClockReport, ClockSource};

use crate::place::{self, Exact, Place};
use crate::wwv::Reader;

/// Offsets kept for the median.
const KEEP: usize = 9;
/// How sure an NMEA offset is without PPS, in milliseconds either way.
const NMEA_UNCERTAINTY_MS: u64 = 500;
/// How sure a measured delay is, on top of how the times scatter.
const DELAY_UNCERTAINTY_MS: u64 = 100;
/// How sure a time heard by radio is, on top of how the times scatter: the way
/// from the transmitter, the receiver and the sound card all add to it.
const RADIO_UNCERTAINTY_MS: u64 = 200;
/// Time without a minute heard by radio before it is stale. Signals fade.
const RADIO_STALE_AFTER: Duration = Duration::from_secs(900);
const LISTENING: &str = "listening for the time code of WWV or WWVH";
/// Time without a valid sentence before the reference is stale.
pub const STALE_AFTER: Duration = Duration::from_secs(10);

/// What one NMEA line says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sentence {
    /// A UTC time, in milliseconds since the Unix epoch. `valid` is false
    /// when the receiver marks it as not from a fix.
    Time {
        /// Milliseconds since 1970-01-01 UTC.
        utc_ms: i64,
        /// The receiver vouches for it.
        valid: bool,
    },
    /// Fix quality and satellites in use.
    Fix {
        /// `GGA` quality: 0 is no fix.
        quality: u8,
        /// Satellites in use.
        satellites: u8,
    },
}

/// Read one NMEA line. `None` for anything else, a bad checksum, or a
/// sentence this module does not read.
#[must_use]
pub fn parse_nmea(line: &str) -> Option<Sentence> {
    sentence(&fields(line)?)
}

/// The fields of a line whose checksum is right.
fn fields(line: &str) -> Option<Vec<&str>> {
    let body = line.trim().strip_prefix('$')?;
    let (body, sum) = body.split_once('*')?;
    let sum = u8::from_str_radix(sum.get(..2)?, 16).ok()?;
    if body.bytes().fold(0_u8, |acc, b| acc ^ b) != sum {
        return None;
    }
    Some(body.split(',').collect())
}

fn sentence(fields: &[&str]) -> Option<Sentence> {
    let kind = fields.first()?.get(2..)?;
    match kind {
        // $xxRMC,hhmmss.ss,A,lat,N,lon,E,speed,course,ddmmyy,...
        "RMC" => {
            let time = time_of_day_ms(fields.get(1)?)?;
            let date = fields.get(9)?;
            let day = date.get(0..2)?.parse().ok()?;
            let month = date.get(2..4)?.parse().ok()?;
            let year = 2000 + date.get(4..6)?.parse::<i64>().ok()?;
            Some(Sentence::Time {
                utc_ms: days_from_civil(year, month, day)? * 86_400_000 + time,
                valid: *fields.get(2)? == "A",
            })
        }
        // $xxZDA,hhmmss.ss,dd,mm,yyyy,zh,zm
        "ZDA" => {
            let time = time_of_day_ms(fields.get(1)?)?;
            let day = fields.get(2)?.parse().ok()?;
            let month = fields.get(3)?.parse().ok()?;
            let year = fields.get(4)?.parse().ok()?;
            Some(Sentence::Time {
                utc_ms: days_from_civil(year, month, day)? * 86_400_000 + time,
                // ZDA has no status field; the fix from GGA says whether to trust it.
                valid: true,
            })
        }
        // $xxGGA,time,lat,N,lon,E,quality,satellites,...
        "GGA" => Some(Sentence::Fix {
            quality: fields.get(6)?.parse().ok()?,
            satellites: fields.get(7)?.parse().unwrap_or(0),
        }),
        _ => None,
    }
}

/// `hhmmss` or `hhmmss.sss` as milliseconds into the day.
fn time_of_day_ms(text: &str) -> Option<i64> {
    let (whole, frac) = text.split_once('.').unwrap_or((text, ""));
    if whole.len() != 6 || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = whole[0..2].parse().ok()?;
    let minutes: i64 = whole[2..4].parse().ok()?;
    let seconds: i64 = whole[4..6].parse().ok()?;
    if hours > 23 || minutes > 59 || seconds > 60 {
        return None;
    }
    let mut millis = 0_i64;
    let mut scale = 100;
    for digit in frac.bytes().take(3) {
        if !digit.is_ascii_digit() {
            return None;
        }
        millis += i64::from(digit - b'0') * scale;
        scale /= 10;
    }
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + millis)
}

/// Days from 1970-01-01 to a proleptic Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> Option<i64> {
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1..=days_in_month).contains(&day) {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// The computer's clock in milliseconds since the Unix epoch.
#[must_use]
pub fn system_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_millis()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// The reference and what it has said so far. Callers pass the times, so
/// tests need no clock.
#[derive(Debug)]
pub struct ClockState {
    source: ClockSource,
    /// Which transmitter's code, when the reference is one.
    broadcast: Option<&'static str>,
    offsets: Vec<i64>,
    last_valid: Option<Instant>,
    fix: Option<(u8, u8)>,
    manual_ms: Option<i64>,
    delay_ms: Option<u16>,
    note: Option<String>,
    stale_after: Duration,
    place: Option<Place>,
    exact: Option<(Exact, Instant)>,
}

impl ClockState {
    /// A GPS reference with nothing heard yet.
    #[must_use]
    pub fn gps() -> Self {
        Self {
            source: ClockSource::Gps,
            broadcast: None,
            offsets: Vec::new(),
            last_valid: None,
            fix: None,
            manual_ms: None,
            delay_ms: None,
            note: Some("waiting for GPS time".into()),
            stale_after: STALE_AFTER,
            place: None,
            exact: None,
        }
    }

    /// An offset the operator entered: reference minus the computer's
    /// clock, in milliseconds.
    #[must_use]
    pub fn manual(offset_ms: i64) -> Self {
        Self {
            source: ClockSource::Manual,
            manual_ms: Some(offset_ms),
            note: Some("entered by the operator".into()),
            ..Self::gps()
        }
    }

    /// The time code of WWV or WWVH, with nothing heard yet.
    #[must_use]
    pub fn broadcast() -> Self {
        Self {
            // A name that older apps know, since they refuse a new one.
            source: ClockSource::System,
            broadcast: Some("WWV or WWVH"),
            note: Some(LISTENING.into()),
            stale_after: RADIO_STALE_AFTER,
            ..Self::gps()
        }
    }

    /// A minute that began when the computer's clock read `local_ms`.
    pub fn heard(&mut self, utc_ms: i64, local_ms: i64, now: Instant) {
        self.take(utc_ms - local_ms, now);
        self.note = Some("read from the time code".into());
        self.days_apart(utc_ms - local_ms, "the time code");
    }

    fn take(&mut self, offset: i64, now: Instant) {
        if self.offsets.len() == KEEP {
            self.offsets.remove(0);
        }
        self.offsets.push(offset);
        self.last_valid = Some(now);
    }

    /// A reference that lost count of the days is as likely as a computer
    /// that has not learned the date.
    fn days_apart(&mut self, offset: i64, what: &str) {
        let days = offset.abs() / 86_400_000;
        if days > 0 {
            self.note = Some(format!(
                "{what} and this computer are {days} days apart; check both dates"
            ));
        }
    }

    /// Wait longer or shorter before calling the reference stale.
    #[must_use]
    pub fn stale_after(mut self, wait: Duration) -> Self {
        self.stale_after = wait;
        self
    }

    /// Count in how long after the second the receiver's times arrive.
    #[must_use]
    pub fn delayed(mut self, delay_ms: Option<u16>) -> Self {
        self.delay_ms = delay_ms;
        self
    }

    /// The computer's clock was moved by `ms`. A receiver is compared anew.
    pub fn corrected(&mut self, ms: i64) {
        self.manual_ms = self.manual_ms.map(|offset| offset - ms);
        if self.manual_ms.is_none() {
            self.offsets.clear();
            self.last_valid = None;
            let waiting = self.broadcast.map_or("waiting for GPS time", |_| LISTENING);
            self.note = Some(waiting.into());
        }
    }

    /// Also find the grid square, which the operator asked for.
    #[must_use]
    pub fn with_place(mut self) -> Self {
        self.place = Some(Place::default());
        self
    }

    /// The grid square and whether the receiver has a fix now.
    #[must_use]
    pub fn grid(&self, now: Instant) -> Option<(String, bool)> {
        self.place.as_ref()?.grid(now, self.stale_after)
    }

    /// Where the receiver is and how long ago it said so. Only for the
    /// operator, on the panel. `None` when it has no fix or went quiet.
    #[must_use]
    pub fn exact(&self, now: Instant) -> Option<(Exact, Duration)> {
        let (exact, at) = self.exact?;
        let age = now.saturating_duration_since(at);
        (age <= self.stale_after).then_some((exact, age))
    }

    /// Take one NMEA line that arrived when the computer's clock read
    /// `local_ms` and the monotonic clock read `now`.
    pub fn observe(&mut self, line: &str, local_ms: i64, now: Instant) {
        let Some(fields) = fields(line) else {
            return;
        };
        if fields[0].get(2..) == Some("GGA") {
            self.exact = Exact::read(&fields).map(|exact| (exact, now));
            if let (Some(place), Some(fix)) = (self.place.as_mut(), place::gga(&fields)) {
                place.observe(fix, now);
            }
        }
        match sentence(&fields) {
            Some(Sentence::Fix {
                quality,
                satellites,
            }) => self.fix = Some((quality, satellites)),
            Some(Sentence::Time { utc_ms, valid }) => {
                let fixed = self.fix.is_none_or(|(quality, _)| quality > 0);
                if !valid || !fixed {
                    self.note = Some("the GPS receiver has no fix".into());
                    return;
                }
                let offset = utc_ms - local_ms;
                self.take(offset + i64::from(self.delay_ms.unwrap_or(0)), now);
                self.note = Some("NMEA time without PPS".into());
                self.days_apart(offset, "the receiver");
            }
            None => {}
        }
    }

    /// Say why there is no time, such as a device that would not open.
    pub fn set_note(&mut self, note: impl Into<String>) {
        self.note = Some(note.into());
    }

    fn uncertainty(&self) -> Option<u64> {
        let middle = median(&self.offsets)?;
        let scatter = self.offsets.iter().map(|o| o.abs_diff(middle)).max()?;
        if self.broadcast.is_some() {
            return Some(scatter + RADIO_UNCERTAINTY_MS);
        }
        if self.delay_ms.is_none() {
            return Some(NMEA_UNCERTAINTY_MS);
        }
        Some(scatter + DELAY_UNCERTAINTY_MS)
    }

    /// The report at `now`.
    #[must_use]
    pub fn report(&self, now: Instant) -> ClockReport {
        if let Some(offset) = self.manual_ms {
            return ClockReport {
                source: ClockSource::Manual,
                offset_ms: Some(offset),
                uncertainty_ms: None,
                age_ms: None,
                stale: false,
                satellites: None,
                note: self.note.clone(),
                broadcast: None,
            };
        }
        let age = self.last_valid.map(|at| now.saturating_duration_since(at));
        ClockReport {
            source: self.source,
            offset_ms: median(&self.offsets),
            uncertainty_ms: self.uncertainty(),
            age_ms: age.map(|age| u64::try_from(age.as_millis()).unwrap_or(u64::MAX)),
            stale: age.is_none_or(|age| age > self.stale_after),
            satellites: self.fix.map(|(_, satellites)| satellites),
            note: self.note.clone(),
            broadcast: self.broadcast.map(str::to_string),
        }
    }
}

fn median(values: &[i64]) -> Option<i64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    Some(if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2
    })
}

/// Read NMEA lines from `input` on a thread until it ends, feeding `state`.
///
/// # Panics
///
/// The operating system would not start a thread.
pub fn follow(input: impl BufRead + Send + 'static, state: Arc<Mutex<ClockState>>) {
    thread::Builder::new()
        .name("fathom-clock".into())
        .spawn(move || {
            for line in input.lines() {
                let Ok(line) = line else { break };
                let mut state = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.observe(&line, system_ms(), Instant::now());
            }
            state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_note("the GPS receiver stopped sending");
        })
        .expect("clock thread");
}

/// Read the time code from the input `device`, or the default one, until the
/// station stops. A device that is gone is opened again.
///
/// # Panics
///
/// The operating system would not start a thread.
pub fn listen(device: Option<String>, state: Arc<Mutex<ClockState>>) {
    thread::Builder::new()
        .name("fathom-wwv".into())
        .spawn(move || loop {
            let Err(why) = hear(device.as_deref(), &state);
            state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_note(why);
            thread::sleep(REOPEN);
        })
        .expect("time code thread");
}

/// How long to wait before a sound input is opened again.
const REOPEN: Duration = Duration::from_secs(10);

fn hear(
    device: Option<&str>,
    state: &Mutex<ClockState>,
) -> Result<std::convert::Infallible, String> {
    let rate = fathom_audio::input_format(device)
        .map_err(|e| e.to_string())?
        .sample_rate_hz;
    let ring = Arc::new(SpscRing::new(rate as usize));
    let stream =
        fathom_audio::device::open_input(device, Arc::clone(&ring)).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let mut reader = Reader::new(rate);
    let mut part = vec![0.0; rate as usize / 10];
    let (mut dropped, mut frames, mut moved) = (0, 0, started);
    let mut heard = false;
    loop {
        thread::sleep(Duration::from_millis(20));
        if let Some(fault) = stream.fault() {
            return Err(fault);
        }
        let now = Instant::now();
        if stream.health().frames() != frames {
            (frames, moved) = (stream.health().frames(), now);
        } else if now.duration_since(moved) > Duration::from_secs(5) {
            return Err("the sound input gives no sound".into());
        }
        if stream.dropped() != dropped {
            // The seconds no longer follow each other.
            dropped = stream.dropped();
            reader.reset();
        }
        // All that is there, so that what came last came now.
        let taken = ring.pop_slice(&mut part);
        let at = now.duration_since(started).as_secs_f64() * 1_000.0;
        let minute = reader.push(&part[..taken], at);
        let mut state = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(minute) = minute {
            let ago = (at - minute.started_ms).round() as i64;
            state.heard(minute.utc_ms, system_ms() - ago, now);
        } else if heard != reader.heard() && state.last_valid.is_none() {
            state.set_note(if reader.heard() {
                "the time code is heard; two whole minutes are needed"
            } else {
                LISTENING
            });
        }
        heard = reader.heard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Append the checksum to a sentence body.
    fn nmea(body: &str) -> String {
        let sum = body.bytes().fold(0_u8, |acc, b| acc ^ b);
        format!("${body}*{sum:02X}")
    }

    // 2026-12-21 14:03:07.500 UTC.
    const AT: i64 = 1_797_861_787_500;

    #[test]
    fn reads_time_from_rmc_and_zda() {
        let rmc = nmea("GPRMC,140307.50,A,0000.000,N,00000.000,E,0.0,0.0,211226,,,A");
        assert_eq!(
            parse_nmea(&rmc),
            Some(Sentence::Time {
                utc_ms: AT,
                valid: true
            })
        );
        let zda = nmea("GNZDA,140307.5,21,12,2026,00,00");
        assert_eq!(
            parse_nmea(&zda),
            Some(Sentence::Time {
                utc_ms: AT,
                valid: true
            })
        );
        let void = nmea("GPRMC,140307.50,V,,,,,,,211226,,,N");
        assert_eq!(
            parse_nmea(&void),
            Some(Sentence::Time {
                utc_ms: AT,
                valid: false
            })
        );
    }

    #[test]
    fn reads_the_fix_and_not_the_position() {
        let gga = nmea("GPGGA,140307.00,0000.000,N,00000.000,E,1,07,1.0,0.0,M,0.0,M,,");
        assert_eq!(
            parse_nmea(&gga),
            Some(Sentence::Fix {
                quality: 1,
                satellites: 7
            })
        );
    }

    #[test]
    fn the_square_is_found_only_when_asked_for() {
        let line = nmea("GPGGA,140307.00,0000.500,N,00000.500,E,1,07,1.0,0.0,M,0.0,M,,");
        let now = Instant::now();
        let mut state = ClockState::gps();
        state.observe(&line, 0, now);
        assert_eq!(state.grid(now), None);
        let mut state = ClockState::gps().with_place();
        state.observe(&line, 0, now);
        assert_eq!(state.grid(now), Some(("JJ00aa".into(), true)));
        assert_eq!(state.report(now).satellites, Some(7));
    }

    #[test]
    fn a_known_delay_is_counted_in_and_a_correction_starts_anew() {
        let line = nmea("GNZDA,140307.5,21,12,2026,00,00");
        let now = Instant::now();
        let mut state = ClockState::gps().delayed(Some(240));
        for late in [200, 240, 270] {
            state.observe(&line, AT + late, now);
        }
        let report = state.report(now);
        assert_eq!(
            (report.offset_ms, report.uncertainty_ms),
            (Some(0), Some(140))
        );
        state.corrected(5);
        assert_eq!(state.report(now).offset_ms, None);
        let mut by_hand = ClockState::manual(-250);
        by_hand.corrected(-250);
        assert_eq!(by_hand.report(now).offset_ms, Some(0));
    }

    #[test]
    fn dates_far_apart_are_named() {
        let mut state = ClockState::gps();
        let line = nmea("GNZDA,140307.5,21,12,2026,00,00");
        state.observe(&line, AT - 1024 * 7 * 86_400_000, Instant::now());
        let note = state.report(Instant::now()).note.unwrap();
        assert!(note.contains("7168 days"), "{note}");
    }

    #[test]
    fn bad_lines_are_ignored() {
        let rmc = nmea("GPRMC,140307.50,A,0000.000,N,00000.000,E,0.0,0.0,211226,,,A");
        let broken = rmc.replace("140307", "140308");
        assert_eq!(parse_nmea(&broken), None);
        assert_eq!(parse_nmea("GPRMC,140307.50,A"), None);
        assert_eq!(parse_nmea(&nmea("GPGSV,3,1,11")), None);
        assert_eq!(parse_nmea(&nmea("GPRMC,250000,A,,,,,,,211226,,,A")), None);
        assert_eq!(parse_nmea(&nmea("GNZDA,140307,31,02,2026,00,00")), None);
        assert_eq!(parse_nmea(&nmea("GNZDA,140307,29,02,2026,00,00")), None);
        assert!(parse_nmea(&nmea("GNZDA,140307,29,02,2028,00,00")).is_some());
        assert_eq!(parse_nmea(""), None);
    }

    #[test]
    fn the_offset_is_the_median_and_goes_stale() {
        let start = Instant::now();
        let mut state = ClockState::gps().stale_after(Duration::from_secs(10));
        let report = state.report(start);
        assert_eq!(report.offset_ms, None);
        assert!(report.stale);
        assert!(report.note.unwrap().contains("waiting"));

        state.observe(
            &nmea("GPGGA,140307.00,0000.000,N,00000.000,E,1,07,1.0,0.0,M,0.0,M,,"),
            0,
            start,
        );
        // The computer is 240 ms behind; one sentence arrives 900 ms late.
        for (n, late) in [0, 0, 900, 0, 0].into_iter().enumerate() {
            let utc = AT + 1000 * i64::try_from(n).unwrap();
            let line = nmea(&format!(
                "GNZDA,{},21,12,2026,00,00",
                format_time(utc - days_from_civil(2026, 12, 21).unwrap() * 86_400_000)
            ));
            state.observe(&line, utc - 240 + late, start);
        }
        let report = state.report(start + Duration::from_secs(2));
        assert_eq!(report.source, ClockSource::Gps);
        assert_eq!(report.offset_ms, Some(240));
        assert_eq!(report.satellites, Some(7));
        assert_eq!(report.age_ms, Some(2000));
        assert!(!report.stale);

        let later = state.report(start + Duration::from_secs(11));
        assert!(later.stale);
        assert_eq!(later.offset_ms, Some(240));
    }

    /// The inverse of `days_from_civil`.
    fn civil_from_days(days: i64) -> (i64, i64, i64) {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        (year, month, day)
    }

    #[test]
    fn dates_round_trip() {
        for days in [0, 59, 365, 10_957, 20_808, 20_819] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), Some(days));
        }
    }

    fn format_time(ms_of_day: i64) -> String {
        let seconds = ms_of_day / 1000;
        format!(
            "{:02}{:02}{:02}.{:03}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60,
            ms_of_day % 1000
        )
    }

    #[test]
    fn no_fix_gives_no_offset() {
        let start = Instant::now();
        let mut state = ClockState::gps();
        state.observe(&nmea("GPGGA,140307.00,,,,,0,00,,,M,,M,,"), 0, start);
        state.observe(&nmea("GNZDA,140307.5,21,12,2026,00,00"), AT, start);
        let report = state.report(start);
        assert_eq!(report.offset_ms, None);
        assert!(report.note.unwrap().contains("no fix"));
    }

    #[test]
    fn a_time_heard_by_radio_keeps_its_name_and_lasts_through_a_fade() {
        let mut state = ClockState::broadcast();
        let start = Instant::now();
        let first = state.report(start);
        assert_eq!(first.source, ClockSource::System);
        assert_eq!(first.broadcast.as_deref(), Some("WWV or WWVH"));
        assert!(first.stale && first.offset_ms.is_none());
        for (n, offset) in [300, 340, 310].into_iter().enumerate() {
            state.heard(AT + offset, AT, start + Duration::from_secs(60 * n as u64));
        }
        let later = state.report(start + Duration::from_secs(900));
        assert_eq!(later.offset_ms, Some(310));
        assert_eq!(later.uncertainty_ms, Some(230));
        assert!(!later.stale);
        assert!(state.report(start + Duration::from_secs(1_100)).stale);
        state.corrected(310);
        let anew = state.report(start);
        assert!(anew.offset_ms.is_none() && anew.note.unwrap().contains("WWV"));
        state.heard(AT + 3 * 86_400_000, AT, start);
        assert!(state.report(start).note.unwrap().contains("3 days"));
    }

    #[test]
    fn a_manual_offset_is_reported_as_entered() {
        let report = ClockState::manual(-1500).report(Instant::now());
        assert_eq!(report.source, ClockSource::Manual);
        assert_eq!(report.offset_ms, Some(-1500));
        assert!(!report.stale);
    }

    #[test]
    fn a_followed_stream_feeds_the_state_and_says_when_it_ends() {
        let state = Arc::new(Mutex::new(ClockState::gps()));
        let now_line = {
            let ms = system_ms();
            let (year, month, day) = civil_from_days(ms.div_euclid(86_400_000));
            nmea(&format!(
                "GNZDA,{},{day:02},{month:02},{year},00,00",
                format_time(ms.rem_euclid(86_400_000))
            ))
        };
        follow(
            std::io::Cursor::new(format!("{now_line}\r\n")),
            Arc::clone(&state),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let report = state.lock().unwrap().report(Instant::now());
            if report.note.as_deref() == Some("the GPS receiver stopped sending") {
                assert!(report.offset_ms.unwrap().abs() < 1000, "{report:?}");
                break;
            }
            assert!(Instant::now() < deadline, "{report:?}");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
