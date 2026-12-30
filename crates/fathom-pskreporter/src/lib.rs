// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Spot uploads for operators who choose to share what they hear.
//!
//! Nothing here sends a datagram until [`PskReporter::configure`] turns it
//! on with a callsign and a grid. The default is off, and a placeholder
//! callsign is refused.
//!
//! The wire format is the service's IPFIX dialect: a 16-byte header, the
//! receiver and sender templates in the first three datagrams and then
//! hourly, one receiver record, and the sender records. Datagrams go out
//! at most every five minutes (plus a random delay), and each call at most
//! once per five minutes and once an hour on the same band.

use std::collections::HashMap;
use std::net::{ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fathom_callsign::is_plausible;
use serde::Serialize;

/// Default collector, used only after the operator enables reporting.
pub const SERVER: &str = "report.pskreporter.info:4739";

/// IPFIX enterprise number for this collector.
const ENTERPRISE: u32 = 30351;
const RECEIVER_TEMPLATE: u16 = 0x9A20;
const SENDER_TEMPLATE: u16 = 0x9A21;
const SEND_EVERY_SECS: u64 = 300;
const JITTER_SECS: u64 = 45;
const FIRST_SEND_SECS: u64 = 30;
const SAME_CALL_SECS: u64 = 300;
const SAME_BAND_SECS: u64 = 3600;
const TEMPLATE_EVERY_SECS: u64 = 3600;
const MAX_DATAGRAM: usize = 1400;

/// Who is listening, as the collector shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    /// Operator callsign. `N0CALL` is rejected.
    pub call: String,
    /// Four- or six-character grid.
    pub grid: String,
    /// Antenna text, truncated to 64 characters.
    pub antenna: String,
    /// Software text, truncated to 64 characters.
    pub software: String,
}

impl Station {
    /// Build a station record.
    ///
    /// # Errors
    ///
    /// The callsign is empty, `N0CALL`, or not plausible, or the grid is not
    /// four or six characters.
    pub fn new(call: &str, grid: &str, antenna: &str, software: &str) -> Result<Self, String> {
        let call = call.trim().to_ascii_uppercase();
        if call.is_empty() || call == "N0CALL" || !is_plausible(&call) {
            return Err("reporting needs your own callsign".into());
        }
        let grid =
            normalize_grid(grid).ok_or("reporting needs your grid square, like FN31 or FN31pr")?;
        Ok(Self {
            call,
            grid,
            antenna: antenna.trim().chars().take(64).collect(),
            software: software.trim().chars().take(64).collect(),
        })
    }
}

/// `fn31HN` becomes `FN31pr`. Four or six characters, otherwise [`None`].
#[must_use]
pub fn normalize_grid(grid: &str) -> Option<String> {
    let g: Vec<char> = grid.trim().chars().collect();
    if g.len() != 4 && g.len() != 6 {
        return None;
    }
    let field = |c: char| {
        let upper = c.to_ascii_uppercase();
        upper.is_ascii_uppercase() && upper <= 'R'
    };
    let sub = |c: char| {
        let lower = c.to_ascii_lowercase();
        lower.is_ascii_lowercase() && lower <= 'x'
    };
    if !(field(g[0]) && field(g[1]) && g[2].is_ascii_digit() && g[3].is_ascii_digit()) {
        return None;
    }
    if g.len() == 6 && !(sub(g[4]) && sub(g[5])) {
        return None;
    }
    let mut out: String = g[..2].iter().map(|c| c.to_ascii_uppercase()).collect();
    out.extend(&g[2..4]);
    out.extend(g[4..].iter().map(|c| c.to_ascii_lowercase()));
    Some(out)
}

/// One reception the operator has confirmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Heard callsign.
    pub call: String,
    /// Dial frequency in hertz.
    pub hz: u64,
    /// Signal-to-noise ratio in decibels.
    pub snr_db: i8,
    /// Mode name carried in the datagram.
    pub mode: String,
    /// Unix time of the reception.
    pub unix: u32,
}

