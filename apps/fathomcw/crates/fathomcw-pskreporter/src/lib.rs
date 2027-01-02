//! PSK Reporter uploads of confirmed CW spots, for operators who choose to
//! share what they hear.
//!
//! The uploader is the suite's shared `fathom-pskreporter`: the IPFIX
//! datagrams, the five-minute batches and the per-call and per-band repeat
//! rules live there. This crate decides which skimmer spots become reports.
//! Nothing runs or touches the network until [`PskReporter::configure`]
//! turns it on with a callsign and a grid: Fathom never reports by default.

use std::time::{SystemTime, UNIX_EPOCH};

use fathom_core::{SkimQuality, Spot};
pub use fathom_pskreporter::{decode_reports, PskStatus, Report, Station, SERVER};

/// Mode name carried in each report.
pub const MODE: &str = "CW";

/// The report for one spot, when it may be sent: confirmed, not busted,
/// with a frequency. The RF frequency is preferred to the dial.
#[must_use]
pub fn report(spot: &Spot, unix: u64) -> Option<Report> {
    if !spot.confirmed || spot.quality == SkimQuality::Busted {
        return None;
    }
    let hz = if spot.rf_hz > 0.0 {
        spot.rf_hz
    } else {
        spot.frequency_khz * 1000.0
    };
    if !hz.is_finite() || hz <= 0.0 || !fathom_core::is_plausible_callsign(&spot.callsign) {
        return None;
    }
    Some(Report {
        call: spot.callsign.to_ascii_uppercase(),
        hz: hz.round() as u64,
        snr_db: spot.snr_db.round().clamp(-128.0, 127.0) as i8,
        mode: MODE.into(),
        unix: u32::try_from(unix).unwrap_or(u32::MAX),
    })
}

/// The shared uploader, fed with CW spots.
#[derive(Clone)]
pub struct PskReporter {
    inner: fathom_pskreporter::PskReporter,
}

impl PskReporter {
    /// `software` is shown as the decoding software, e.g. "Fathom 0.1.0".
    #[must_use]
    pub fn start(software: &str) -> Self {
        Self {
            inner: fathom_pskreporter::PskReporter::start(software),
        }
    }

    /// Same, sending to `server` (tests point it at a local socket).
    #[must_use]
    pub fn start_to(software: &str, server: String) -> Self {
        Self {
            inner: fathom_pskreporter::PskReporter::start_to(software, server),
        }
    }

    /// Turn reporting on, or off. Off drops anything queued.
    ///
    /// # Errors
    ///
    /// The callsign or the grid is not acceptable.
    pub fn configure(
        &self,
        enabled: bool,
        call: &str,
        grid: &str,
        antenna: &str,
    ) -> Result<PskStatus, String> {
        self.inner.configure(enabled, call, grid, antenna)
    }

    /// Confirmed spots; ignored while reporting is off. Busted calls never go out.
    pub fn offer(&self, spots: &[Spot]) {
        let now = unix_now();
        let reports: Vec<Report> = spots.iter().filter_map(|spot| report(spot, now)).collect();
        if !reports.is_empty() {
            self.inner.offer(&reports);
        }
    }

    /// What the uploader last did.
    #[must_use]
    pub fn status(&self) -> PskStatus {
        self.inner.status()
    }

    #[doc(hidden)]
    pub fn force_due(&self) {
        self.inner.force_due();
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use std::net::UdpSocket;
    use std::time::Duration;

    use super::*;

    fn spot() -> Spot {
        Spot {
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
        }
    }

    #[test]
    fn only_confirmed_good_spots_become_reports() {
        let good = report(&spot(), 1_765_000_000).unwrap();
        assert_eq!(good.call, "K1AMXT");
        assert_eq!(good.hz, 14_025_040);
        assert_eq!(good.snr_db, 18);
        assert_eq!(good.mode, "CW");

        let mut dial = spot();
        dial.rf_hz = 0.0;
        assert_eq!(report(&dial, 0).unwrap().hz, 14_025_000);

        let mut unconfirmed = spot();
        unconfirmed.confirmed = false;
        assert!(report(&unconfirmed, 0).is_none());

        let mut busted = spot();
        busted.quality = SkimQuality::Busted;
        assert!(report(&busted, 0).is_none());

        let mut nowhere = spot();
        nowhere.rf_hz = 0.0;
        nowhere.frequency_khz = f64::NAN;
        assert!(report(&nowhere, 0).is_none());

        let mut noise = spot();
        noise.callsign = "EEEEE".into();
        assert!(report(&noise, 0).is_none());
    }

    #[test]
    fn off_by_default_and_sends_to_the_server_when_on() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let reporter =
            PskReporter::start_to("Fathom test", server.local_addr().unwrap().to_string());
        reporter.offer(&[spot()]);
        assert!(!reporter.status().enabled);
        assert_eq!(reporter.status().queued, 0, "nothing is kept while off");
        assert!(reporter.configure(true, "N0CALL", "FN31", "").is_err());
        reporter.configure(true, "K1ABC", "FN31", "").unwrap();
        reporter.offer(&[spot()]);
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
