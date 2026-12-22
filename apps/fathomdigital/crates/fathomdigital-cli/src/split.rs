//! `fathomdigital split`: transmit and receive on different frequencies.
//!
//! The station owns the radio, so it makes the change. This never keys, and
//! nothing here changes split by itself.

use std::io::Write;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use fathom_ipc::{RigSnapshot, Session, StationLink, SuiteEvent};
use fathomdigital_rig::station;

use crate::keyboard::io_err;

pub const USAGE: &str = "\
usage: fathomdigital split show|off|MHZ [--station 127.0.0.1:7311]
";

/// How long the station may take.
const WAIT: Duration = Duration::from_secs(5);

/// `split show`, `split off` or `split 14.085`.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (word, addr) = match args {
        [word] => (
            word,
            SocketAddr::from(([127, 0, 0, 1], fathom_ipc::DEFAULT_PORT)),
        ),
        [word, option, addr] if option == "--station" => (
            word,
            addr.parse()
                .map_err(|_| format!("--station: {addr} is not an address"))?,
        ),
        _ => return Err(USAGE.into()),
    };
    // `None` only looks.
    let wanted = match word.as_str() {
        "show" => None,
        "off" => Some(None),
        text => Some(Some(hertz(text)?)),
    };
    let link = station(addr).map_err(|e| format!("station at {addr}: {e}"))?;
    let mut session = match link {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => {
            return Err(format!("split needs the station: {reason}"));
        }
    };
    // The station tells each new client how the radio stands.
    let mut rig = next_state(&mut session)?;
    if let Some(tx) = wanted {
        session
            .send(&SuiteEvent::SetSplit {
                enabled: tx.is_some(),
                tx_freq_hz: tx,
            })
            .map_err(|e| e.to_string())?;
        // Only what it says after the request counts as an answer.
        loop {
            rig = next_state(&mut session)?;
            if rig.split == tx.is_some() && tx.is_none_or(|hz| rig.tx_freq_hz == hz) {
                break;
            }
        }
    }
    writeln!(out, "{}", describe(&rig)).map_err(io_err)
}

fn next_state(session: &mut Session) -> Result<RigSnapshot, String> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        match session.recv_timeout(Duration::from_millis(200)) {
            Ok(Some(SuiteEvent::RigState { snapshot })) => return Ok(snapshot),
            Ok(Some(SuiteEvent::Fault { text })) => return Err(text),
            Ok(_) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("the station did not confirm it; look at the radio before you transmit".into())
}

fn describe(rig: &RigSnapshot) -> String {
    let mhz = |hz: u64| format!("{}.{:06} MHz", hz / 1_000_000, hz % 1_000_000);
    if rig.split {
        format!(
            "receive {}, transmit {}",
            mhz(rig.freq_hz),
            mhz(rig.tx_freq_hz)
        )
    } else {
        format!("split is off, {}", mhz(rig.freq_hz))
    }
}

fn hertz(text: &str) -> Result<u64, String> {
    let hz = text.parse::<f64>().map_or(0.0, |mhz| (mhz * 1e6).round());
    // A number outside this range is a slip in the unit.
    if (1e5..=3e11).contains(&hz) {
        Ok(hz as u64)
    } else {
        Err(format!("{text} is not a frequency in MHz"))
    }
}

#[cfg(test)]
mod tests {
    use super::hertz;

    #[test]
    fn frequencies_are_in_mhz() {
        assert_eq!(hertz("14.085"), Ok(14_085_000));
        assert_eq!(hertz("7.0405005"), Ok(7_040_501));
        for bad in ["on", "0", "-7", "nan", "inf", "0.014"] {
            assert!(hertz(bad).is_err(), "{bad}");
        }
    }
}