/// A band bucket for the hourly repeat rule.
fn band_key(hz: u64) -> u64 {
    let mhz = hz / 1_000_000;
    if mhz < 30 {
        mhz
    } else {
        mhz / 10 * 10
    }
}

/// Decides what to send and when. No clock and no socket: tests drive it.
pub struct Batcher {
    pending: Vec<Report>,
    sent: HashMap<String, (u64, u64)>,
    next_send: u64,
    templates_left: u8,
    templates_at: u64,
    sequence: u32,
    domain: u32,
    rng: u64,
}

impl Batcher {
    /// A batcher whose first datagram is due about half a minute after `now`.
    #[must_use]
    pub fn new(now: u64, seed: u64) -> Self {
        let mut batcher = Self {
            pending: Vec::new(),
            sent: HashMap::new(),
            next_send: 0,
            templates_left: 3,
            templates_at: now,
            sequence: 0,
            domain: 0,
            rng: seed | 1,
        };
        batcher.domain = batcher.random() as u32;
        batcher.next_send = now + FIRST_SEND_SECS + batcher.random() % JITTER_SECS;
        batcher
    }

    fn random(&mut self) -> u64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Reports waiting for the next datagram.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Queue `report` unless that call was sent recently. `true` when queued.
    pub fn offer(&mut self, report: Report, now: u64) -> bool {
        if report.call.is_empty() || !is_plausible(&report.call) {
            return false;
        }
        let band = band_key(report.hz);
        if self.pending.iter().any(|queued| queued.call == report.call) {
            return false;
        }
        if let Some(&(last_band, at)) = self.sent.get(&report.call) {
            let age = now.saturating_sub(at);
            if age < SAME_CALL_SECS || (last_band == band && age < SAME_BAND_SECS) {
                return false;
            }
        }
        self.sent.insert(report.call.clone(), (band, now));
        self.pending.push(report);
        true
    }

    /// A datagram when one is due, or when the queue fills one.
    pub fn take(&mut self, station: &Station, now: u64) -> Option<Vec<u8>> {
        if self.pending.is_empty() {
            return None;
        }
        if now.saturating_sub(self.templates_at) >= TEMPLATE_EVERY_SECS {
            self.templates_left = 3;
            self.templates_at = now;
        }
        let templates = self.templates_left > 0;
        let full = encoded_len(station, &self.pending, templates) >= MAX_DATAGRAM;
        if now < self.next_send && !full {
            return None;
        }
        let mut count = 0;
        while count < self.pending.len()
            && encoded_len(station, &self.pending[..count + 1], templates) <= MAX_DATAGRAM
        {
            count += 1;
        }
        let count = count.max(1);
        let batch: Vec<Report> = self.pending.drain(..count).collect();
        self.sequence = self.sequence.wrapping_add(batch.len() as u32);
        let packet = encode(
            station,
            &batch,
            templates,
            now as u32,
            self.sequence,
            self.domain,
        );
        if templates {
            self.templates_left -= 1;
        }
        self.next_send = now + SEND_EVERY_SECS + self.random() % JITTER_SECS;
        Some(packet)
    }

    /// Drop calls whose hour has passed.
    pub fn forget_old(&mut self, now: u64) {
        self.sent
            .retain(|_, (_, at)| now.saturating_sub(*at) < SAME_BAND_SECS);
    }

    /// Make the next [`take`](Self::take) due immediately. Used by tests.
    pub fn force_due(&mut self) {
        self.next_send = 0;
    }
}

fn field(out: &mut Vec<u8>, id: u16, len: u16) {
    out.extend_from_slice(&(0x8000 | id).to_be_bytes());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&ENTERPRISE.to_be_bytes());
}

/// Receiver options template.
#[must_use]
pub fn receiver_template() -> Vec<u8> {
    let mut out = vec![0, 3, 0, 0];
    out.extend_from_slice(&RECEIVER_TEMPLATE.to_be_bytes());
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    for id in [2, 4, 8, 9] {
        field(&mut out, id, 0xFFFF);
    }
    finish_set(out)
}

