//! PSK Reporter uploads, for operators who choose to share what they hear.
//!
//! Nothing here runs or touches the network until [`PskReporter::configure`]
//! turns it on with a callsign and a grid: Fathom never reports by default.
//!
//! The wire format is PSK Reporter's IPFIX dialect
//! (<https://pskreporter.info/pskdev.html>): a 16-byte header, the receiver
//! and sender templates in the first three datagrams and then hourly, one
//! receiver record, and the sender records. Datagrams go out at most every
//! five minutes (plus a random delay), and each call at most once per five
//! minutes and once an hour on the same band.

use std::collections::HashMap;
use std::net::{ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fathom_core::{is_plausible_callsign, Spot};
use parking_lot::Mutex;

pub const SERVER: &str = "report.pskreporter.info:4739";
/// PSK Reporter's IPFIX enterprise number.
const ENTERPRISE: u32 = 30351;
/// Our template ids (any 256..65535 not shared with another template).
const RECEIVER_TEMPLATE: u16 = 0x9A20;
const SENDER_TEMPLATE: u16 = 0x9A21;
const SEND_EVERY_SECS: u64 = 300;
const JITTER_SECS: u64 = 45;
const FIRST_SEND_SECS: u64 = 30;
const SAME_CALL_SECS: u64 = 300;
const SAME_BAND_SECS: u64 = 3600;
const TEMPLATE_EVERY_SECS: u64 = 3600;
/// Stay well under a typical path MTU.
const MAX_DATAGRAM: usize = 1400;

/// Who is listening, as PSK Reporter shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub call: String,
    pub grid: String,
    pub antenna: String,
    pub software: String,
}

impl Station {
    pub fn new(call: &str, grid: &str, antenna: &str, software: &str) -> Result<Self, String> {
        let call = call.trim().to_ascii_uppercase();
        if call.is_empty() || call == "N0CALL" || !is_plausible_callsign(&call) {
            return Err("PSK Reporter needs your own callsign".into());
        }
        let grid = normalize_grid(grid)
            .ok_or("PSK Reporter needs your grid square, like FN31 or FN31pr")?;
        Ok(Self {
            call,
            grid,
            antenna: antenna.trim().chars().take(64).collect(),
            software: software.trim().chars().take(64).collect(),
        })
    }
}

/// `fn31HN` → `FN31pr`. Four or six characters, else None.
pub fn normalize_grid(grid: &str) -> Option<String> {
    let g: Vec<char> = grid.trim().chars().collect();
    if g.len() != 4 && g.len() != 6 {
        return None;
    }
    let field =
        |c: char| c.to_ascii_uppercase().is_ascii_uppercase() && c.to_ascii_uppercase() <= 'R';
    let sub =
        |c: char| c.to_ascii_lowercase().is_ascii_lowercase() && c.to_ascii_lowercase() <= 'x';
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

/// One reception: a station heard on CW.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub call: String,
    pub hz: u64,
    pub snr_db: i8,
    pub unix: u32,
}

impl Report {
    pub fn from_spot(spot: &Spot, unix: u64) -> Option<Self> {
        let hz = if spot.rf_hz > 0.0 {
            spot.rf_hz
        } else {
            spot.frequency_khz * 1000.0
        };
        if hz.is_nan() || hz <= 0.0 || !is_plausible_callsign(&spot.callsign) {
            return None;
        }
        Some(Self {
            call: spot.callsign.to_ascii_uppercase(),
            hz: hz.round() as u64,
            snr_db: spot.snr_db.round().clamp(-128.0, 127.0) as i8,
            unix: unix as u32,
        })
    }
}

/// A band bucket for the hourly repeat rule: amateur bands are narrow, so
/// the frequency in MHz (or 10 MHz above 30 MHz) tells them apart.
fn band_key(hz: u64) -> u64 {
    let mhz = hz / 1_000_000;
    if mhz < 30 {
        mhz
    } else {
        mhz / 10 * 10
    }
}

/// Decides what to send and when. No clock or socket: tests drive it.
pub struct Batcher {
    pending: Vec<Report>,
    /// call → (band, last reported, last reported on that band)
    sent: HashMap<String, (u64, u64)>,
    next_send: u64,
    templates_left: u8,
    templates_at: u64,
    sequence: u32,
    domain: u32,
    rng: u64,
}

impl Batcher {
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
        // xorshift64*: only for send jitter and the session id.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Queues a report unless that call was reported in the last five
    /// minutes, or on the same band in the last hour. True when queued.
    pub fn offer(&mut self, report: Report, now: u64) -> bool {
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

    /// A datagram when one is due (or the queue fills one), else None.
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
        // Take as many reports as fit in one datagram.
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

    /// Prune calls whose hour has passed, so the table stays small.
    pub fn forget_old(&mut self, now: u64) {
        self.sent
            .retain(|_, (_, at)| now.saturating_sub(*at) < SAME_BAND_SECS);
    }
}

fn field(out: &mut Vec<u8>, id: u16, len: u16) {
    out.extend_from_slice(&(0x8000 | id).to_be_bytes());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&ENTERPRISE.to_be_bytes());
}

