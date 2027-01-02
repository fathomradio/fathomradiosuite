//! What this app asks of the station: its receiver and rotator for one pass,
//! and to pass a reviewed contact on to the logger.
//!
//! The station owns the equipment. It lends it for at most 30 minutes, after
//! the operator has allowed the request at the station. A request can include
//! the uplink, which the station then sets by split. Nothing here can key
//! anything.

mod contact;
mod dial;
mod follow;
mod noise;
mod record;
mod uplink;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use fathom_ipc::{open, ConnectOptions, Session, StationLink, SuitePeer};
pub use fathom_ipc::{ChosenRadio, RadioChoices, StationAt, StationIdentity};

pub use contact::log_contact;
pub use follow::{Converter, Follower, Now, Phase, Plan, View};
pub use record::{inputs, Recorded, Recording, Source};
pub use uplink::Uplink;

/// Where a program on this computer gives its receive stream, unless told
/// another place.
pub fn default_stream() -> SocketAddr {
    fathom_stream::default_addr()
}

/// How long the station may take for an answer of its own.
const ANSWER: Duration = Duration::from_secs(3);

/// The radio that FathomSatellite uses, kept in `file`. Without a choice it is
/// the usual station.
pub fn chosen_radio(file: Option<PathBuf>) -> ChosenRadio {
    ChosenRadio::open(file, SuitePeer::FathomSatellite)
}

fn join(station: &StationAt, client: &str) -> Result<Session, String> {
    let options = ConnectOptions {
        addr: station.now()?,
        peer: SuitePeer::FathomSatellite,
        version: env!("CARGO_PKG_VERSION").into(),
        client: client.into(),
        timeout: ANSWER,
    };
    match open(&options) {
        Ok(StationLink::Live(mut session)) => {
            // Never the equipment of another radio in place of the chosen one.
            if station.name().is_some() {
                let report = session
                    .report(ANSWER)
                    .map_err(|e| format!("The station does not say which radio it has: {e}"))?;
                if let Some(why) = station.problem(&report) {
                    return Err(why);
                }
            }
            Ok(session)
        }
        Ok(StationLink::Standalone { reason }) => {
            Err(format!("The station does not answer: {reason}"))
        }
        Err(e) => Err(format!("The station does not answer: {e}")),
    }
}

/// `YYYYMMDD` and `HHMMSS` in UTC.
fn stamp(utc: i64) -> (String, String) {
    let (days, s) = (utc.div_euclid(86_400), utc.rem_euclid(86_400));
    // Days since 1 March of year 0, in eras of 400 years.
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        format!("{year:04}{month:02}{:02}", doy - (153 * mp + 2) / 5 + 1),
        format!("{:02}{:02}{:02}", s / 3600, s / 60 % 60, s % 60),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn stamps() {
        let at = |t| {
            let (a, b) = super::stamp(t);
            a + &b
        };
        assert_eq!(at(0), "19700101000000");
        assert_eq!(at(951_825_599), "20000229115959");
        assert_eq!(at(1_222_038_000), "20080921230000");
    }
}