/// Sender template. Mode is a variable string; frequency is 5 bytes.
#[must_use]
pub fn sender_template() -> Vec<u8> {
    let mut out = vec![0, 2, 0, 0];
    out.extend_from_slice(&SENDER_TEMPLATE.to_be_bytes());
    out.extend_from_slice(&6u16.to_be_bytes());
    field(&mut out, 1, 0xFFFF);
    field(&mut out, 5, 5);
    field(&mut out, 6, 1);
    field(&mut out, 10, 0xFFFF);
    field(&mut out, 11, 1);
    out.extend_from_slice(&150u16.to_be_bytes());
    out.extend_from_slice(&4u16.to_be_bytes());
    finish_set(out)
}

fn finish_set(mut out: Vec<u8>) -> Vec<u8> {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    let len = u16::try_from(out.len()).unwrap_or(u16::MAX);
    out[2..4].copy_from_slice(&len.to_be_bytes());
    out
}

fn text(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    let len = bytes.len().min(254);
    out.push(u8::try_from(len).unwrap_or(254));
    out.extend_from_slice(&bytes[..len]);
}

fn receiver_record(station: &Station) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&RECEIVER_TEMPLATE.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    text(&mut out, &station.call);
    text(&mut out, &station.grid);
    text(&mut out, &station.software);
    text(&mut out, &station.antenna);
    finish_set(out)
}

fn sender_records(reports: &[Report]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&SENDER_TEMPLATE.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    for report in reports {
        text(&mut out, &report.call);
        out.extend_from_slice(&report.hz.to_be_bytes()[3..]);
        out.push(report.snr_db as u8);
        text(&mut out, &report.mode);
        out.push(1);
        out.extend_from_slice(&report.unix.to_be_bytes());
    }
    finish_set(out)
}

fn encoded_len(station: &Station, reports: &[Report], templates: bool) -> usize {
    let templates = if templates {
        receiver_template().len() + sender_template().len()
    } else {
        0
    };
    16 + templates + receiver_record(station).len() + sender_records(reports).len()
}

/// One datagram. `sequence` counts reports sent so far, including these.
#[must_use]
pub fn encode(
    station: &Station,
    reports: &[Report],
    templates: bool,
    unix: u32,
    sequence: u32,
    domain: u32,
) -> Vec<u8> {
    let mut out = vec![0, 10, 0, 0];
    out.extend_from_slice(&unix.to_be_bytes());
    out.extend_from_slice(&sequence.to_be_bytes());
    out.extend_from_slice(&domain.to_be_bytes());
    if templates {
        out.extend(receiver_template());
        out.extend(sender_template());
    }
    out.extend(receiver_record(station));
    out.extend(sender_records(reports));
    let len = u16::try_from(out.len()).unwrap_or(u16::MAX);
    out[2..4].copy_from_slice(&len.to_be_bytes());
    out
}

/// What the uploader last did. `enabled` is false until configured.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PskStatus {
    /// Whether the operator turned reporting on.
    pub enabled: bool,
    /// Callsign in use, empty while off.
    pub call: String,
    /// Grid in use.
    pub grid: String,
    /// Reports waiting.
    pub queued: usize,
    /// Reports handed to the socket.
    pub reports_sent: u64,
    /// Datagrams handed to the socket.
    pub datagrams_sent: u64,
    /// Unix time of the last successful send.
    pub last_sent_unix: Option<u64>,
    /// Last socket or lookup error.
    pub error: Option<String>,
}

struct Inner {
    station: Option<Station>,
    batcher: Batcher,
    status: PskStatus,
}

/// The uploader. Off until configured. The worker wakes once a second.
#[derive(Clone)]
pub struct PskReporter {
    inner: Arc<Mutex<Inner>>,
    software: String,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);
    nanos ^ u64::from(std::process::id()).rotate_left(32)
}