/// Options template (set 3): receiverCallsign, receiverLocator, decodingSoftware, antennaInformation.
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

/// Template (set 2): senderCallsign, frequency (5 bytes), sNR, mode, informationSource, flowStartSeconds.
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

/// Pads a set to four bytes and writes its length.
fn finish_set(mut out: Vec<u8>) -> Vec<u8> {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    let len = out.len() as u16;
    out[2..4].copy_from_slice(&len.to_be_bytes());
    out
}

fn text(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    let len = bytes.len().min(254);
    out.push(len as u8);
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
        text(&mut out, "CW");
        out.push(1); // informationSource: automatically extracted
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
    let len = out.len() as u16;
    out[2..4].copy_from_slice(&len.to_be_bytes());
    out
}

#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PskStatus {
    pub enabled: bool,
    pub call: String,
    pub grid: String,
    pub queued: usize,
    pub reports_sent: u64,
    pub datagrams_sent: u64,
    pub last_sent_unix: Option<u64>,
    pub error: Option<String>,
}

struct Inner {
    station: Option<Station>,
    batcher: Batcher,
    status: PskStatus,
}

/// The uploader. Off until configured; the thread only wakes once a second to check.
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
    nanos ^ (std::process::id() as u64).rotate_left(32)
}

impl PskReporter {
    /// `software` is shown as the decoding software, e.g. "Fathom 0.1.0".
    pub fn start(software: &str) -> Self {
        let server = std::env::var("FATHOM_PSKREPORTER")
            .ok()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| SERVER.to_string());
        Self::start_to(software, server)
    }

    /// Same, sending to `server` (tests point it at a local socket).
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

    /// Turn reporting on with this station, or off. Off drops anything queued.
    pub fn configure(
        &self,
        enabled: bool,
        call: &str,
        grid: &str,
        antenna: &str,
    ) -> Result<PskStatus, String> {
        let mut inner = self.inner.lock();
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
        inner.status.call = station.call.clone();
        inner.status.grid = station.grid.clone();
        if changed {
            // New identity: templates again, fresh session.
            inner.batcher = Batcher::new(unix_now(), seed());
            inner.station = Some(station);
        }
        Ok(inner.status.clone())
    }

    /// Confirmed spots; ignored while reporting is off. Busted calls never go out.
    pub fn offer(&self, spots: &[Spot]) {
        let mut inner = self.inner.lock();
        if inner.station.is_none() {
            return;
        }
        let now = unix_now();
        for spot in spots {
            if !spot.confirmed || spot.quality == fathom_core::SkimQuality::Busted {
                continue;
            }
            if let Some(report) = Report::from_spot(spot, now) {
                inner.batcher.offer(report, now);
            }
        }
        inner.status.queued = inner.batcher.pending();
    }

    pub fn status(&self) -> PskStatus {
        let inner = self.inner.lock();
        let mut status = inner.status.clone();
        status.queued = inner.batcher.pending();
        status
    }

    #[doc(hidden)]
    pub fn force_due(&self) {
        self.inner.lock().batcher.next_send = 0;
    }
}

fn run(inner: Arc<Mutex<Inner>>, server: String) {
    let mut socket: Option<UdpSocket> = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = unix_now();
        let packet = {
            let mut guard = inner.lock();
            let Inner {
                station, batcher, ..
            } = &mut *guard;
            let Some(station) = station.as_ref() else {
                continue;
            };
            batcher.forget_old(now);
            let packet = batcher.take(station, now);
            let count = batcher.pending();
            guard.status.queued = count;
            packet
        };
        let Some(packet) = packet else { continue };
        // One socket for the whole session: PSK Reporter wants the same source port.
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
        let mut guard = inner.lock();
        match result {
            Ok(_) => {
                guard.status.datagrams_sent += 1;
                guard.status.reports_sent += count_reports(&packet) as u64;
                guard.status.last_sent_unix = Some(now);
                guard.status.error = None;
            }
            Err(err) => {
                tracing::warn!("PSK Reporter: {err}");
                guard.status.error = Some(err);
            }
        }
    }
}

/// Reports in one of our datagrams, read back from its sender set.
pub fn count_reports(packet: &[u8]) -> usize {
    decode_reports(packet).len()
}