fn lock(inner: &Mutex<Inner>) -> std::sync::MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PskReporter {
    /// Start the worker. `software` is the decoding-software string.
    /// Reporting stays off.
    #[must_use]
    pub fn start(software: &str) -> Self {
        let server = std::env::var("FATHOM_PSKREPORTER")
            .ok()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| SERVER.to_string());
        Self::start_to(software, server)
    }

    /// Same as [`start`](Self::start), sending to `server`. Tests point this at a local socket.
    #[must_use]
    pub fn start_to(software: &str, server: String) -> Self {
        let reporter = Self {
            inner: Arc::new(Mutex::new(Inner {
                station: None,
                batcher: Batcher::new(unix_now(), seed()),
                status: PskStatus::default(),
            })),
            software: software.to_string(),
        };
        let inner = Arc::clone(&reporter.inner);
        std::thread::Builder::new()
            .name("fathom-pskreporter".into())
            .spawn(move || run(inner, server))
            .ok();
        reporter
    }

    /// Turn reporting on, or off. Off drops anything queued.
    ///
    /// # Errors
    ///
    /// The station is not acceptable. See [`Station::new`].
    pub fn configure(
        &self,
        enabled: bool,
        call: &str,
        grid: &str,
        antenna: &str,
    ) -> Result<PskStatus, String> {
        let mut inner = lock(&self.inner);
        if !enabled {
            inner.station = None;
            inner.batcher = Batcher::new(unix_now(), seed());
            inner.status.enabled = false;
            inner.status.queued = 0;
            inner.status.error = None;
            return Ok(inner.status.clone());
        }
        let station = Station::new(call, grid, antenna, &self.software)?;
        let changed = inner.station.as_ref() != Some(&station);
        inner.status.enabled = true;
        inner.status.call.clone_from(&station.call);
        inner.status.grid.clone_from(&station.grid);
        if changed {
            inner.batcher = Batcher::new(unix_now(), seed());
            inner.station = Some(station);
        }
        Ok(inner.status.clone())
    }

    /// Queue confirmed receptions. Ignored while reporting is off.
    pub fn offer(&self, reports: &[Report]) {
        let mut inner = lock(&self.inner);
        if inner.station.is_none() {
            return;
        }
        let now = unix_now();
        for report in reports {
            inner.batcher.offer(report.clone(), now);
        }
        inner.status.queued = inner.batcher.pending();
    }

    /// A copy of the current status.
    #[must_use]
    pub fn status(&self) -> PskStatus {
        let mut inner = lock(&self.inner);
        inner.status.queued = inner.batcher.pending();
        inner.status.clone()
    }

    /// Mark the queue due now, for tests.
    pub fn force_due(&self) {
        lock(&self.inner).batcher.force_due();
    }
}

fn run(inner: Arc<Mutex<Inner>>, server: String) {
    let mut socket: Option<UdpSocket> = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = unix_now();
        let packet = {
            let mut guard = lock(&inner);
            guard.batcher.forget_old(now);
            let station = guard.station.clone();
            let packet = station
                .as_ref()
                .and_then(|station| guard.batcher.take(station, now));
            guard.status.queued = guard.batcher.pending();
            packet
        };
        let Some(packet) = packet else { continue };
        if socket.is_none() {
            socket = UdpSocket::bind("0.0.0.0:0").ok();
        }
        let result = match socket.as_ref() {
            None => Err("could not open a UDP socket".to_string()),
            Some(socket) => server
                .to_socket_addrs()
                .map_err(|err| format!("could not look up {server}: {err}"))
                .and_then(|mut addrs| {
                    addrs
                        .next()
                        .ok_or_else(|| format!("no address for {server}"))
                })
                .and_then(|addr| socket.send_to(&packet, addr).map_err(|err| err.to_string())),
        };
        let mut guard = lock(&inner);
        match result {
            Ok(_) => {
                guard.status.datagrams_sent += 1;
                guard.status.reports_sent += count_reports(&packet) as u64;
                guard.status.last_sent_unix = Some(now);
                guard.status.error = None;
            }
            Err(err) => guard.status.error = Some(err),
        }
    }
}

/// Reports in one of our datagrams.
#[must_use]
pub fn count_reports(packet: &[u8]) -> usize {
    decode_reports(packet).len()
}

/// Read the sender records back out of a datagram this crate built.
#[must_use]
pub fn decode_reports(packet: &[u8]) -> Vec<Report> {
    let mut reports = Vec::new();
    let mut at = 16;
    while at + 4 <= packet.len() {
        let id = u16::from_be_bytes([packet[at], packet[at + 1]]);
        let len = u16::from_be_bytes([packet[at + 2], packet[at + 3]]) as usize;
        if len < 4 || at + len > packet.len() {
            break;
        }
        if id == SENDER_TEMPLATE {
            let body = &packet[at + 4..at + len];
            let mut p = 0;
            while p < body.len() && body[p] != 0 {
                let n = body[p] as usize;
                if p + 1 + n + 5 + 1 >= body.len() {
                    break;
                }
                let call = String::from_utf8_lossy(&body[p + 1..p + 1 + n]).into_owned();
                p += 1 + n;
                let mut hz = 0u64;
                for byte in &body[p..p + 5] {
                    hz = (hz << 8) | u64::from(*byte);
                }
                p += 5;
                let snr_db = body[p] as i8;
                p += 1;
                if p >= body.len() {
                    break;
                }
                let mode_len = body[p] as usize;
                p += 1;
                if p + mode_len + 1 + 4 > body.len() {
                    break;
                }
                let mode = String::from_utf8_lossy(&body[p..p + mode_len]).into_owned();
                p += mode_len + 1;
                let unix = u32::from_be_bytes([body[p], body[p + 1], body[p + 2], body[p + 3]]);
                p += 4;
                reports.push(Report {
                    call,
                    hz,
                    snr_db,
                    mode,
                    unix,
                });
            }
        }
        at += len;
    }
    reports
}

#[cfg(test)]
mod tests {
    use super::*;

    fn station() -> Station {
        Station::new("k1abc", "fn31pr", "Dipole", "Fathom 0.1.0").unwrap()
    }

    fn report(call: &str, hz: u64) -> Report {
        Report {
            call: call.into(),
            hz,
            snr_db: 17,
            mode: "CW".into(),
            unix: 1_765_000_000,
        }
    }

    #[test]
    fn station_needs_a_real_call_and_grid() {
        assert_eq!(station().call, "K1ABC");
        assert_eq!(station().grid, "FN31pr");
        assert!(Station::new("", "FN31", "", "x").is_err());
        assert!(Station::new("N0CALL", "FN31", "", "x").is_err());
        assert!(Station::new("K1AMXT", "", "", "x").is_err());
        assert!(Station::new("K1AMXT", "ZZ42", "", "x").is_err());
        assert_eq!(normalize_grid("io91WM").as_deref(), Some("IO91wm"));
    }

    #[test]
    fn templates_match_the_documented_layout() {
        let receiver = receiver_template();
        let mut expected = vec![0x00, 0x03, 0x00, 0x2C, 0x9A, 0x20, 0x00, 0x04, 0x00, 0x01];
        for id in [2u8, 4, 8, 9] {
            expected.extend_from_slice(&[0x80, id, 0xFF, 0xFF, 0x00, 0x00, 0x76, 0x8F]);
        }
        expected.extend_from_slice(&[0, 0]);
        assert_eq!(receiver, expected);
        let sender = sender_template();
        assert_eq!(sender.len(), 52);
        assert_eq!(
            &sender[..8],
            &[0x00, 0x02, 0x00, 0x34, 0x9A, 0x21, 0x00, 0x06]
        );
    }