/// Reads back our own datagrams (tests, and the status count).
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
                let call = String::from_utf8_lossy(&body[p + 1..p + 1 + n]).to_string();
                p += 1 + n;
                let mut hz = 0u64;
                for byte in &body[p..p + 5] {
                    hz = hz << 8 | *byte as u64;
                }
                p += 5;
                let snr_db = body[p] as i8;
                p += 1;
                let mode_len = body[p] as usize;
                p += 1 + mode_len + 1;
                let unix = u32::from_be_bytes([body[p], body[p + 1], body[p + 2], body[p + 3]]);
                p += 4;
                reports.push(Report {
                    call,
                    hz,
                    snr_db,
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
        assert!(Station::new("K1AMXT", "FN4", "", "x").is_err());
        assert_eq!(normalize_grid("io91WM").as_deref(), Some("IO91wm"));
    }

    #[test]
    fn templates_match_the_documented_layout() {
        let receiver = receiver_template();
        // Documented option 2, with our template id in place of 99 92.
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
        assert_eq!(
            &sender[16..24],
            &[0x80, 0x05, 0x00, 0x05, 0x00, 0x00, 0x76, 0x8F]
        );
        assert_eq!(&sender[48..], &[0x00, 0x96, 0x00, 0x04]);
    }

    #[test]
    fn datagram_round_trips_and_is_padded() {
        let reports = vec![
            report("K1AMXT", 14_025_300),
            report("VP8XP/MM", 144_050_120),
            Report {
                snr_db: -5,
                ..report("W8IXAA", 7_011_000)
            },
        ];
        let packet = encode(&station(), &reports, true, 1_765_000_123, 3, 0xDEADBEEF);
        assert_eq!(&packet[..2], &[0, 10]);
        assert_eq!(
            u16::from_be_bytes([packet[2], packet[3]]) as usize,
            packet.len()
        );
        assert_eq!(
            u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]),
            1_765_000_123
        );
        assert_eq!(
            u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]),
            3
        );
        assert_eq!(packet.len() % 4, 0);
        assert_eq!(decode_reports(&packet), reports);
        // The receiver record carries call, grid, software and antenna.
        let text = String::from_utf8_lossy(&packet);
        for part in ["K1ABC", "FN31pr", "Fathom 0.1.0", "Dipole"] {
            assert!(text.contains(part), "{part}");
        }
    }

    #[test]
    fn batches_wait_five_minutes_and_skip_repeats() {
        let start = 1_765_000_000;
        let mut batcher = Batcher::new(start, 42);
        assert!(batcher.offer(report("K1AMXT", 14_025_000), start));
        assert!(
            !batcher.offer(report("K1AMXT", 14_026_000), start + 1),
            "already queued"
        );
        assert!(batcher.take(&station(), start + 5).is_none(), "not due yet");
        let t1 = start + FIRST_SEND_SECS + JITTER_SECS;
        let first = batcher.take(&station(), t1).expect("first datagram");
        assert_eq!(decode_reports(&first).len(), 1);
        assert!(
            first.len() > 16 + 52 + 44,
            "templates in the first datagram"
        );
        assert!(batcher.offer(report("W8IXAA", 7_030_000), t1 + 1));
        assert!(
            batcher.take(&station(), t1 + 2).is_none(),
            "five minutes between datagrams"
        );
        assert!(
            !batcher.offer(report("K1AMXT", 14_025_000), t1 + 100),
            "five-minute rule"
        );
        assert!(
            !batcher.offer(report("K1AMXT", 14_025_000), t1 + 1000),
            "hourly rule on the same band"
        );
        assert!(
            batcher.offer(report("K1AMXT", 7_025_000), t1 + 1000),
            "a new band is news"
        );
        let second = batcher.take(&station(), t1 + 1001).unwrap();
        assert_eq!(decode_reports(&second).len(), 2);
        assert_eq!(
            u32::from_be_bytes([second[8], second[9], second[10], second[11]]),
            3,
            "sequence counts reports"
        );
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
    fn off_by_default_and_sends_to_the_server_when_on() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let reporter =
            PskReporter::start_to("Fathom test", server.local_addr().unwrap().to_string());
        let spot = Spot {
            callsign: "K1AMXT".into(),
            frequency_khz: 14025.0,
            rf_hz: 14_025_040.0,
            frequency_hz: 600.0,
            wpm: 22.0,
            snr_db: 18.4,
            time_utc: "1200".into(),
            text: "CQ K1AMXT".into(),
            confirmed: true,
            copies: 2,
            copies_needed: 2,
            in_master: false,
            stale: false,
            quality: Default::default(),
        };
        reporter.offer(std::slice::from_ref(&spot));
        assert!(!reporter.status().enabled);
        assert_eq!(reporter.status().queued, 0, "nothing is kept while off");
        assert!(reporter.configure(true, "N0CALL", "FN31", "").is_err());
        reporter.configure(true, "K1ABC", "FN31", "").unwrap();
        reporter.offer(&[spot]);
        reporter.force_due();
        let mut buf = [0u8; 2048];
        let (n, _) = server.recv_from(&mut buf).expect("datagram");
        let reports = decode_reports(&buf[..n]);
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].call, "K1AMXT");
        assert_eq!(reports[0].hz, 14_025_040);
        assert_eq!(reports[0].snr_db, 18);
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(reporter.status().reports_sent, 1);
        reporter.configure(false, "", "", "").unwrap();
        assert!(!reporter.status().enabled);
    }
}