    #[test]
    fn datagram_round_trips() {
        let reports = vec![
            report("K1AMXT", 14_025_300),
            Report {
                snr_db: -5,
                mode: "SSB".into(),
                ..report("W1AMXY", 7_011_000)
            },
        ];
        let packet = encode(&station(), &reports, true, 1_765_000_123, 2, 0xDEAD_BEEF);
        assert_eq!(&packet[..2], &[0, 10]);
        assert_eq!(
            u16::from_be_bytes([packet[2], packet[3]]) as usize,
            packet.len()
        );
        assert!(packet.len().is_multiple_of(4));
        assert_eq!(decode_reports(&packet), reports);
        let text = String::from_utf8_lossy(&packet);
        for part in ["K1ABC", "FN31pr", "Fathom 0.1.0", "Dipole"] {
            assert!(text.contains(part), "{part}");
        }
    }

    #[test]
    fn batches_wait_and_skip_repeats() {
        let start = 1_765_000_000;
        let mut batcher = Batcher::new(start, 42);
        assert!(batcher.offer(report("K1AMXT", 14_025_000), start));
        assert!(!batcher.offer(report("K1AMXT", 14_026_000), start + 1));
        assert!(batcher.take(&station(), start + 5).is_none());
        let due = start + FIRST_SEND_SECS + JITTER_SECS;
        let first = batcher.take(&station(), due).expect("first datagram");
        assert_eq!(decode_reports(&first).len(), 1);
        assert!(!batcher.offer(report("K1AMXT", 14_025_000), due + 100));
        assert!(batcher.offer(report("K1AMXT", 7_025_000), due + 1000));
    }

    #[test]
    fn a_full_queue_goes_out_early_in_pieces() {
        let start = 1_765_000_000;
        let mut batcher = Batcher::new(start, 7);
        for n in 0..200 {
            batcher.offer(
                report(
                    &format!("K{}AA", n % 10)
                        .replace("AA", &format!("A{}", (b'A' + (n / 10) as u8) as char)),
                    14_000_000 + n * 100,
                ),
                start,
            );
        }
        let queued = batcher.pending();
        assert!(queued > 50);
        let packet = batcher
            .take(&station(), start + 1)
            .expect("full datagram goes out at once");
        assert!(packet.len() <= MAX_DATAGRAM);
        assert!(batcher.pending() < queued);
        assert_eq!(decode_reports(&packet).len() + batcher.pending(), queued);
    }

    #[test]
    fn templates_repeat_three_times_then_hourly() {
        let start = 1_765_000_000;
        let mut batcher = Batcher::new(start, 9);
        let mut lens = Vec::new();
        let mut now = start;
        for n in 0..5 {
            now += 400;
            batcher.offer(report(&format!("K{n}ZT"), 14_025_000), now);
            lens.push(batcher.take(&station(), now + 100).unwrap().len());
            now += 100;
        }
        assert!(lens[0] == lens[1] && lens[1] == lens[2]);
        assert!(lens[3] < lens[2], "{lens:?}");
        now = start + TEMPLATE_EVERY_SECS + 2000;
        batcher.offer(report("9A1X", 14_025_000), now);
        assert_eq!(batcher.take(&station(), now + 400).unwrap().len(), lens[0]);
    }

    #[test]
    fn off_by_default_and_sends_when_configured() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let reporter =
            PskReporter::start_to("Fathom test", server.local_addr().unwrap().to_string());
        let spot = report("K1AMXT", 14_025_040);
        reporter.offer(std::slice::from_ref(&spot));
        assert!(!reporter.status().enabled);
        assert_eq!(reporter.status().queued, 0);
        assert!(reporter.configure(true, "N0CALL", "FN31", "").is_err());
        reporter.configure(true, "K1ABC", "FN31", "").unwrap();
        reporter.offer(std::slice::from_ref(&spot));
        reporter.force_due();
        let mut buf = [0u8; 2048];
        let (n, _) = server.recv_from(&mut buf).expect("datagram");
        let reports = decode_reports(&buf[..n]);
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].call, "K1AMXT");
        assert_eq!(reports[0].hz, 14_025_040);
        reporter.configure(false, "", "", "").unwrap();
        assert!(!reporter.status().enabled);
    }
}
